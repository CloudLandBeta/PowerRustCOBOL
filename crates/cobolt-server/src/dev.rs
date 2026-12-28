// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The development loop (WASM-003 R20): start the backend from its project
//! folder, see its log, stop it. It is the same server as the built binary —
//! the same code path, the same checks — with these differences only, all of
//! them named in the log:
//!
//! * the backend's programs are read from `backend/src` (no build);
//! * with no `backend.toml`, it listens on **loopback** with plain `ws://`
//!   (allowed for loopback in a development run, WASM-003 R5) on a free port;
//! * a **development token** (HS256, signed with a secret made fresh for the
//!   run) is accepted — `unsafe_dev_token_secret`, which a release start
//!   refuses (WASM-003 Q5, WASM-013 R11);
//! * any `Origin` is accepted.
//!
//! The IDE calls [`DevServer::start`], shows [`DevServer::log_lines`] in the
//! Output panel, hands [`DevServer::dev_token`] to the Run Form it launches,
//! and calls [`DevServer::stop`]. `rcrun backend run` is the same thing for a
//! terminal.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::backend::Backend;
use crate::config::{RunMode, ServerConfig};
use crate::log::{LogRecord, LogSink, MemorySink};
use crate::serve::{Options, ServerHandle};

/// The memory sink, and each record also printed to standard error as it
/// happens — `rcrun backend run`'s live log, which the IDE's Output panel
/// reads from the child process (WASM-003 R20).
struct EchoSink(MemorySink);

impl LogSink for EchoSink {
    fn emit(&self, record: &LogRecord) {
        self.0.emit(record);
        // As `StdoutSink`: the IDE that reads this may be gone, and a lost line must not panic the call's thread (T46).
        if let Ok(line) = serde_json::to_string(record) {
            use std::io::Write;
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
    }
}

/// What a development run is told.
#[derive(Debug, Clone, Default)]
pub struct DevOptions {
    /// The project's `backend/` folder.
    pub backend_dir: PathBuf,
    /// `host:port` to listen on; default `127.0.0.1:0` (a free port).
    pub listen: Option<String>,
    /// The project's `[backend] state`.
    pub state: crate::backend::StateMode,
    /// Also print each log record to standard error as it is written.
    pub echo: bool,
    /// The origin of the page that talks to this backend (`http://127.0.0.1:PORT`, the Preview's dev server)
    /// (WASM-013 R12). Only that origin is accepted — plus a client that sends none, which a browser never does.
    /// `None`: any origin is accepted, with a warning (a caller that has not been told its page's origin yet).
    pub page_origin: Option<String>,
}

pub struct DevServer {
    handle: ServerHandle,
    sink: MemorySink,
    secret: String,
    /// `ws://127.0.0.1:PORT/ws` (or `wss://` when the folder's `backend.toml` has TLS).
    pub url: String,
    /// The Backend's contract version, which a client names in its `hello`.
    contract: String,
    /// How many calls one connection may have in flight (`[limits] max_calls_per_connection`).
    calls_per_connection: usize,
    /// The certificate a `wss://` run presents, for the relay to trust (`[tls] cert_chain`).
    cert_pem: Option<Vec<u8>>,
}

fn fresh_secret() -> String {
    let mut b = [0u8; 24];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A development token: HS256, `sub`, `roles`, valid `ttl_secs`.
pub fn mint_dev_token(secret: &str, sub: &str, roles: &[&str], ttl_secs: i64) -> String {
    mint_dev_token_with(secret, sub, roles, &BTreeMap::new(), ttl_secs).unwrap_or_default()
}

/// The names a token's validity rests on: never a simulated claim.
const RESERVED_CLAIMS: [&str; 9] = ["sub", "roles", "groups", "iat", "exp", "nbf", "iss", "aud", "jti"];

/// A development token whose payload also carries `claims`, which the programs read with `COBOL::"WS-CLAIM"` as they read a
/// signed-in caller's (spec 117 §4.2: in the IDE, *Viewing as* simulates claims, developer-only). A name the token's
/// validity or roles rest on is refused.
pub fn mint_dev_token_with(secret: &str, sub: &str, roles: &[&str], claims: &BTreeMap<String, String>, ttl_secs: i64) -> Result<String, String> {
    let mut body = serde_json::Map::new();
    for (name, value) in claims {
        if RESERVED_CLAIMS.contains(&name.as_str()) || name.trim().is_empty() {
            return Err(format!("“{name}” is not a claim a development identity may set"));
        }
        body.insert(name.clone(), serde_json::Value::String(value.clone()));
    }
    let now = crate::jwt::now();
    body.insert("sub".into(), serde_json::json!(sub));
    body.insert("roles".into(), serde_json::json!(roles));
    body.insert("iat".into(), serde_json::json!(now));
    body.insert("exp".into(), serde_json::json!(now + ttl_secs));
    body.insert("iss".into(), serde_json::json!("prc-dev"));
    let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).map_err(|e| e.to_string())?;
    jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256), &serde_json::Value::Object(body), &key).map_err(|e| e.to_string())
}

/// The Preview's page, served at `origin`, is the one browser page this run accepts, and it may sign in (BUG-033): `[identity]
/// origins` written for the site would shut it out. With none written, they are the server's.
fn admit_page(cfg: &mut ServerConfig, origin: &str) {
    cfg.server.allowed_origins = vec![origin.to_owned()];
    cfg.server.allow_missing_origin = true;
    if let Some(identity) = cfg.identity.as_mut().filter(|i| !i.origins.is_empty()) {
        identity.origins.push(origin.to_owned());
    }
}

impl DevServer {
    /// The development server on the interpreter, as `rcrun backend run` has always run it.
    pub fn start(opts: &DevOptions) -> Result<DevServer, Vec<String>> {
        Self::start_on(opts, None)
    }

    /// The development server on `engine`: what runs the exported programs. `None` is the interpreter. `rcrun backend run
    /// --engine wasm` passes the Backend's module on the Backend engine, so what will ship can be tried before it ships
    /// (spec 114 R18); the server, its limits and its channel are the same either way.
    pub fn start_on(opts: &DevOptions, engine: Option<Arc<dyn crate::engine::Engine>>) -> Result<DevServer, Vec<String>> {
        let mut backend = Backend::load(&opts.backend_dir)?;
        backend.state = opts.state;
        let secret = fresh_secret();
        let path = opts.backend_dir.join("backend.toml");
        let mut cfg = if path.exists() { ServerConfig::load(&path).map_err(|e| vec![e])? } else { ServerConfig::default() };
        if cfg.server.listen.is_none() || opts.listen.is_some() {
            cfg.server.listen = Some(opts.listen.clone().unwrap_or_else(|| "127.0.0.1:0".to_string()));
        }
        cfg.unsafe_dev_token_secret = Some(crate::config::Secret::new(secret.clone()));
        match &opts.page_origin {
            Some(origin) => {
                admit_page(&mut cfg, origin);
            }
            None => {
                cfg.unsafe_allow_any_origin = true;
                if opts.echo {
                    eprintln!("warning: no page origin was given (--page-origin): this development backend accepts a browser from any origin");
                }
            }
        }
        let resolved = cfg.resolve(RunMode::Development, &opts.backend_dir)?;
        let tls = resolved.tls.is_some();
        let contract = backend.interface.contract.clone();
        let calls_per_connection = resolved.limits.max_calls_per_connection.max(1);
        let cert_pem = cfg.tls.cert_chain.as_ref().and_then(|p| std::fs::read(if p.is_absolute() { p.clone() } else { opts.backend_dir.join(p) }).ok());
        let sink = MemorySink::new();
        let to: Arc<dyn LogSink> = if opts.echo { Arc::new(EchoSink(sink.clone())) } else { Arc::new(sink.clone()) };
        // The project folder, which `rcrun backend run` anchors INSIGHT-SERVICE's `.` to: its materialized flows are
        // refreshed there on schedule (spec 118 T19).
        let insights_root = opts.backend_dir.parent().map(std::path::Path::to_path_buf);
        let handle = crate::serve::start(resolved, backend, Options { sink: Some(to), fetcher: None, identity_http: None, engine, insights_root }).map_err(|e| vec![e])?;
        let url = format!("{}://{}/ws", if tls { "wss" } else { "ws" }, handle.addr);
        Ok(DevServer { handle, sink, secret, url, contract, calls_per_connection, cert_pem })
    }

    pub fn addr(&self) -> std::net::SocketAddr {
        self.handle.addr
    }

    /// A token this run accepts.
    pub fn dev_token(&self, sub: &str, roles: &[&str]) -> String {
        mint_dev_token(&self.secret, sub, roles, 3600)
    }

    /// A token this run accepts, carrying `claims` too (a model's row policy reads one, such as
    /// `regions`; spec 117 T40's desktop check signs in with one).
    pub fn dev_token_with(&self, sub: &str, roles: &[&str], claims: &BTreeMap<String, String>) -> Result<String, String> {
        mint_dev_token_with(&self.secret, sub, roles, claims, 3600)
    }

    /// The log so far, one JSON line per record (never a token).
    pub fn log_lines(&self) -> Vec<String> {
        self.sink.lines()
    }

    pub fn stop(self) {
        self.handle.stop();
    }

    /// The relay to this run for the IDE's Visual Insight Studio (spec 117 T35): calls made as a simulated identity.
    #[cfg(feature = "client")]
    pub fn relay(&self) -> Relay {
        Relay {
            url: self.url.clone(),
            secret: self.secret.clone(),
            contract: self.contract.clone(),
            cert_pem: self.cert_pem.clone(),
            slots: self.calls_per_connection,
            clients: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

/// What starts a reply line of the relay on standard output (`rcrun backend run --relay`); the IDE mirrors it.
pub const RELAY_REPLY: &str = "relay-reply ";

/// **The development relay** (spec 117 T35). The IDE's Visual Insight Studio asks the project's Backend for a visual's data
/// as the developer — or, later, as the identity *Viewing as* simulates (§4.2) — without holding a token or opening a
/// socket of its own: `rcrun backend run --relay` reads one request per line on standard input, from the IDE that started
/// it, and this relay makes the call through the run's own WebSocket endpoint with a development token that carries the
/// simulated claims. So the call is checked, limited, run and logged exactly as a browser's would be, and the run's
/// secret never leaves the process.
#[cfg(feature = "client")]
pub struct Relay {
    url: String,
    secret: String,
    contract: String,
    cert_pem: Option<Vec<u8>>,
    slots: usize,
    /// One connection per simulated identity (the claims, as JSON), with its calls in flight.
    clients: std::sync::Mutex<std::collections::HashMap<String, (crate::client::WsClient, Arc<Slots>)>>,
}

/// A connection's calls in flight, kept within what the server allows one connection, so a page that asks for many visuals
/// at once waits instead of being refused.
#[cfg(feature = "client")]
struct Slots {
    free: std::sync::Mutex<usize>,
    freed: std::sync::Condvar,
}

#[cfg(feature = "client")]
impl Slots {
    fn take(&self) {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while *free == 0 {
            free = self.freed.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        *free -= 1;
    }
    fn give(&self) {
        *self.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.freed.notify_one();
    }
}

/// The relay's token: minted afresh each time the client asks, so a long session never holds an expired one.
#[cfg(feature = "client")]
struct Minted {
    secret: String,
    claims: BTreeMap<String, String>,
}

#[cfg(feature = "client")]
impl crate::client::TokenSource for Minted {
    fn token(&self) -> Option<String> {
        mint_dev_token_with(&self.secret, RELAY_SUBJECT, &[], &self.claims, 3600).ok()
    }
    fn refresh(&self) -> Option<String> {
        self.token()
    }
}

/// Who the relay's calls come from: the developer, as the development token says.
pub const RELAY_SUBJECT: &str = "developer";

#[cfg(feature = "client")]
impl Relay {
    /// Call with `frame` — a remote-call frame's JSON text (`{"program", "args": [{"mode", "json"}], "returning"}`, as
    /// the player builds it) — as an identity with `claims` and no roles (the developer in the Studio, an Owner, belongs to
    /// no identity-provider group). Answers the `RETURNING` group's JSON text, or why the call failed.
    pub fn call(&self, claims: &BTreeMap<String, String>, frame: &str) -> Result<String, String> {
        let request = request_of(frame)?;
        // The claims are checked before a connection is made for them.
        mint_dev_token_with(&self.secret, RELAY_SUBJECT, &[], claims, 60)?;
        let key = serde_json::to_string(claims).unwrap_or_default();
        let (client, slots) = {
            let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            let entry = clients.entry(key).or_insert_with(|| {
                let mut cfg = crate::client::ClientConfig::new(self.url.clone(), self.contract.clone());
                cfg.client_name = format!("prc-studio-relay/{}", env!("CARGO_PKG_VERSION"));
                cfg.extra_root_pem = self.cert_pem.clone();
                cfg.token = Some(Arc::new(Minted { secret: self.secret.clone(), claims: claims.clone() }));
                (crate::client::WsClient::new(cfg), Arc::new(Slots { free: std::sync::Mutex::new(self.slots), freed: std::sync::Condvar::new() }))
            });
            (entry.0.clone(), entry.1.clone())
        };
        slots.take();
        let mut client = client;
        let reply = cobolt_wire::call::Transport::call(&mut client, &request);
        slots.give();
        let reply = reply.map_err(|e| e.to_string())?;
        Ok(reply.returning.unwrap_or_default())
    }

    /// One request line, `{"id": N, "claims": {name: value}, "frame": "…"}`, answered as the line to print after
    /// [`RELAY_REPLY`]: `{"id": N, "returning": "…"}` or `{"id": N, "error": "…"}`.
    pub fn answer_line(&self, line: &str) -> String {
        let parsed: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return serde_json::json!({"id": null, "error": format!("not a relay request: {e}")}).to_string(),
        };
        let id = parsed.get("id").cloned().unwrap_or(serde_json::Value::Null);
        let claims: Result<BTreeMap<String, String>, String> = match parsed.get("claims") {
            None | Some(serde_json::Value::Null) => Ok(BTreeMap::new()),
            Some(serde_json::Value::Object(m)) => m
                .iter()
                .map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())).ok_or_else(|| format!("the claim {k} is not text")))
                .collect(),
            Some(_) => Err("claims is not an object".to_string()),
        };
        let answer = claims.and_then(|claims| match parsed.get("frame").and_then(|f| f.as_str()) {
            Some(frame) => self.call(&claims, frame),
            None => Err("the request has no frame".to_string()),
        });
        match answer {
            Ok(returning) => serde_json::json!({"id": id, "returning": returning}).to_string(),
            Err(error) => serde_json::json!({"id": id, "error": error}).to_string(),
        }
    }
}

/// A remote-call frame's JSON text, as a call.
#[cfg(feature = "client")]
fn request_of(frame: &str) -> Result<cobolt_wire::call::CallRequest, String> {
    use cobolt_wire::call::{ArgMode, ArgPayload, CallRequest};
    let v: serde_json::Value = serde_json::from_str(frame).map_err(|e| format!("the frame is not JSON: {e}"))?;
    let program = v.get("program").and_then(|p| p.as_str()).filter(|p| !p.trim().is_empty()).ok_or("the frame names no program")?;
    let mut args = Vec::new();
    for a in v.get("args").and_then(|a| a.as_array()).map(Vec::as_slice).unwrap_or_default() {
        let mode = match a.get("mode").and_then(|m| m.as_str()) {
            Some("value") => ArgMode::Value,
            Some("reference") => ArgMode::Reference,
            other => return Err(format!("an argument's mode is {other:?}, not value or reference")),
        };
        let json = a.get("json").ok_or("an argument has no json")?;
        args.push(ArgPayload { mode, json: json.to_string() });
    }
    let wants_returning = v.get("returning").and_then(|r| r.as_bool()).unwrap_or(false);
    Ok(CallRequest { program: program.trim().to_ascii_uppercase(), args, wants_returning, idempotency_key: None })
}

/// Write the interface description of the backend in `backend_dir` to
/// `contract/interface.json` (what Build does, and the frontend's Check reads).
pub fn write_interface(backend_dir: &Path) -> Result<PathBuf, Vec<String>> {
    let backend = Backend::load(backend_dir)?;
    let out = backend_dir.join("contract").join("interface.json");
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| vec![format!("{}: {e}", parent.display())])?;
    }
    std::fs::write(&out, backend.interface.to_json()).map_err(|e| vec![format!("{}: {e}", out.display())])?;
    Ok(out)
}

/// Record the backend's current interface as **released**: copy it to
/// `contract/released/<contract>.json`. Later builds compare against it and a
/// release build fails on a breaking change (WASM-014 R5). A contract version
/// that was already released is never overwritten with a different interface —
/// that is the point of a released version — so the call fails instead.
pub fn release_interface(backend_dir: &Path) -> Result<PathBuf, Vec<String>> {
    let backend = Backend::load(backend_dir)?;
    let dir = backend_dir.join("contract").join("released");
    std::fs::create_dir_all(&dir).map_err(|e| vec![format!("{}: {e}", dir.display())])?;
    let out = dir.join(format!("{}.json", backend.interface.contract));
    let text = backend.interface.to_json();
    if let Ok(existing) = std::fs::read_to_string(&out) {
        if existing.trim() != text.trim() {
            return Err(vec![format!(
                "contract {} was released already with a different interface ({}): raise the version in exports.toml to release this one",
                backend.interface.contract,
                out.display()
            )]);
        }
        return Ok(out);
    }
    std::fs::write(&out, text).map_err(|e| vec![format!("{}: {e}", out.display())])?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BUG-033: the Preview's page signs in whether or not the project wrote the origins of its site.
    #[test]
    fn the_previews_page_may_sign_in() {
        let page = "http://127.0.0.1:5173";
        let origins = |written: &str| {
            let text = format!("[server]\nallowed_origins = [\"https://shop.example.com\"]\n[identity]\nprovider = \"keycloak\"\n{written}cookie_key = \"AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=\"\n[identity.settings]\nissuer = \"https://idp.example.test/realms/shop\"\nclient_id = \"shop\"\n");
            let mut cfg = ServerConfig::from_toml(&text).unwrap();
            cfg.server.listen = Some("127.0.0.1:0".into());
            admit_page(&mut cfg, page);
            cfg.resolve(RunMode::Development, std::path::Path::new(".")).unwrap().identity.unwrap().origins
        };
        assert_eq!(origins(""), [page]);
        assert_eq!(origins("origins = [\"https://shop.example.com\"]\n"), ["https://shop.example.com", page]);
    }
}
