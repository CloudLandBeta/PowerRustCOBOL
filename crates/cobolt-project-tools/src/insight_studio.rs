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
//! `GET /api/session[?insight=<id>]` answers the project, the IDE's language, the insight asked for and the
//! project's insights ([`StudioProject`]), read from disk on every request so the states are current.
//! The draft's own routes are T33's.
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

use crate::web::devserver::{host_is_ours, mime_for, resolve, ResolveError};

/// How long a launch URL stays good if no browser opens it.
pub const LAUNCH_TTL: Duration = Duration::from_secs(120);
/// The session cookie's name.
pub const COOKIE: &str = "prc_studio";
/// The Studio built where the IDE finds its other assets, unless this names another folder.
pub const STUDIO_DIR_ENV: &str = "PRC_INSIGHT_STUDIO_DIR";
const MAX_HEAD: usize = 16 * 1024;

/// The content policy of every answer: the Studio's own files, WebAssembly compiled from them, and requests
/// to this server only.
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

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
}

struct Shared {
    port: u16,
    dir: PathBuf,
    secret: String,
    texts: StudioTexts,
    project: Mutex<StudioProject>,
    launches: Mutex<HashMap<String, Instant>>,
    stop: AtomicBool,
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
pub fn start(dir: &Path, project: StudioProject, texts: StudioTexts) -> Result<StudioServer, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join("index.html").is_file() {
        return Err(format!("{}: the Studio is not built there", dir.display()));
    }
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).map_err(|e| format!("cannot listen on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let shared = Arc::new(Shared {
        port,
        dir,
        secret: random_hex()?,
        texts,
        project: Mutex::new(project),
        launches: Mutex::new(HashMap::new()),
        stop: AtomicBool::new(false),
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
        let token = random_hex()?;
        let mut launches = self.shared.launches.lock().unwrap();
        launches.retain(|_, at| at.elapsed() < LAUNCH_TTL);
        launches.insert(token.clone(), Instant::now());
        let query = insight.and_then(clean_id).map(|i| format!("?insight={i}")).unwrap_or_default();
        Ok(format!("http://127.0.0.1:{}/launch/{token}{query}", self.shared.port))
    }

    /// The project the Studio answers for, when the IDE's changes (another project, a new insight, the language).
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
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut reader = BufReader::new(stream.take(MAX_HEAD as u64));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return None;
    }
    let (mut host, mut cookie) = (None, None);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 {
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
            }
        }
    }
    let target = target.split('#').next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Some(Request { method, path: path.to_owned(), query: query.to_owned(), host, cookie })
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

/// `api/session`'s answer.
pub fn session_json(project: &StudioProject, insight: Option<&str>) -> Value {
    let overview = crate::insight::overview(&project.dir, &project.insights, &[], &[]);
    let row = |r: &crate::insight::InsightRow| json!({"id": r.id, "name": r.name, "state": r.state, "live": r.live});
    let chosen = insight.and_then(|id| overview.insights.iter().find(|r| r.id == id)).map(row);
    json!({
        "project": project.name,
        "lang": project.lang,
        "insight": chosen,
        "insights": overview.insights.iter().map(row).collect::<Vec<_>>(),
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
    if req.method != "GET" && !head_only {
        return respond(&mut stream, 405, "Method Not Allowed", "text/plain; charset=utf-8", &[("Allow", "GET, HEAD".into())], b"method not allowed", false);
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
        let to = query_value(&req.query, "insight").and_then(clean_id).map(|i| format!("/#insight={i}")).unwrap_or_else(|| "/".into());
        let cookie = format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/", shared.secret);
        return respond(&mut stream, 303, "See Other", "text/plain; charset=utf-8", &[("Location", to), ("Set-Cookie", cookie)], b"", false);
    }
    if !session_cookie(req.cookie.as_deref()).is_some_and(|c| same(c, &shared.secret)) {
        return not_launched(&mut stream, shared, head_only);
    }
    if req.path == "/api/session" {
        let project = shared.project.lock().unwrap().clone();
        let body = session_json(&project, query_value(&req.query, "insight").and_then(clean_id)).to_string();
        return respond(&mut stream, 200, "OK", "application/json; charset=utf-8", &[], body.as_bytes(), head_only);
    }
    if req.path.starts_with("/api/") {
        return respond(&mut stream, 404, "Not Found", "text/plain; charset=utf-8", &[], b"no such route", head_only);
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

#[cfg(test)]
mod tests {
    use super::*;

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
