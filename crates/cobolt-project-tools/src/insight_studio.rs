// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Visual Insight Studio's server** (spec 117 §3.3, D1, A3; T32).
//!
//! The IDE serves the Studio (`assets/insight-studio/`, built by the Studio crate's `build_studio`) on
//! `127.0.0.1` and opens it in the developer's browser. The server exists only while the IDE runs it, and
//! it answers only the browser the IDE opened:
//!
//! - **A launch token, good once.** Each *Open in Studio* mints a random token ([`StudioServer::launch_url`])
//!   and opens `/launch/<token>`. That one request trades the token for a **session cookie** (`HttpOnly`,
//!   `SameSite=Strict`, the server's own random secret) and is redirected to the Studio. A launch URL
//!   left in the browser's history or a log opens nothing afterwards, and an unused one expires after
//!   [`LAUNCH_TTL`].
//! - **Every other request needs the cookie.** Without it the answer is the page that says to start the
//!   Studio from the IDE (A3), in the IDE's language.
//! - **The `Host` check** of the web Preview's server, so a page on another site cannot reach this one by
//!   pointing its own name at 127.0.0.1 (DNS rebinding); a cookie of `SameSite=Strict` is not sent by
//!   another site's requests.
//! - **A strict content policy**: the Studio loads only its own files, and may connect only to this server.
//!
//! The routes, behind the cookie: the Studio's files (`/`, `/index.js`, …) and its API under `/api/`:
//! - `GET /api/session[?insight=<id>][&flow=<name>]`: the project, the IDE's language, the insight and the flow asked
//!   for, and the project's insights and flows ([`StudioProject`]), read from disk on every request so the states are current;
//! - `GET /api/insight?id=<id>[&version=<n>]`: the draft or a version, whether it may be changed, and what
//!   `validate` finds ([`crate::insight_draft::open`], T33);
//! - `/part/…`: the player's `insight` part, which draws the canvas (T35);
//! - `POST /api/call` `{"id", "frame"}`: a visual's data, through the IDE's development backend (T35);
//! - `GET /api/catalog?id=<id>`: the model it reads and the project's data sources, for the Data pane and the
//!   query diagnostics, which the Studio runs itself (T34);
//! - the Data mode's flows (spec 118 T14, [`crate::insight_flow`]): `GET /api/flows`, `GET /api/flow?name=<flow>`,
//!   `GET /api/flow/preview?name=<flow>&node=<step>[&offset=<n>][&sort=<column's place>][&desc=1]` (a page of a
//!   step's rows, T17), and `POST /api/flow/create`, `/api/flow/patch`, `/api/flow/undo`, `/api/flow/redo`;
//! - **Add data source** (spec 124 T6, [`crate::insight_source`]): `GET /api/places`, `POST /api/source/tables`,
//!   `/api/source/look` and `/api/source/add`;
//! - **Publish**: `GET /api/validate?id=<id>`, what would stop it and what to look at first, the project's Check included, and
//!   `POST /api/publish` `{"id", "label", "notes", "reason"}` ([`crate::insight::publish`]): the version made, each step
//!   with its time;
//! - `POST /api/patch` `{"id", "patch"}`, `POST /api/undo` and `POST /api/redo` `{"id"}`: the draft
//!   changed ([`crate::insight_draft`]), written through the IDE's host so it refuses a file with unsaved
//!   changes and reloads what was written. A write must come from the Studio's own page: the cookie, an
//!   `Origin` of this server and a JSON body. Refused: 409 with the rule; not an insight: 422 with the
//!   problems.
//!
//! One connection, one request, one thread; `Connection: close`, as the Preview's server.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::host::ProjectHost;
use crate::insight::InsightError;
use crate::insight_draft::{self as draft, History, Target};
use crate::insight_source as src;
use crate::web::devserver::{host_is_ours, mime_for, origin_is_ours, resolve, ResolveError};
use crate::ProjectRoot;

/// How long a launch URL stays good if no browser opens it.
pub const LAUNCH_TTL: Duration = Duration::from_secs(120);
/// The session cookie's name.
pub const COOKIE: &str = "prc_studio";
/// The Studio built where the IDE finds its other assets, unless this names another folder.
pub const STUDIO_DIR_ENV: &str = "PRC_INSIGHT_STUDIO_DIR";

/// Where the player's `insight` part is, when not beside the Studio (T35).
pub const PART_DIR_ENV: &str = "PRC_INSIGHT_PART_DIR";

/// How the canvas's data is asked (T35): a frame of a call to `INSIGHT-SERVICE` (the part's
/// `requests`), answered with the call's `RETURNING` group as JSON text, or why it could not be.
/// The IDE gives the development backend's; without one the canvas says it has no data.
pub type DataCaller = Arc<dyn Fn(&DataCall) -> Result<String, String> + Send + Sync>;

/// One call the canvas asks the IDE to make: the part's frame, as an identity with these claims (the developer's, from the
/// insight's model; *Viewing as* another identity, §4.2, comes later). The answer is the `RETURNING` group's JSON text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataCall {
    pub frame: String,
    pub claims: std::collections::BTreeMap<String, String>,
}

/// How the Studio's **Ask** reaches a model (T86): the IDE's, with its own connection. `None` in the error's place says
/// that no model is set up.
pub type ModelCaller = Arc<dyn Fn(&ModelAsk) -> Result<String, String> + Send + Sync>;

/// One request to that model: what it is told, and the turns of the conversation as `(role, content)`, the last one the
/// user's. The answer is its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelAsk {
    pub system: String,
    pub turns: Vec<(String, String)>,
}

/// The player's `insight` part the canvas runs (T35): [`PART_DIR_ENV`] when set, else
/// `web-player/parts/insight` beside the Studio's folder, the one the shipped player loads, so
/// the canvas draws exactly as a published insight does.
pub fn part_dir(studio: &Path) -> Option<PathBuf> {
    let dir = match std::env::var_os(PART_DIR_ENV) {
        Some(d) => PathBuf::from(d),
        None => studio.parent()?.join("web-player").join("parts").join("insight"),
    };
    dir.join("insight.js").is_file().then_some(dir).and_then(|d| d.canonicalize().ok())
}
const MAX_HEAD: usize = 16 * 1024;
/// The largest request body: a patch that adds a picture of the largest size the model takes, as base64.
const MAX_BODY: usize = 2 * 1024 * 1024;

/// A host for one request, on the request's thread: the IDE's (which refuses files with unsaved changes,
/// records through its project model and reloads what was written), or a headless one in tests.
pub type HostFactory = Arc<dyn Fn() -> Box<dyn ProjectHost + Send> + Send + Sync>;

/// The content policy of every answer: the Studio's own files, WebAssembly compiled from them, and requests
/// to this server only.
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
connect-src 'self'; worker-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// What the Studio is opened on: the IDE's open project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StudioProject {
    /// The project's folder.
    pub dir: PathBuf,
    /// The project's name.
    pub name: String,
    /// The IDE's language code (`en`, `es`, `pt`, `ja`, `zh`, `fr`).
    pub lang: String,
    /// The project's `insights` list (project-relative drafts).
    pub insights: Vec<String>,
}

/// The texts the server itself shows, in the IDE's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioTexts {
    /// A1: "Start Visual Insight Studio from the PowerRustCOBOL IDE."
    pub not_launched: String,
    /// The canvas has no way to ask for data (no development backend).
    pub no_data: String,
}

struct Shared {
    port: u16,
    dir: PathBuf,
    secret: String,
    texts: StudioTexts,
    project: Mutex<StudioProject>,
    launches: Mutex<HashMap<String, Instant>>,
    stop: AtomicBool,
    host: HostFactory,
    history: Mutex<History>,
    /// The player's insight part, served under `/part/`.
    part: Option<PathBuf>,
    caller: Mutex<Option<DataCaller>>,
    model: Mutex<Option<ModelCaller>>,
}

/// The running server. Dropping it stops it.
pub struct StudioServer {
    shared: Arc<Shared>,
}

/// The Studio's built files: [`STUDIO_DIR_ENV`] when set, else `<exe dir>/assets/insight-studio`,
/// `assets/insight-studio`, or in a clone the repository's. `Err` names the folders looked at.
pub fn studio_dir() -> Result<PathBuf, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let candidates: Vec<PathBuf> = match std::env::var_os(STUDIO_DIR_ENV) {
        Some(dir) => vec![PathBuf::from(dir)],
        None => exe_dir
            .map(|d| d.join("assets/insight-studio"))
            .into_iter()
            .chain([PathBuf::from("assets/insight-studio"), Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/insight-studio")])
            .collect(),
    };
    candidates.iter().find(|d| d.join("index.html").is_file()).cloned().ok_or_else(|| {
        let tried: Vec<String> = candidates.iter().map(|d| d.display().to_string()).collect();
        format!("the Studio is not built: no index.html in {}", tried.join(", "))
    })
}

/// Random bytes as lower-case hex: 32 bytes, 256 bits.
fn random_hex() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| format!("no randomness: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Compares in time that does not depend on where the texts differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// An insight id as the Studio passes it: letters, digits, `-` and `_`, or nothing.
fn clean_id(id: &str) -> Option<&str> {
    (!id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(id)
}

/// Starts the server on a free loopback port, serving the Studio in `dir`.
pub fn start(dir: &Path, project: StudioProject, texts: StudioTexts, host: HostFactory) -> Result<StudioServer, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join("index.html").is_file() {
        return Err(format!("{}: the Studio is not built there", dir.display()));
    }
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).map_err(|e| format!("cannot listen on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let part = part_dir(&dir);
    let shared = Arc::new(Shared {
        port,
        dir,
        secret: random_hex()?,
        texts,
        project: Mutex::new(project),
        launches: Mutex::new(HashMap::new()),
        stop: AtomicBool::new(false),
        host,
        history: Mutex::new(History::default()),
        part,
        caller: Mutex::new(None),
        model: Mutex::new(None),
    });
    let s = shared.clone();
    std::thread::Builder::new()
        .name("insight-studio".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if s.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let s = s.clone();
                let _ = std::thread::Builder::new().name("insight-studio-request".into()).spawn(move || {
                    let _ = handle(stream, &s);
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(StudioServer { shared })
}

impl StudioServer {
    pub fn port(&self) -> u16 {
        self.shared.port
    }

    /// A new launch URL for the browser, opening `insight` (an id) or the picker. Good once, for [`LAUNCH_TTL`].
    pub fn launch_url(&self, insight: Option<&str>) -> Result<String, String> {
        self.launch_url_at(insight, None)
    }

    /// A new launch URL that opens the Data mode on `flow` (spec 118 R11): in `insight`'s Studio when one is given,
    /// otherwise in the Studio of the project's flows alone. A name that is not a flow's is left out.
    pub fn launch_url_at(&self, insight: Option<&str>, flow: Option<&str>) -> Result<String, String> {
        let token = random_hex()?;
        let mut launches = self.shared.launches.lock().unwrap();
        launches.retain(|_, at| at.elapsed() < LAUNCH_TTL);
        launches.insert(token.clone(), Instant::now());
        let args: Vec<String> = [("insight", insight.and_then(clean_id)), ("flow", flow.filter(|f| cobolt_insight::model::is_logical_name(f)))]
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| format!("{k}={v}")))
            .collect();
        let query = if args.is_empty() { String::new() } else { format!("?{}", args.join("&")) };
        Ok(format!("http://127.0.0.1:{}/launch/{token}{query}", self.shared.port))
    }

    /// The project the Studio answers for, when the IDE's changes (another project, a new insight, the language).
    /// How the canvas asks for data from now on; `None` leaves it without.
    pub fn set_caller(&self, caller: Option<DataCaller>) {
        *self.shared.caller.lock().unwrap() = caller;
    }

    /// How **Ask** reaches a model from now on; `None` leaves it without.
    pub fn set_model(&self, model: Option<ModelCaller>) {
        *self.shared.model.lock().unwrap() = model;
    }

    pub fn set_project(&self, project: StudioProject) {
        *self.shared.project.lock().unwrap() = project;
    }

    pub fn project(&self) -> StudioProject {
        self.shared.project.lock().unwrap().clone()
    }

    /// Stops accepting connections.
    pub fn stop(&self) {
        if !self.shared.stop.swap(true, Ordering::SeqCst) {
            // Wake the accept loop so it sees the flag.
            let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.shared.port)), Duration::from_millis(200));
        }
    }
}

impl Drop for StudioServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    host: Option<String>,
    cookie: Option<String>,
    origin: Option<String>,
    json: bool,
    body: Vec<u8>,
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut reader = BufReader::new(stream.take((MAX_HEAD + MAX_BODY) as u64));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return None;
    }
    let (mut host, mut cookie, mut origin, mut json, mut length) = (None, None, None, false, 0usize);
    let mut read = line.len();
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h).ok()?;
        read += n;
        if n == 0 || read > MAX_HEAD {
            return None;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("cookie") {
                cookie = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("origin") {
                origin = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("content-type") {
                json = value.trim().to_ascii_lowercase().starts_with("application/json");
            } else if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok()?;
            }
        }
    }
    let mut body = Vec::new();
    if method == "POST" && length > 0 {
        if length > MAX_BODY {
            return None;
        }
        body.resize(length, 0);
        reader.read_exact(&mut body).ok()?;
    }
    let target = target.split('#').next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Some(Request { method, path: path.to_owned(), query: query.to_owned(), host, cookie, origin, json, body })
}

/// The value of the session cookie in a `Cookie` header.
fn session_cookie(header: Option<&str>) -> Option<&str> {
    header?.split(';').map(str::trim).find_map(|c| c.strip_prefix(COOKIE)?.strip_prefix('='))
}

fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

fn respond(stream: &mut TcpStream, status: u16, reason: &str, content_type: &str, extra: &[(&str, String)], body: &[u8], head_only: bool) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: {CSP}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A3: the page a browser sees without the IDE's launch.
fn not_launched(stream: &mut TcpStream, shared: &Shared, head_only: bool) -> std::io::Result<()> {
    let lang = shared.project.lock().unwrap().lang.clone();
    let text = esc(&shared.texts.not_launched);
    let body = format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>Visual Insight Studio</title></head><body><p>{text}</p></body></html>",
        esc(&lang)
    );
    respond(stream, 403, "Forbidden", "text/html; charset=utf-8", &[], body.as_bytes(), head_only)
}

/// `api/session`'s answer: the project, the language, the insight asked for, the flow asked for (spec 118 R11; its
/// name when the project has it), and the project's insights and flows for the list.
pub fn session_json(project: &StudioProject, insight: Option<&str>, flow: Option<&str>) -> Value {
    let overview = crate::insight::overview(&project.dir, &project.insights, &[], &[]);
    let row = |r: &crate::insight::InsightRow| json!({"id": r.id, "name": r.name, "state": r.state, "live": r.live});
    let chosen = insight.and_then(|id| overview.insights.iter().find(|r| r.id == id)).map(row);
    let flows = crate::root::ProjectRoot::open(&project.dir).ok().and_then(|root| crate::insight_flow::names(&root).ok()).unwrap_or_default();
    let flow = flow.and_then(|f| flows.iter().find(|(n, _)| n == f)).map(|(n, _)| n.clone());
    json!({
        "project": project.name,
        "lang": project.lang,
        "insight": chosen,
        "flow": flow,
        "insights": overview.insights.iter().map(row).collect::<Vec<_>>(),
        "flows": flows.iter().map(|(name, label)| json!({"name": name, "label": label})).collect::<Vec<_>>(),
    })
}

fn handle(mut stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let Some(req) = read_request(&stream) else {
        return respond(&mut stream, 400, "Bad Request", "text/plain; charset=utf-8", &[], b"bad request", false);
    };
    if !host_is_ours(req.host.as_deref(), shared.port) {
        return respond(&mut stream, 421, "Misdirected Request", "text/plain; charset=utf-8", &[], b"not this server's name", false);
    }
    let head_only = req.method == "HEAD";
    let write = WRITES.contains(&req.path.as_str());
    let allowed = if write { req.method == "POST" } else { req.method == "GET" || head_only };
    if !allowed {
        let allow = if write { "POST" } else { "GET, HEAD" };
        return respond(&mut stream, 405, "Method Not Allowed", "text/plain; charset=utf-8", &[("Allow", allow.into())], b"method not allowed", false);
    }
    // The launch: a token good once trades for the session cookie.
    if let Some(token) = req.path.strip_prefix("/launch/") {
        let fresh = {
            let mut launches = shared.launches.lock().unwrap();
            launches.retain(|_, at| at.elapsed() < LAUNCH_TTL);
            let found = launches.keys().find(|t| same(t, token)).cloned();
            found.and_then(|t| launches.remove(&t)).is_some()
        };
        if !fresh || head_only {
            return not_launched(&mut stream, shared, head_only);
        }
        let hash: Vec<String> = [("insight", query_value(&req.query, "insight").and_then(clean_id)), ("flow", query_value(&req.query, "flow").filter(|f| cobolt_insight::model::is_logical_name(f)))]
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| format!("{k}={v}")))
            .collect();
        let to = if hash.is_empty() { "/".to_string() } else { format!("/#{}", hash.join("&")) };
        let cookie = format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/", shared.secret);
        return respond(&mut stream, 303, "See Other", "text/plain; charset=utf-8", &[("Location", to), ("Set-Cookie", cookie)], b"", false);
    }
    if !session_cookie(req.cookie.as_deref()).is_some_and(|c| same(c, &shared.secret)) {
        return not_launched(&mut stream, shared, head_only);
    }
    if req.path == "/api/session" {
        let project = shared.project.lock().unwrap().clone();
        let flow = query_value(&req.query, "flow").filter(|f| cobolt_insight::model::is_logical_name(f));
        let body = session_json(&project, query_value(&req.query, "insight").and_then(clean_id), flow).to_string();
        return respond(&mut stream, 200, "OK", "application/json; charset=utf-8", &[], body.as_bytes(), head_only);
    }
    // An id is a name, never a path: refused before it reaches the project (as the POST routes do).
    let id_or_bad = || query_value(&req.query, "id").and_then(clean_id).ok_or_else(|| ApiError::Bad("id: an insight id".into()));
    if req.path == "/api/insight" {
        let id = match id_or_bad() {
            Ok(id) => id,
            Err(e) => return api(&mut stream, Err(e), head_only),
        };
        let target = match query_value(&req.query, "version").map(str::parse::<u32>) {
            None => Target::Draft,
            Some(Ok(n)) => Target::Version(n),
            Some(Err(_)) => return api(&mut stream, Err(ApiError::Bad("version: a number".into())), head_only),
        };
        // With the session's undo and redo counts for the draft, so a reloaded page keeps them.
        let answer = with_root(shared, |_, root| {
            let mut v = for_studio(draft::open(root, id, target).map(|o| o.to_json()).map_err(ApiError::from)?);
            if target == Target::Draft {
                let (undo, redo) = shared.history.lock().unwrap().counts(id);
                v["undo"] = json!(undo);
                v["redo"] = json!(redo);
            }
            Ok(v)
        });
        return api(&mut stream, answer, head_only);
    }
    // The published versions, and what differs between two of them or one and the draft (M15).
    if req.path == "/api/versions" {
        let answer = id_or_bad().and_then(|id| with_root(shared, |_, root| versions_json(root, id)));
        return api(&mut stream, answer, head_only);
    }
    if req.path == "/api/validate" {
        let answer = id_or_bad().and_then(|id| {
            with_root(shared, |host, root| {
                let mut v = crate::insight::validate(&*host, root, id)?.to_json();
                v["unchanged"] = json!(crate::insight::unchanged_since(root, id)?);
                Ok(v)
            })
        });
        return api(&mut stream, answer, head_only);
    }
    if req.path == "/api/compare" {
        let side = |key: &str| match query_value(&req.query, key) {
            Some("draft") => Ok(None),
            Some(n) => n.parse::<u32>().map(Some).map_err(|_| ApiError::Bad(format!("{key}: a version's number, or draft"))),
            None => Err(ApiError::Bad(format!("{key}: a version's number, or draft"))),
        };
        let answer = id_or_bad().and_then(|id| {
            let (from, to) = (side("from")?, side("to")?);
            with_root(shared, |_, root| crate::insight_compare::compare_for_studio(root, id, from, to).map(|c| c.to_json()).map_err(ApiError::from))
        });
        return api(&mut stream, answer, head_only);
    }
    // A table's first rows, for the Dataset tab's preview (T52): values only, read by the IDE through the source's
    // own reader with the credentials it keeps.
    if req.path == "/api/sample" {
        let table = match query_value(&req.query, "table").filter(|t| cobolt_insight::model::is_logical_name(t)) {
            Some(t) => t.to_string(),
            None => return api(&mut stream, Err(ApiError::Bad("table: a logical table's name".into())), head_only),
        };
        let answer = with_root(shared, |host, root| sample(&*host, root, &table));
        return api(&mut stream, answer, head_only);
    }
    // Where a data source may be added from (spec 124 T6): names only.
    if req.path == "/api/places" {
        let answer = with_root(shared, |_, root| {
            let (indexed, csv) = src::local_files(root.dir());
            let (programs, unread) = src::program_names(root.dir());
            Ok(json!({"connections": connections(root)?, "indexed": indexed, "csv": csv, "files": src::document_files(root.dir()), "rest": src::rest_connections(root), "s3": src::aws_connections(root), "programs": programs, "unread": unread}))
        });
        return api(&mut stream, answer, head_only);
    }
    if req.path == "/api/catalog" {
        let id = match id_or_bad() {
            Ok(id) => id,
            Err(e) => return api(&mut stream, Err(e), head_only),
        };
        let answer = with_root(shared, |_, root| draft::catalog(root, id).map_err(ApiError::from));
        return api(&mut stream, answer, head_only);
    }
    // The Data mode (spec 118 T14): the project's flows, one flow with what the engine infers, a step's rows.
    if req.path == "/api/flows" {
        let answer = with_root(shared, |_, root| crate::insight_flow::list(root).map_err(ApiError::from));
        return api(&mut stream, answer, head_only);
    }
    if req.path == "/api/flow" || req.path == "/api/flow/preview" {
        let Some(name) = query_value(&req.query, "name").filter(|n| cobolt_insight::model::is_logical_name(n)) else {
            return api(&mut stream, Err(ApiError::Bad("name: a query's name".into())), head_only);
        };
        let answer = if req.path == "/api/flow" {
            with_root(shared, |_, root| {
                let mut v = crate::insight_flow::open(root, name)?;
                let (undo, redo) = shared.history.lock().unwrap().counts(&format!("flow:{name}"));
                v["undo"] = json!(undo);
                v["redo"] = json!(redo);
                Ok(v)
            })
        } else {
            match query_value(&req.query, "node").filter(|n| clean_id(n).is_some()) {
                Some(node) => {
                    // Spec 118 T17: a page of the step's rows, sorted by a column's place.
                    let n = |k: &str| query_value(&req.query, k).and_then(|v| v.parse::<usize>().ok());
                    let page = crate::insight_flow::Page { offset: n("offset").unwrap_or(0), sort: n("sort"), desc: query_value(&req.query, "desc") == Some("1") };
                    with_root(shared, |host, root| crate::insight_flow::preview_page(&*host, root, name, node, page).map_err(ApiError::from))
                }
                None => Err(ApiError::Bad("node: a step's id".into())),
            }
        };
        return api(&mut stream, answer, head_only);
    }
    if write {
        // Only the Studio's own page writes: a request of another origin, or not JSON, is refused.
        if !origin_is_ours(req.origin.as_deref(), shared.port) || !req.json {
            return respond(&mut stream, 403, "Forbidden", "text/plain; charset=utf-8", &[], b"a write comes from the Studio's page, as JSON", false);
        }
        let answer = if req.path == "/api/call" {
            call_route(shared, &req.body)
        } else if req.path == "/api/ask" {
            ask_route(shared, &req.body)
        } else if req.path.starts_with("/api/source/") {
            source_route(shared, &req.path, &req.body)
        } else if req.path.starts_with("/api/flow/") {
            flow_route(shared, &req.path, &req.body)
        } else {
            write_route(shared, &req.path, &req.body)
        };
        return api(&mut stream, answer, false);
    }
    if req.path.starts_with("/api/") {
        return respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"no such route", head_only);
    }
    // The canvas's renderer: the player's own insight part (T35).
    if let Some(rest) = req.path.strip_prefix("/part/") {
        // The published page's own stylesheet, so a card looks in the Studio as it does when published.
        if rest == "insight.css" {
            let css = cobolt_web_bundle::insight::page::insight_css();
            return respond(&mut stream, 200, "OK", "text/css; charset=utf-8", &[], css.as_bytes(), head_only);
        }
        if rest == "look.js" {
            let js = cobolt_web_bundle::insight::page::look_js();
            return respond(&mut stream, 200, "OK", "text/javascript; charset=utf-8", &[], js.as_bytes(), head_only);
        }
        let Some(part) = &shared.part else {
            return respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"the player's insight part is not installed", head_only);
        };
        return match resolve(part, &format!("/{rest}")) {
            Ok(file) => {
                let body = std::fs::read(&file)?;
                respond(&mut stream, 200, "OK", mime_for(&file), &[], &body, head_only)
            }
            Err(ResolveError::NotFound) => respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"not found", head_only),
            Err(ResolveError::Refused(_)) => respond(&mut stream, 403, "Forbidden", "text/plain; charset=utf-8", &[], b"refused", head_only),
        };
    }
    match resolve(&shared.dir, &req.path) {
        Ok(file) if file.file_name().is_some_and(|n| n == "studio-build.json") => {
            respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"not found", head_only)
        }
        Ok(file) => {
            let body = std::fs::read(&file)?;
            respond(&mut stream, 200, "OK", mime_for(&file), &[], &body, head_only)
        }
        Err(ResolveError::NotFound) => respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"not found", head_only),
        Err(ResolveError::Refused(_)) => respond(&mut stream, 403, "Forbidden", "text/plain; charset=utf-8", &[], b"refused", head_only),
    }
}

/// The routes that change the draft.
/// The routes that change the draft, and the canvas's data call (T35): each is a POST of the
/// Studio's own page, as JSON.
const WRITES: &[&str] = &["/api/source/tables", "/api/source/look", "/api/source/add", "/api/patch", "/api/publish", "/api/undo", "/api/redo", "/api/use", "/api/call", "/api/ask", "/api/flow/create", "/api/flow/patch", "/api/flow/undo", "/api/flow/redo"];

/// Why an API request did not do what it asked.
enum ApiError {
    /// The request itself is wrong (400).
    Bad(String),
    /// The project open in the IDE is not the Studio's, or there is none (409).
    Project(String),
    /// Nothing answers the canvas's data, or it failed (503).
    Unavailable(String),
    Insight(InsightError),
}

impl From<InsightError> for ApiError {
    fn from(e: InsightError) -> Self {
        ApiError::Insight(e)
    }
}

/// Runs `f` with a host and the project's root, when the IDE's open project is still the Studio's.
fn with_root<T>(shared: &Shared, f: impl FnOnce(&mut dyn ProjectHost, &crate::root::ProjectRoot) -> Result<T, ApiError>) -> Result<T, ApiError> {
    let mut host = (shared.host)();
    let root = host.project().map_err(|e| ApiError::Project(e.message().to_string()))?;
    let ours = shared.project.lock().unwrap().dir.clone();
    let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(x, y)| x == y);
    if !same(root.dir(), &ours) {
        return Err(ApiError::Project("the IDE has another project open; open the Studio again from it".into()));
    }
    f(host.as_mut(), &root)
}

/// `POST /api/call` `{"id", "frame"}`: the canvas's data, through the IDE's caller. Only a call to
/// `INSIGHT-SERVICE` is relayed: the Studio never runs another of the Backend's programs. Answers
/// `{"returning"}`, the text the part's `answer` reads.
fn call_route(shared: &Shared, body: &[u8]) -> Result<Value, ApiError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| ApiError::Bad(format!("the body is not JSON: {e}")))?;
    let id = v["id"].as_str().and_then(clean_id).ok_or_else(|| ApiError::Bad("\"id\": an insight id".into()))?;
    let frame = v["frame"].as_str().ok_or_else(|| ApiError::Bad("\"frame\": the part's call frame, as text".into()))?;
    let parsed: Value = serde_json::from_str(frame).map_err(|e| ApiError::Bad(format!("the frame is not JSON: {e}")))?;
    if parsed["program"].as_str() != Some(cobolt_insight::player::SERVICE) {
        return Err(ApiError::Bad(format!("the Studio calls {} only", cobolt_insight::player::SERVICE)));
    }
    // The insight the page opened, whose model the claims come from: never another's.
    if parsed["args"][0]["json"]["IQ-INSIGHT"].as_str().map(str::trim) != Some(id) {
        return Err(ApiError::Bad(format!("the frame asks for another insight than {id}")));
    }
    let claims = with_root(shared, |_, root| draft::developer_claims(root, id).map_err(ApiError::from))?;
    let caller = shared.caller.lock().unwrap().clone().ok_or_else(|| ApiError::Unavailable(shared.texts.no_data.clone()))?;
    caller(&DataCall { frame: frame.to_string(), claims }).map(|returning| json!({ "returning": returning })).map_err(ApiError::Unavailable)
}

/// `POST /api/ask` `{"id", "question"}` (T86): the visual the IDE's model chooses for the draft, as `{"plan"}`, or
/// `{"cannot"}`, why the insight has none. The model is told the names of the draft's fields and the question; nothing is
/// changed, the page adds the visual as any other.
fn ask_route(shared: &Shared, body: &[u8]) -> Result<Value, ApiError> {
    use cobolt_insight::ask::{Asking, Question, Reply};
    let v: Value = serde_json::from_slice(body).map_err(|e| ApiError::Bad(format!("the body is not JSON: {e}")))?;
    let id = v["id"].as_str().and_then(clean_id).ok_or_else(|| ApiError::Bad("\"id\": an insight id".into()))?;
    let question = Question::from_json(&json!({ "question": v["question"] }).to_string()).map_err(ApiError::Bad)?;
    let asking = with_root(shared, |_, root| {
        let (insight, fields) = crate::insight::draft_to_ask(root, id)?;
        Ok(Asking::new(&insight, fields, &cobolt_insight::state::now_utc()[..10], &question).for_the_page())
    })?;
    let model = shared.model.lock().unwrap().clone().ok_or_else(|| ApiError::Unavailable("this Studio has no model to ask".into()))?;
    let reply = asking.settle(&mut |told, turns| {
        let turns = turns.iter().map(|t| (t["role"].as_str().unwrap_or_default().to_string(), t["content"].as_str().unwrap_or_default().to_string())).collect();
        // A provider the IDE reaches need not hold an answer to a schema: the model is shown it.
        model(&ModelAsk { system: format!("{}\n\nAnswer with one JSON object of this JSON Schema and nothing else:\n{}", told.system, told.schema), turns })
    });
    Ok(match reply.map_err(ApiError::Unavailable)? {
        Reply::Plan(p) => json!({ "plan": p }),
        Reply::Cannot(why) => json!({ "cannot": why }),
    })
}

fn write_route(shared: &Shared, path: &str, body: &[u8]) -> Result<Value, ApiError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| ApiError::Bad(format!("the body is not JSON: {e}")))?;
    let id = v["id"].as_str().and_then(clean_id).ok_or_else(|| ApiError::Bad("\"id\": an insight id".into()))?.to_string();
    let who = crate::insight::local_user();
    let when = cobolt_insight::state::now_utc();
    let actor = cobolt_insight::state::Actor { who: &who, when: &when };
    with_root(shared, |host, root| {
        // Held while it publishes too: no change is written under it.
        let mut history = shared.history.lock().unwrap();
        if path == "/api/publish" {
            let text = |key: &str| v[key].as_str().map(str::trim).unwrap_or_default().to_string();
            let options = crate::insight::PublishOptions { label: Some(text("label")), notes: text("notes"), reason: Some(text("reason")).filter(|r| !r.is_empty()) };
            let done = crate::insight::publish(host, root, &id, &actor, &options)?;
            // The IDE's project tree shows the new state.
            host.written(&[crate::insight::folder(root, &id)?.join(crate::insight::STATE)]);
            return Ok(done.to_json());
        }
        let changed = match path {
            "/api/patch" => draft::apply_patch(host, root, &id, &actor, Target::Draft, &studio_patch(&v["patch"])?, &mut history),
            "/api/undo" => draft::undo(host, root, &id, &actor, &mut history),
            // `{"id", "query": <flow>, "used": true|false}` (spec 124 T3): the flow's name only; the IDE writes the query.
            "/api/use" => {
                let flow = v["query"].as_str().filter(|n| cobolt_insight::model::is_logical_name(n)).ok_or_else(|| ApiError::Bad("\"query\": a query's name".into()))?;
                draft::use_query(host, root, &id, &actor, flow, v["used"].as_bool().unwrap_or(true), &mut history)
            }
            _ => draft::redo(host, root, &id, &actor, &mut history),
        };
        Ok(for_studio(changed?.to_json()))
    })
}

/// The names of the project's SQL connections, in its order.
fn connections(root: &crate::root::ProjectRoot) -> Result<Vec<String>, ApiError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| ApiError::Project(e.to_string()))?;
    Ok(view.sql_connections.into_iter().map(|c| c.name).collect())
}

/// `text`, a driver's message, with none of `secrets` in it: the longest first, so one inside another leaves nothing.
fn without_secrets(text: String, secrets: &[String]) -> String {
    let mut longest: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    longest.sort_by_key(|s| std::cmp::Reverse(s.len()));
    longest.into_iter().fold(text, |t, s| t.replace(s.as_str(), "•••"))
}

/// **Add data source** in the Sources step (spec 124 T6, R5, R6), as the IDE's window does it, over the same code. Each
/// is a POST of the Studio's page, with `{"kind": "sql"|"indexed"|"csv"|"file"|"rest"|"s3"|"program", "name"}`, where `name` is one
/// `/api/places` lists: never another path or connection string. A CSV file adds `"delimiter"` and `"header"`, a workbook `"header"`,
/// a REST connection `"path"`, what follows its address, and an AWS connection `"path"`, `s3://bucket/folder/file`.
///
/// - `/api/source/tables`: `{"tables": [{"name", "readBy"}]}`, `readBy` the source that reads it already.
/// - `/api/source/look` `{"table"}`: its columns as they would be added, and its first rows.
/// - `/api/source/add` `{"tables": [names]}`: a source of each, written by the IDE; `{"added", "problems"}`.
///
/// The IDE reads the database with the credentials it keeps. None is in an answer, a driver's error included.
fn source_route(shared: &Shared, path: &str, body: &[u8]) -> Result<Value, ApiError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| ApiError::Bad(format!("the body is not JSON: {e}")))?;
    let text = |k: &str| v[k].as_str().filter(|t| !t.is_empty()).map(str::to_string).ok_or_else(|| ApiError::Bad(format!("\"{k}\": a name")));
    let (kind, name) = (text("kind")?, text("name")?);
    let delimiter = match v["delimiter"].as_str() {
        None | Some("") => ',',
        Some(d) => d.chars().next().filter(|_| d.chars().count() == 1).ok_or_else(|| ApiError::Bad("\"delimiter\": one character".into()))?,
    };
    let csv = (delimiter, v["header"].as_bool().unwrap_or(true));
    with_root(shared, |host, root| {
        let (indexed, csvs) = src::local_files(root.dir());
        let (place, listed) = match kind.as_str() {
            "sql" => (src::Place::Sql(name.clone()), connections(root)?),
            "indexed" => (src::Place::Indexed(name.clone()), indexed),
            "csv" => (src::Place::Csv(name.clone()), csvs),
            "program" => (src::Place::Program(name.clone()), src::program_names(root.dir()).0),
            "file" => (src::Place::File(name.clone()), src::document_files(root.dir())),
            "rest" => {
                let path = v["path"].as_str().unwrap_or_default().trim().to_string();
                (src::Place::Rest { connection: name.clone(), path }, src::rest_connections(root))
            }
            "s3" => {
                let path = v["path"].as_str().unwrap_or_default().trim().to_string();
                (src::Place::S3 { connection: name.clone(), path }, src::aws_connections(root))
            }
            _ => return Err(ApiError::Bad("\"kind\": sql, indexed, csv, file, rest, s3 or program".into())),
        };
        if !listed.contains(&name) {
            return Err(ApiError::Bad(format!("the project has no {name} to read tables from")));
        }
        let secrets: Vec<String> = host.sql_credentials().into_values().collect();
        let said = |e: String| without_secrets(e, &secrets);
        let failed = |e: String| ApiError::Unavailable(said(e));
        let (existing, _) = crate::insight_model::project_sources(root).map_err(ApiError::Project)?;
        match path {
            "/api/source/tables" => {
                let env = crate::tools::insight::sql_env(&*host);
                let tables = place.tables(root, &env).map_err(failed)?;
                let rows: Vec<Value> = tables
                    .into_iter()
                    .map(|t| json!({"readBy": existing.iter().find(|d| place.read_by(d, &t)).map(|d| d.name.clone()), "name": t}))
                    .collect();
                Ok(json!({"tables": rows}))
            }
            "/api/source/look" => {
                let env = crate::tools::insight::sql_env(&*host);
                let d = src::read_table(root, &place, &text("table")?, csv, &env).map_err(failed)?;
                let columns: Vec<Value> = d
                    .picks
                    .iter()
                    .map(|p| json!({"name": p.found.name, "from": p.found.from, "type": p.found.kind, "key": p.key, "sensitivity": p.sensitivity, "why": p.why}))
                    .collect();
                Ok(json!({"table": d.table, "columns": columns, "rows": d.preview.rows}))
            }
            _ => {
                let mut tables: Vec<src::Ticked> = Vec::new();
                for t in v["tables"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if !tables.iter().any(|x| x.table == t) {
                        tables.push(src::Ticked { table: t.to_string(), ..Default::default() });
                    }
                }
                if tables.is_empty() {
                    return Err(ApiError::Bad("\"tables\": the tables to add".into()));
                }
                // A file is its own one table.
                if place.is_file() && tables.iter().any(|t| t.table != name) {
                    return Err(ApiError::Bad(format!("{name} is its own one table")));
                }
                let sources = {
                    let env = crate::tools::insight::sql_env(&*host);
                    src::sources_of(root, &place, tables, csv, &env, &existing)
                };
                let sources = sources.map_err(|p| ApiError::Insight(InsightError::Invalid(p.into_iter().map(&said).collect())))?;
                let (mut added, mut problems) = (Vec::new(), Vec::new());
                for ds in &sources {
                    match src::add_source(host, root, ds) {
                        Ok(a) => added.push(json!({"name": ds.name, "table": ds.table.name, "file": a.rel, "from": ds.table.from.clone().unwrap_or_else(|| name.clone())})),
                        Err(e) => problems.push(format!("{}: {}", ds.name, said(e))),
                    }
                }
                Ok(json!({"added": added, "problems": problems}))
            }
        }
    })
}

/// `POST /api/flow/create` `{"name", "label"}`, `/api/flow/patch` `{"name", "patch"}`, `/api/flow/undo` and
/// `/api/flow/redo` `{"name"}`: a flow made or changed (spec 118 T14), written through the IDE's host.
fn flow_route(shared: &Shared, path: &str, body: &[u8]) -> Result<Value, ApiError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| ApiError::Bad(format!("the body is not JSON: {e}")))?;
    let name = v["name"].as_str().filter(|n| cobolt_insight::model::is_logical_name(n)).ok_or_else(|| ApiError::Bad("\"name\": a query's name".into()))?.to_string();
    with_root(shared, |host, root| {
        let mut history = shared.history.lock().unwrap();
        let answer = match path {
            // With `"source"`, a query of that data source and its Output (spec 124 R8); else a blank flow.
            "/api/flow/create" => match v["source"].as_str().filter(|s| !s.is_empty()) {
                Some(source) => crate::insight_flow::create_from_source(host, root, &name, v["label"].as_str().unwrap_or_default(), source),
                None => crate::insight_flow::create(host, root, &name, v["label"].as_str().unwrap_or_default()),
            },
            "/api/flow/patch" => crate::insight_flow::apply_patch(host, root, &name, &v["patch"], &mut history),
            "/api/flow/undo" => crate::insight_flow::undo(host, root, &name, &mut history),
            _ => crate::insight_flow::redo(host, root, &name, &mut history),
        };
        Ok(answer?)
    })
}

/// Every published version, newest first, as the Versions panel lists it (M15): its record, the targets that serve it, and
/// why its files cannot be trusted when they differ from its hashes.
fn versions_json(root: &ProjectRoot, id: &str) -> Result<Value, ApiError> {
    let live = crate::insight::read_state(root, id)?.map(|s| s.live).unwrap_or_default();
    let versions: Vec<Value> = crate::insight::versions(root, id)?
        .into_iter()
        .map(|v| {
            let targets: Vec<&String> = live.iter().filter(|(_, n)| **n == v.number).map(|(t, _)| t).collect();
            let mut out = json!({ "number": v.number, "live": targets, "problem": v.verified.err() });
            if let Some(i) = v.info {
                out["label"] = json!(i.label);
                out["notes"] = json!(i.notes);
                out["author"] = json!(i.author);
                out["time"] = json!(i.time);
            }
            out
        })
        .collect();
    Ok(json!({ "versions": versions }))
}

/// An answer about an insight as the Studio is given it (T52; the rule of 2026-12-11): each query's dataset in place of
/// its text. A query whose text is not one of the grammar has no dataset; `queryProblems` says why, by its id.
fn for_studio(mut v: Value) -> Value {
    let mut problems = serde_json::Map::new();
    if let Some(queries) = v["insight"]["queries"].as_array_mut() {
        for q in queries.iter_mut() {
            let Ok(query) = serde_json::from_value::<cobolt_insight::model::insight::Query>(q.clone()) else {
                if let Some(o) = q.as_object_mut() {
                    o.remove("text");
                }
                continue;
            };
            let (shown, problem) = query.for_studio();
            if let Some(p) = problem {
                problems.insert(query.id.clone(), json!(p));
            }
            *q = serde_json::to_value(shown).unwrap_or(Value::Null);
        }
    }
    v["queryProblems"] = Value::Object(problems);
    v
}

/// The Studio's patch, checked: it writes a query as a dataset, never as text (T52). A dataset replaced in a query is
/// added, as the stored query holds text and no dataset; the IDE writes the text when it stores the draft.
fn studio_patch(patch: &Value) -> Result<Value, ApiError> {
    fn has_text(v: &Value) -> bool {
        match v {
            Value::Object(o) => o.get("text").is_some_and(|t| !t.as_str().unwrap_or("x").is_empty()) || o.get("queries").is_some_and(has_text_in_queries),
            _ => false,
        }
    }
    fn has_text_in_queries(v: &Value) -> bool {
        v.as_array().is_some_and(|a| a.iter().any(has_text))
    }
    let ops = patch.as_array().ok_or_else(|| ApiError::Bad("patch: an array of operations".into()))?;
    let mut out = Vec::with_capacity(ops.len());
    for op in ops {
        let path = op["path"].as_str().unwrap_or_default();
        let value = &op["value"];
        let segments: Vec<&str> = path.split('/').skip(1).collect();
        let refused = match segments.as_slice() {
            ["queries", _, "text", ..] => true,
            ["queries", _] => has_text(value),
            ["queries"] => has_text_in_queries(value) || has_text(value),
            [] => value.get("queries").is_some_and(has_text_in_queries),
            _ => false,
        };
        if refused {
            return Err(ApiError::Bad(format!("{path}: the Studio writes a query as its dataset (tables, joins, fields), not as text")));
        }
        let mut op = op.clone();
        if matches!(segments.as_slice(), ["queries", _, "dataset"]) && op["op"] == "replace" {
            op["op"] = json!("add");
        }
        out.push(op);
    }
    Ok(Value::Array(out))
}

/// `GET /api/sample?table=<logical table>`: the first rows of the data source that holds that table, as
/// `{"table", "source", "columns", "rows"}`.
fn sample(host: &dyn ProjectHost, root: &crate::root::ProjectRoot, table: &str) -> Result<Value, ApiError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| ApiError::Project(e.to_string()))?;
    for r in &view.datasources {
        let Ok(text) = root.resolve(r).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string())) else { continue };
        let Ok(ds) = cobolt_insight::model::DataSource::from_toml(&text) else { continue };
        if ds.table.name.eq_ignore_ascii_case(table) {
            let p = crate::tools::insight::preview(host, root, &ds).map_err(ApiError::Unavailable)?;
            return Ok(json!({"table": ds.table.name, "source": ds.name, "columns": p.columns, "rows": p.rows}));
        }
    }
    Err(ApiError::Bad(format!("no data source of the project holds the table {table}")))
}

/// An API answer as JSON: the value, or `{"error", …}` with its status.
fn api(stream: &mut TcpStream, answer: Result<Value, ApiError>, head_only: bool) -> std::io::Result<()> {
    let (status, reason, body) = match answer {
        Ok(v) => (200, "OK", v),
        Err(ApiError::Bad(m)) => (400, "Bad Request", json!({"error": m})),
        Err(ApiError::Project(m)) => (409, "Conflict", json!({"error": m})),
        Err(ApiError::Unavailable(m)) => (503, "Service Unavailable", json!({"error": m})),
        Err(ApiError::Insight(InsightError::Refused(r))) => (409, "Conflict", json!({"error": r.to_string(), "rule": r.rule})),
        Err(ApiError::Insight(InsightError::Invalid(p))) => (422, "Unprocessable Content", json!({"error": p.join("\n"), "problems": p})),
        Err(ApiError::Insight(InsightError::Failed(m))) => (409, "Conflict", json!({"error": m})),
    };
    respond(stream, status, reason, "application/json; charset=utf-8", &[], body.to_string().as_bytes(), head_only)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 124 R6: a driver's message reaches the browser without the user or the password the IDE keeps.
    #[test]
    fn a_drivers_message_carries_no_credential() {
        let secrets = ["app".to_string(), "app-S3cret".to_string(), String::new()];
        let said = without_secrets("password app-S3cret refused for user app".into(), &secrets);
        assert_eq!(said, "password ••• refused for user •••");
    }

    #[test]
    fn the_cookie_and_query_readers_take_only_their_own_names() {
        assert_eq!(session_cookie(Some("a=1; prc_studio=abc; b=2")), Some("abc"));
        assert_eq!(session_cookie(Some("xprc_studio=abc")), None);
        assert_eq!(session_cookie(Some("prc_studiox=abc")), None);
        assert_eq!(query_value("a=1&insight=sales-2026", "insight"), Some("sales-2026"));
        assert_eq!(clean_id("sales-2026"), Some("sales-2026"));
        assert_eq!(clean_id("../x"), None);
        assert_eq!(clean_id("a\"b"), None);
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
