// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The server: listen, accept, authenticate, run (WASM-003 R5-R21).
//!
//! The order of everything a connection and a call go through is the security
//! model, so it is written down here once:
//!
//! **Connection.** accept TCP → connection limit → TLS (when configured) →
//! hyper reads the HTTP head within the handshake timeout and under its size
//! cap → the closed route table (`/health`, `/dl/<token>`, the WebSocket
//! upgrade on `/` or `/ws`, 404 for the rest) → **Origin check** (R14) →
//! upgrade, with the frame and message size capped → the first message must
//! be `hello` within the handshake timeout, and its versions are negotiated
//! (WASM-014 R2).
//!
//! **Call.** rate limit (connection) → *if the program is not public*, a valid
//! token (an unknown name is answered as "no token" to an unauthenticated
//! caller, so names cannot be enumerated) → program lookup (only exported
//! programs exist) → rate limit (user) → role → concurrency permits → the
//! program runs on a worker thread, isolated, under a deadline → the answer is
//! projected to the contract the caller was built against.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::value::RawValue;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, Semaphore};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

use axum::body::Body;
use axum::extract::{FromRef, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;

use cobolt_wire::contract::{InterfaceDescription, PROTOCOL, PROTOCOL_MIN};
use cobolt_wire::error::{codes, CallError, ErrorClass};
use cobolt_wire::mapping;
use cobolt_wire::call::BackendFiles;
use cobolt_wire::proto::{self, Accepted, AuthOk, ClientFrame, ErrorMsg, Event, FileUrl, Mode, Progress, PutDone, PutReady, Reply, ServerHello, SubEnd, Subscribed, Unsubscribed};

use crate::backend::{parse_semver, Backend, ExportedProgram, StateMode};
use crate::config::Resolved;
use crate::engine::{Engine, EngineSession, ExecOptions, ExecResult};
use crate::files::FileStore;
use crate::http;
use crate::idem;
use crate::jwks::{HttpFetcher, Jwks, JwksFetcher};
use crate::jwt::{Claims, TokenValidator};
use crate::limits::{Bucket, KeyedLimiter};
use crate::log::{LogRecord, LogSink, StdoutSink};

/// Counters, for the health probe and the tests.
#[derive(Default)]
pub struct Stats {
    pub connections_total: AtomicU64,
    pub connections_open: AtomicUsize,
    pub calls_ok: AtomicU64,
    pub calls_failed: AtomicU64,
    pub refused_origin: AtomicU64,
    /// Stream subscriptions running now (WASM-014 R14: none for a client that has gone).
    pub subscriptions_active: AtomicUsize,
    /// Calls answered from the idempotency store without running the program again.
    pub replays: AtomicU64,
}

/// Options that are not configuration: what a test or an embedding supplies.
#[derive(Default)]
pub struct Options {
    pub sink: Option<Arc<dyn LogSink>>,
    pub fetcher: Option<Arc<dyn JwksFetcher>>,
    /// How the identity service reaches the provider and reCAPTCHA (WASM-009); a test's mock, or
    /// `None` for the real HTTPS client.
    pub identity_http: Option<Arc<dyn crate::identity::client::Http>>,
    /// What runs the exported programs (spec 114). `None` is the interpreter, in a build that has it;
    /// a build without the `interpreter` feature must pass one.
    pub engine: Option<Arc<dyn Engine>>,
    /// The folder that holds `insights/` and `data/`, as INSIGHT-SERVICE's `.` resolves: where the materialized flows
    /// are refreshed on their schedule (spec 118 T19, [`crate::refresh`]). `None`: nothing is refreshed on schedule.
    pub insights_root: Option<std::path::PathBuf>,
}

/// The engine a server uses when its [`Options`] name none.
#[cfg(feature = "interpreter")]
pub(crate) fn default_engine() -> Result<Arc<dyn Engine>, String> {
    Ok(Arc::new(crate::exec::InterpreterEngine))
}

#[cfg(not(feature = "interpreter"))]
pub(crate) fn default_engine() -> Result<Arc<dyn Engine>, String> {
    Err("this build of the server has no engine to run the exported programs: name one in Options::engine".to_string())
}

pub(crate) struct Shared {
    pub cfg: Arc<Resolved>,
    pub backend: Arc<Backend>,
    pub engine: Arc<dyn Engine>,
    pub validator: Arc<TokenValidator>,
    pub sink: Arc<dyn LogSink>,
    pub tls: Option<tokio_native_tls::TlsAcceptor>,
    pub user_limiter: KeyedLimiter,
    pub calls: Arc<Semaphore>,
    pub next_conn: AtomicU64,
    pub next_call: AtomicU64,
    pub stats: Stats,
    pub jwks: Option<Arc<Jwks>>,
    pub shutdown: watch::Receiver<bool>,
    pub idem: idem::Store,
    pub files: Arc<FileStore>,
    /// The `/auth/*` routes, when `backend.toml` has an `[identity]` section (WASM-009 D5).
    pub auth: Option<Arc<crate::identity::routes::AuthRoutes>>,
    /// The key pair of the sealed channel, made when this process started and never stored (WASM-003 R24, D8).
    pub channel_key: cobolt_wire::seal::KeyPair,
    /// [`Options::insights_root`].
    pub insights_root: Option<std::path::PathBuf>,
    /// The model that answers the questions of an insight's readers, when the settings name one (spec 117 M10).
    pub questions: Option<crate::outside::Questions>,
}

/// A running server.
pub struct ServerHandle {
    pub addr: SocketAddr,
    pub health_addr: Option<SocketAddr>,
    shared: Arc<Shared>,
    stop: watch::Sender<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ServerHandle {
    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    /// The backend's files (uploads, offers), for a test or an operator tool.
    pub fn files(&self) -> &FileStore {
        &self.shared.files
    }

    /// How many times the issuer's keys were fetched.
    pub fn jwks_fetches(&self) -> u64 {
        self.shared.jwks.as_ref().map(|j| j.fetch_count()).unwrap_or(0)
    }

    /// Stop accepting, cancel running calls, and wait for the worker threads.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        let _ = self.stop.send(true);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Start the server on its own runtime and thread. Returns when it is listening.
pub fn start(cfg: Resolved, backend: Backend, options: Options) -> Result<ServerHandle, String> {
    // A generated program's control names a configuration of backend.toml
    // (WASM-005 T11): one that is not there stops the start, not the first call.
    let mut missing: Vec<String> = backend
        .programs()
        .filter_map(|p| p.control.as_ref().map(|c| (p.sig.name.as_str(), c)))
        .filter(|(_, c)| !c.configuration.trim().is_empty() && cfg.configurations.get(&c.configuration).is_none())
        .map(|(name, c)| {
            format!(
                "backend.toml has no [[configuration]] named \"{}\", which {} (control {}) needs: add it, with the control's secrets",
                c.configuration, name, c.id
            )
        })
        .collect();
    // A web form's FileDropZone and Viewer slots (WASM-005 T12) join the deployment's; a
    // name in both is the deployment's mistake to fix, not one to guess at.
    let mut files_cfg = cfg.files.clone();
    for s in &backend.slots {
        if files_cfg.slots.iter().any(|d| d.name.eq_ignore_ascii_case(&s.name)) {
            missing.push(format!("backend.toml's [files] slots have one named \"{}\", the name of a web form's upload slot (a FileDropZone or a Viewer): rename it", s.name));
            continue;
        }
        files_cfg.slots.push(crate::config::UploadSlot {
            name: s.name.clone(),
            mime: vec!["*/*".into()],
            roles: s.roles.clone(),
            extensions: s.extensions.clone(),
            max_bytes: s.max_bytes,
        });
    }
    let questions = crate::outside::Questions::of(&cfg.configurations).unwrap_or_else(|e| {
        missing.push(e);
        None
    });
    if !missing.is_empty() {
        missing.sort();
        return Err(missing.join("\n"));
    }
    // `[identity]` without `[auth] issuer`: the issuer and the key address are the provider's
    // metadata's (WASM-009 D3); a provider that cannot be read stops the start, not the first sign-in.
    let mut cfg = cfg;
    let fetcher: Arc<dyn JwksFetcher> = options.fetcher.clone().unwrap_or_else(|| Arc::new(HttpFetcher));
    cfg.discover(fetcher.as_ref())?;
    let cfg = Arc::new(cfg);
    let backend = Arc::new(backend);
    let engine: Arc<dyn Engine> = match options.engine.clone() {
        Some(e) => e,
        None => default_engine()?,
    };
    let auth = match &cfg.identity {
        Some(identity) => Some(Arc::new(identity_routes(&cfg, identity, &backend, engine.clone(), options.identity_http.clone())?)),
        None => None,
    };
    let sink: Arc<dyn LogSink> = options.sink.unwrap_or_else(|| Arc::new(StdoutSink));
    let tls = match &cfg.tls {
        Some(src) => Some(crate::tlsutil::acceptor(src)?),
        None => None,
    };
    let jwks = if cfg.auth.issuers.is_empty() {
        None
    } else {
        let uri = cfg.auth.jwks_uri.clone().ok_or("no key address")?;
        Some(Arc::new(Jwks::new(uri, cfg.auth.jwks_ttl, cfg.auth.jwks_min_refresh, fetcher.clone())))
    };
    let validator = Arc::new(TokenValidator::new(cfg.auth.clone(), jwks.clone(), cfg.dev_token_secret.as_ref().map(|s| s.expose().to_owned())));
    let idem = idem::Store::with_options(
        idem::Options {
            ttl: Some(Duration::from_secs(cfg.limits.idempotency_ttl)),
            max: cfg.limits.idempotency_max_entries,
            idle: Duration::from_secs(cfg.contract.session_idle),
            backing: match cfg.contract.store {
                crate::config::IdempotencyStore::Memory => idem::Backing::Memory,
                crate::config::IdempotencyStore::Server => idem::Backing::File(cfg.contract.path.clone()),
            },
        },
        Arc::new(Instant::now),
    )?;
    let (stop_tx, stop_rx) = watch::channel(false);
    let shared = Arc::new(Shared {
        user_limiter: KeyedLimiter::new(cfg.limits.user_rate.0, cfg.limits.user_rate.1),
        calls: Arc::new(Semaphore::new(cfg.limits.max_calls_total)),
        next_conn: AtomicU64::new(1),
        next_call: AtomicU64::new(1),
        stats: Stats::default(),
        cfg: cfg.clone(),
        backend,
        engine,
        validator,
        sink,
        tls,
        jwks,
        shutdown: stop_rx,
        idem,
        files: Arc::new(FileStore::new(&files_cfg)),
        auth,
        channel_key: new_channel_key(),
        insights_root: options.insights_root.clone(),
        questions,
    });

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(SocketAddr, Option<SocketAddr>), String>>();
    let s2 = shared.clone();
    let thread = std::thread::Builder::new()
        .name("prc-server".into())
        .spawn(move || {
            // The interpreter recurses; give every worker a stack to match.
            let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().thread_stack_size(16 * 1024 * 1024).build() {
                Ok(r) => r,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("runtime: {e}")));
                    return;
                }
            };
            rt.block_on(run(s2, ready_tx));
        })
        .map_err(|e| format!("thread: {e}"))?;
    let (addr, health_addr) = ready_rx.recv().map_err(|_| "the server thread ended before listening".to_string())??;
    Ok(ServerHandle { addr, health_addr, shared, stop: stop_tx, thread: Some(thread) })
}

/// The `/auth/*` routes of `[identity]`: its adapter and service, running the identity programs the
/// Build generated. A section without those programs stops the start, not the first sign-in.
fn identity_routes(
    cfg: &Resolved,
    identity: &crate::config::ResolvedIdentity,
    backend: &Arc<Backend>,
    engine: Arc<dyn Engine>,
    http: Option<Arc<dyn crate::identity::client::Http>>,
) -> Result<crate::identity::routes::AuthRoutes, String> {
    use crate::identity::{self, routes};
    let missing: Vec<String> = crate::identity::ops::OPERATIONS
        .iter()
        .map(|op| format!("AUTH-{op}"))
        .filter(|program| backend.identity_program(program).is_none())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "backend.toml has an [identity] section, but backend/generated/identity/ lacks the identity programs {}: build the project, which generates them",
            missing.join(", ")
        ));
    }
    let http = http.unwrap_or_else(|| Arc::new(identity::client::UreqHttp));
    let provider = identity::adapter(identity, cfg.discovery.as_ref(), http.clone())?;
    let service = Arc::new(identity::service(identity, provider, http)?);
    let run = routes::cobol_runner(backend.clone(), service.clone(), engine, Duration::from_millis(cfg.limits.file_lock_wait_ms));
    Ok(routes::AuthRoutes::new(service, run, identity.origins.clone()))
}

async fn run(shared: Arc<Shared>, ready: std::sync::mpsc::Sender<Result<(SocketAddr, Option<SocketAddr>), String>>) {
    let listener = match TcpListener::bind(shared.cfg.listen).await {
        Ok(l) => l,
        Err(e) => {
            let _ = ready.send(Err(format!("cannot listen on {}: {e}", shared.cfg.listen)));
            return;
        }
    };
    let addr = listener.local_addr().unwrap_or(shared.cfg.listen);
    let health = match shared.cfg.health_listen {
        Some(h) => match TcpListener::bind(h).await {
            Ok(l) => Some(l),
            Err(e) => {
                let _ = ready.send(Err(format!("cannot listen for health on {h}: {e}")));
                return;
            }
        },
        None => None,
    };
    let health_addr = health.as_ref().and_then(|l| l.local_addr().ok());
    for w in &shared.cfg.warnings {
        let mut r = LogRecord::new("warning");
        r.note = Some(w.clone());
        shared.sink.emit(&r);
    }
    let mut r = LogRecord::new("start");
    r.note = Some(format!("listening on {addr}{}", if shared.tls.is_some() { " (wss)" } else { " (ws)" }));
    shared.sink.emit(&r);
    let _ = ready.send(Ok((addr, health_addr)));

    if let Some(hl) = health {
        let sh = shared.clone();
        tokio::spawn(async move { health_loop(sh, hl).await });
    }
    // Spec 118 T19: the materialized flows' schedule, for a Backend that has insights.
    if let Some(root) = shared.insights_root.clone().filter(|_| shared.backend.program(cobolt_insight::player::SERVICE).is_some()) {
        let sh = shared.clone();
        let r = root.clone();
        tokio::spawn(async move { crate::refresh::run_loop(sh, r).await });
        // Spec 117 §13: the subscriptions' times. A development run delivers nothing by itself.
        if shared.cfg.mode != crate::config::RunMode::Development {
            let sh = shared.clone();
            tokio::spawn(async move { crate::subscribe::run_loop(sh, root).await });
        }
    }

    let mut shutdown = shared.shutdown.clone();
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            accepted = listener.accept() => {
                let (tcp, peer) = match accepted { Ok(x) => x, Err(_) => continue };
                let _ = tcp.set_nodelay(true);
                let open = shared.stats.connections_open.load(Ordering::SeqCst);
                if open >= shared.cfg.limits.max_connections {
                    let mut r = LogRecord::new("refused");
                    r.note = Some("connection limit".into());
                    shared.sink.emit(&r);
                    drop(tcp);
                    continue;
                }
                shared.stats.connections_open.fetch_add(1, Ordering::SeqCst);
                shared.stats.connections_total.fetch_add(1, Ordering::SeqCst);
                let sh = shared.clone();
                tokio::spawn(async move {
                    connection(sh.clone(), tcp, peer).await;
                    sh.stats.connections_open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        }
    }
    drop(listener);
    let mut r = LogRecord::new("stop");
    r.note = Some("shutting down".into());
    shared.sink.emit(&r);
    // The runtime ends with this function, and what still runs on it with the runtime: each connection sends its close
    // frame first. One whose client reads nothing gives up by itself, so the stop never waits longer than this.
    let limit = Instant::now() + STOP_WAIT;
    while shared.stats.connections_open.load(Ordering::SeqCst) > 0 && Instant::now() < limit {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// How long a stop waits for the open connections to be told, at most: a little over what one waits for its client.
const STOP_WAIT: Duration = Duration::from_millis(2500);

/// The plain-HTTP health listener (`server.health_listen`): `/health` and nothing else.
async fn health_loop(shared: Arc<Shared>, listener: TcpListener) {
    let mut shutdown = shared.shutdown.clone();
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            a = listener.accept() => {
                let Ok((s, _)) = a else { continue };
                let router = Router::new().route("/health", any(health)).fallback(not_found).layer(axum::middleware::map_response(security_headers)).with_state(shared.clone());
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(5), http1_builder(Duration::from_secs(5)).serve_connection(TokioIo::new(s), TowerToHyperService::new(router))).await;
                });
            }
        }
    }
}

/// What the health probe answers (the server function [`crate::front::health`]).
pub(crate) fn health_value(shared: &Shared) -> serde_json::Value {
    serde_json::json!({
        "status": "ok",
        "contract": shared.backend.interface.contract,
        "protocol": PROTOCOL,
        "connections": shared.stats.connections_open.load(Ordering::SeqCst),
        "calls_ok": shared.stats.calls_ok.load(Ordering::SeqCst),
        "calls_failed": shared.stats.calls_failed.load(Ordering::SeqCst),
        "subscriptions": shared.stats.subscriptions_active.load(Ordering::SeqCst),
    })
}

// ── one connection ────────────────────────────────────────────────────────────

async fn connection(shared: Arc<Shared>, tcp: TcpStream, peer: SocketAddr) {
    let handshake = Duration::from_millis(shared.cfg.limits.handshake_timeout_ms);
    let conn_id = shared.next_conn.fetch_add(1, Ordering::SeqCst);
    if let Some(acceptor) = shared.tls.clone() {
        let tls = match tokio::time::timeout(handshake, acceptor.accept(tcp)).await {
            Ok(Ok(s)) => s,
            _ => return, // a failed or stalled TLS handshake says nothing worth logging per attempt
        };
        serve_http(shared, tls, peer, conn_id).await;
    } else {
        serve_http(shared, tcp, peer, conn_id).await;
    }
}

/// HTTP/1.1 as the front speaks it: one request per connection, the head within
/// the handshake time and under [`http::MAX_HEAD`] (hyper answers 431 past it).
fn http1_builder(head_timeout: Duration) -> hyper::server::conn::http1::Builder {
    let mut b = hyper::server::conn::http1::Builder::new();
    b.timer(TokioTimer::new())
        .header_read_timeout(head_timeout)
        .max_buf_size(http::MAX_HEAD)
        .title_case_headers(true);
    b
}

/// What a route of one connection knows.
#[derive(Clone)]
struct ConnCtx {
    shared: Arc<Shared>,
    peer: SocketAddr,
    conn_id: u64,
    /// The WebSocket session the upgrade started; the connection lasts as long as it does.
    session: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl FromRef<ConnCtx> for Arc<Shared> {
    fn from_ref(c: &ConnCtx) -> Arc<Shared> {
        c.shared.clone()
    }
}

impl FromRef<ConnCtx> for leptos::config::LeptosOptions {
    fn from_ref(_: &ConnCtx) -> leptos::config::LeptosOptions {
        crate::front::options()
    }
}

/// The closed route table (WASM-003 Q3, D6), Leptos's (T10a): the paths of
/// [`crate::front::PlatformRoutes`] mounted through `leptos_axum`, each with
/// its handler, and the health server function. A developer cannot add a
/// route; the identity routes of WASM-009 are added to that table when they exist.
fn front_router(ctx: ConnCtx) -> Router {
    use leptos_axum::LeptosRoutes;
    Router::new()
        .route(crate::front::HEALTH_PATH, any(health))
        .leptos_routes_with_handler(crate::front::listings(&crate::front::UPGRADE_PATHS), upgrade)
        .leptos_routes_with_handler(crate::front::listings(&[crate::front::DOWNLOAD_PATH]), download)
        .route(crate::front::AUTH_PATHS[0], any(auth))
        .route(crate::front::AUTH_PATHS[1], any(auth))
        .route(crate::front::SECURITY_TXT_PATH, get(security_txt))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .layer(axum::middleware::map_response(security_headers))
        .with_state(ctx)
}

/// The accept loop hands each connection here: the router runs on hyper, and a
/// WebSocket upgrade continues in [`session`] after hyper lets go of the stream.
async fn serve_http<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(shared: Arc<Shared>, io: S, peer: SocketAddr, conn_id: u64) {
    let handshake = Duration::from_millis(shared.cfg.limits.handshake_timeout_ms);
    let session = Arc::new(Mutex::new(None));
    let router = front_router(ConnCtx { shared, peer, conn_id, session: session.clone() });
    let _ = http1_builder(handshake).serve_connection(TokioIo::new(io), TowerToHyperService::new(router)).with_upgrades().await;
    let running = session.lock().ok().and_then(|mut s| s.take());
    if let Some(s) = running {
        let _ = s.await;
    }
}

fn plain(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain")], body).into_response()
}

/// `GET /.well-known/security.txt`: the text of `[security]`, or a 404 when the backend has none.
async fn security_txt(State(c): State<ConnCtx>) -> Response {
    match &c.shared.cfg.security_txt {
        Some(text) => (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text.clone()).into_response(),
        None => plain(StatusCode::NOT_FOUND, "not found"),
    }
}

async fn not_found() -> Response {
    plain(StatusCode::NOT_FOUND, "not found")
}

/// Every answer of the HTTPS surface carries the security headers (WASM-013 R4)
/// and ends its connection: one request per connection. The `101` of an upgrade
/// is not an answer but the start of the WebSocket.
async fn security_headers(mut res: Response) -> Response {
    if res.status() != StatusCode::SWITCHING_PROTOCOLS {
        let h = res.headers_mut();
        for (name, value) in http::SECURITY_HEADERS {
            h.insert(*name, HeaderValue::from_static(value));
        }
        h.insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    res
}

/// `GET /health?brief` says that the Backend answers and no more: what nginx asks for a public server. `GET /health` runs the server function [`crate::front::health`] through
/// `leptos_axum`, with the server's state as its context.
async fn health(State(shared): State<Arc<Shared>>, req: Request) -> Response {
    if req.method() != Method::GET {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    // What a public address says (spec 127 R7): that the Backend answers, without how much it is used.
    if req.uri().query().is_some_and(|q| q.starts_with("brief")) {
        return axum::Json(serde_json::json!({ "status": "ok" })).into_response();
    }
    leptos_axum::handle_server_fns_with_context(move || leptos::prelude::provide_context(shared.clone()), req).await.into_response()
}

/// `GET /` or `GET /ws` with an upgrade: the Origin (R14), then the WebSocket with
/// its frame and message size capped, then the session.
async fn upgrade(State(c): State<ConnCtx>, mut req: Request) -> Response {
    let h = req.headers();
    let has = |name: header::HeaderName, word: &str| h.get_all(name).iter().filter_map(|v| v.to_str().ok()).any(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case(word)));
    if req.method() != Method::GET || !has(header::UPGRADE, "websocket") || !has(header::CONNECTION, "upgrade") {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    let shared = c.shared.clone();
    // R14: the Origin of a browser connection must be one the deployment lists.
    if !origin_allowed(&shared.cfg, h.get(header::ORIGIN).and_then(|v| v.to_str().ok())) {
        shared.stats.refused_origin.fetch_add(1, Ordering::SeqCst);
        let mut r = LogRecord::new("refused");
        r.connection = Some(c.conn_id);
        r.note = Some("origin not allowed".into());
        shared.sink.emit(&r);
        return plain(StatusCode::FORBIDDEN, "origin not allowed");
    }
    // Spec 117 T66: the operating-system user, for a program on this computer that is not a browser page.
    let os_user = shared.cfg.os_user.as_ref().filter(|_| c.peer.ip().is_loopback() && crate::os_user::asked_from_this_computer(h)).map(|u| u.claims());
    let version_13 = h.get(header::SEC_WEBSOCKET_VERSION).is_some_and(|v| v.as_bytes() == b"13");
    let Some(accept) = h.get(header::SEC_WEBSOCKET_KEY).filter(|_| version_13).map(|k| derive_accept_key(k.as_bytes())) else {
        return plain(StatusCode::BAD_REQUEST, "not a WebSocket handshake");
    };
    let on_upgrade = hyper::upgrade::on(&mut req);
    let handshake = Duration::from_millis(shared.cfg.limits.handshake_timeout_ms);
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(shared.cfg.limits.max_frame_bytes + cobolt_wire::seal::TAG_LEN))
        .max_frame_size(Some(shared.cfg.limits.max_frame_bytes + cobolt_wire::seal::TAG_LEN))
        .read_buffer_size(16 * 1024);
    let (peer, conn_id) = (c.peer, c.conn_id);
    let running = tokio::spawn(async move {
        let Ok(Ok(upgraded)) = tokio::time::timeout(handshake, on_upgrade).await else { return };
        let ws = tokio_tungstenite::WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(cfg)).await;
        let mut r = LogRecord::new("connect");
        r.connection = Some(conn_id);
        shared.sink.emit(&r);
        session(shared.clone(), ws, peer, conn_id, os_user).await;
        let mut r = LogRecord::new("disconnect");
        r.connection = Some(conn_id);
        shared.sink.emit(&r);
    });
    if let Ok(mut s) = c.session.lock() {
        *s = Some(running);
    }
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let rh = res.headers_mut();
    rh.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    rh.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    if let Ok(v) = HeaderValue::from_str(&accept) {
        rh.insert(header::SEC_WEBSOCKET_ACCEPT, v);
    }
    res
}

/// `/auth/*` (WASM-009 D5): the request is read (its body under [`http::MAX_BODY`]) and answered by
/// [`crate::identity::routes::AuthRoutes`] on a worker thread, because the identity program runs
/// there and a guarded answer waits out its pad. Without `[identity]` the routes do not exist.
async fn auth(State(c): State<ConnCtx>, req: Request) -> Response {
    let Some(routes) = c.shared.auth.clone() else { return plain(StatusCode::NOT_FOUND, "not found") };
    let (parts, body) = req.into_parts();
    let body = match http::read_body(&parts.headers, body, http::MAX_BODY).await {
        Ok(b) => b,
        Err(http::BodyError::TooLarge) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large"),
        Err(http::BodyError::Broken) => return plain(StatusCode::BAD_REQUEST, "the request broke off"),
    };
    let (peer_ip, secure) = crate::identity::routes::asked_by(c.peer.ip(), c.shared.tls.is_some(), &|name| parts.headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned));
    let request = crate::identity::routes::AuthRequest {
        method: parts.method.as_str().to_owned(),
        route: parts.uri.path().strip_prefix("/auth/").unwrap_or("").to_owned(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts.headers.iter().filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_owned(), v.to_owned()))).collect(),
        body,
        peer_ip,
        host: parts.headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_owned(),
        secure,
    };
    let (method, route) = (request.method.clone(), request.route.clone());
    let answer = match tokio::task::spawn_blocking(move || routes.handle(&request)).await {
        Ok(a) => a,
        Err(_) => return plain(StatusCode::INTERNAL_SERVER_ERROR, "the identity request failed"),
    };
    // The route and the status only: never a header, a body or a query of an identity request.
    let mut r = LogRecord::new("auth");
    r.connection = Some(c.conn_id);
    r.note = Some(format!("{method} /auth/{route} {}", answer.status));
    c.shared.sink.emit(&r);
    let mut res = Response::new(Body::from(answer.body));
    *res.status_mut() = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (k, v) in &answer.headers {
        if let (Ok(k), Ok(v)) = (header::HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
            res.headers_mut().append(k, v);
        }
    }
    res
}

/// `GET /dl/<token>`: the bytes of a file, with `Range` for resuming. An address that
/// never existed, expired, or was issued to another source is the same plain 404.
async fn download(State(c): State<ConnCtx>, method: Method, Path(token): Path<String>, headers: HeaderMap) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    if method != Method::GET {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    let Some(d) = c.shared.files.download(&token, c.peer.ip()) else {
        return plain(StatusCode::NOT_FOUND, "not found");
    };
    let Ok(mut file) = tokio::fs::File::open(&d.path).await else {
        return plain(StatusCode::NOT_FOUND, "not found");
    };
    let size = file.metadata().await.map(|m| m.len()).unwrap_or(d.size);
    // `bytes=N-` and `bytes=N-M`; anything else is served whole.
    let (start, end) = headers
        .get(header::RANGE)
        .and_then(|r| r.to_str().ok())
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-'))
        .and_then(|(a, b)| {
            let a: u64 = a.trim().parse().ok()?;
            let b: u64 = if b.trim().is_empty() { size.saturating_sub(1) } else { b.trim().parse().ok()? };
            (a <= b && a < size).then_some((a, b.min(size.saturating_sub(1))))
        })
        .unwrap_or((0, size.saturating_sub(1)));
    let partial = start != 0 || end != size.saturating_sub(1);
    let len = if size == 0 { 0 } else { end - start + 1 };
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    let name: String = d.name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    let body = Body::from_stream(futures_util::stream::unfold((file, len), |(mut file, left)| async move {
        if left == 0 {
            return None;
        }
        let mut buf = vec![0u8; (64 * 1024).min(left as usize)];
        match file.read(&mut buf).await {
            Ok(0) | Err(_) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(axum::body::Bytes::from(buf)), (file, left - n as u64)))
            }
        }
    }));
    let mut res = Response::new(body);
    if partial {
        *res.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    let rh = res.headers_mut();
    rh.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    rh.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    rh.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        rh.insert(header::CONTENT_DISPOSITION, v);
    }
    if partial {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            rh.insert(header::CONTENT_RANGE, v);
        }
    }
    // The one CORS function (WASM-013 R6): a plain answer, no credentials.
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    for (k, v) in crate::http::cors_headers(origin, &c.shared.cfg.allowed_origins, c.shared.cfg.allow_any_origin, crate::http::Credentials::No) {
        if let Ok(v) = HeaderValue::from_str(&v) {
            rh.insert(axum::http::HeaderName::from_static(k), v);
        }
    }
    res
}

/// A browser sends the host of its `Origin` in lowercase whatever the address bar was typed with, and a host names
/// the same machine in any case: `https://MacBook-Pro.local` in `allowed_origins` admits `https://macbook-pro.local`.
pub(crate) fn origin_allowed(cfg: &Resolved, origin: Option<&str>) -> bool {
    if cfg.allow_any_origin {
        return true;
    }
    match origin {
        Some(o) => cfg.allowed_origins.iter().any(|a| a.eq_ignore_ascii_case(o)),
        None => cfg.allow_missing_origin,
    }
}

// ── the session ───────────────────────────────────────────────────────────────

struct Conn {
    id: u64,
    peer: SocketAddr,
    hello: Option<Hello>,
    claims: Option<Claims>,
    rate: Bucket,
    auth_failures: u32,
    /// The client said `bye`: it is leaving, whatever the state of the exchange.
    said_bye: bool,
    calls: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashMap<u64, Running>>>,
    /// Stream subscriptions of this connection, by the client's id.
    subs: Arc<Mutex<HashMap<u64, Running>>>,
    /// The upload in progress on this connection (WASM-014 R15), by the backend's upload id.
    upload: Option<String>,
    /// The ticket machinery that keeps calls of one connection in order.
    next_ticket: u64,
    served: Arc<watch::Sender<u64>>,
    /// `per-connection` mode: this connection's run units (WASM-003 Q2).
    state: Option<Arc<Mutex<Box<dyn EngineSession>>>>,
    /// The receiving half of the sealed channel, once the `hello`s agreed it; every later frame is opened with it.
    receiver: Option<cobolt_wire::seal::Receiver>,
    /// Where `on_hello` leaves the sending half for the writer task, which takes it at the `SEAL_ON` marker.
    seal_slot: Arc<Mutex<Option<cobolt_wire::seal::Sender>>>,
}

/// A call or a subscription that is running: the two ways to stop it.
#[derive(Clone)]
struct Running {
    /// Stops the program at its next statement (a timeout, a disconnection).
    hard: Arc<AtomicBool>,
    /// The caller's request to cancel: the program sees it and ends at a safe point.
    soft: Arc<AtomicBool>,
    /// Does a cancel mean "ask", or "stop now"? (`long_running` programs and streams ask.)
    asks: bool,
}

impl Running {
    fn new(asks: bool) -> Running {
        Running { hard: Arc::new(AtomicBool::new(false)), soft: Arc::new(AtomicBool::new(false)), asks }
    }

    /// The caller asks it to stop. A program that asks is given `grace_ms` to reach a safe point.
    fn cancel(&self, grace_ms: u64) {
        if self.asks {
            self.soft.store(true, Ordering::SeqCst);
            let hard = self.hard.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(grace_ms)).await;
                hard.store(true, Ordering::SeqCst);
            });
        } else {
            self.hard.store(true, Ordering::SeqCst);
        }
    }

    /// The connection is gone: nothing is waiting for the answer.
    fn abandon(&self) {
        self.soft.store(true, Ordering::SeqCst);
        self.hard.store(true, Ordering::SeqCst);
    }
}

struct Hello {
    contract: String,
    /// The interface the client was built against, for projecting answers.
    client_interface: Option<InterfaceDescription>,
    /// The session the client named, if it named one (WASM-014 R9).
    session: Option<String>,
}

async fn session<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    shared: Arc<Shared>,
    ws: tokio_tungstenite::WebSocketStream<S>,
    peer: SocketAddr,
    conn_id: u64,
    // The operating-system user's claims, when this connection is lent them (`auth.local_os_user`): it is that
    // user until it authenticates with a token, and a call's own token still wins.
    os_user: Option<Claims>,
) {
    let (mut sink, mut stream) = ws.split();
    // Everything the connection says goes through this queue; its length is also how far a
    // slow subscriber may fall behind before its stream is ended (`limits.event_queue`).
    let (tx, mut rx) = mpsc::channel::<Message>(shared.cfg.limits.event_queue.max(64));
    let ping = Duration::from_secs(shared.cfg.limits.ping_interval.max(1));
    let idle = Duration::from_secs(shared.cfg.limits.idle_timeout.max(2));
    // The sending half of the sealed channel reaches the writer through this slot, at the `SEAL_ON` marker (a
    // Ping no peer can send): everything queued before the marker goes out as text (the server's `hello`),
    // everything after it as a sealed binary frame.
    let seal_slot: Arc<Mutex<Option<cobolt_wire::seal::Sender>>> = Arc::new(Mutex::new(None));
    let writer_slot = seal_slot.clone();
    let writer = tokio::spawn(async move {
        let mut tick = tokio::time::interval(ping);
        tick.tick().await;
        let mut sealer: Option<cobolt_wire::seal::Sender> = None;
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Some(Message::Close(c)) => { let _ = sink.send(Message::Close(c)).await; break; }
                    Some(Message::Ping(p)) if p.as_ref() == SEAL_ON => { sealer = writer_slot.lock().ok().and_then(|mut s| s.take()); }
                    Some(Message::Text(t)) if sealer.is_some() => {
                        let frame = match sealer.as_mut().map(|s| s.seal(t.as_str())) {
                            Some(Ok(f)) => f,
                            _ => break,
                        };
                        if sink.send(Message::Binary(frame.into())).await.is_err() { break; }
                    }
                    Some(m) => { if sink.send(m).await.is_err() { break; } }
                    None => break,
                },
                _ = tick.tick() => { if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break; } }
            }
        }
        let _ = sink.close().await;
    });

    let (served_tx, _served_rx) = watch::channel(0u64);
    let mut conn = Conn {
        id: conn_id,
        peer,
        hello: None,
        claims: os_user,
        rate: Bucket::new(shared.cfg.limits.connection_rate.0, shared.cfg.limits.connection_rate.1),
        auth_failures: 0,
        said_bye: false,
        calls: Arc::new(Semaphore::new(shared.cfg.limits.max_calls_per_connection)),
        in_flight: Arc::new(Mutex::new(HashMap::new())),
        subs: Arc::new(Mutex::new(HashMap::new())),
        upload: None,
        next_ticket: 0,
        served: Arc::new(served_tx),
        state: (shared.backend.state == StateMode::PerConnection).then(|| Arc::new(Mutex::new(shared.engine.session()))),
        receiver: None,
        seal_slot: seal_slot.clone(),
    };

    let hello_deadline = Instant::now() + Duration::from_millis(shared.cfg.limits.handshake_timeout_ms);
    let mut shutdown = shared.shutdown.clone();
    // How the connection ends, as the close frame names it (RFC 6455 section 7.4; WASM-013 T20): a peer that breaks a rule is
    // told which kind of rule, and the fuzz target holds the server to it. `None` when the peer went first.
    let mut ending: Option<(CloseCode, &'static str)> = None;
    loop {
        let wait = if conn.hello.is_none() { hello_deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)) } else { idle };
        let next = tokio::select! {
            _ = shutdown.changed() => {
                ending = Some((CloseCode::Away, "the backend is shutting down"));
                break;
            }
            n = tokio::time::timeout(wait, stream.next()) => n,
        };
        let msg = match next {
            Err(_) => {
                // nothing for too long, or no hello in time
                ending = Some(if conn.hello.is_none() { (CloseCode::Policy, "no hello in time") } else { (CloseCode::Normal, "idle") });
                break;
            }
            Ok(None) => break,
            Ok(Some(Err(e))) => {
                use tokio_tungstenite::tungstenite::error::{CapacityError, Error};
                ending = match &e {
                    Error::Capacity(CapacityError::MessageTooLong { .. }) => Some((CloseCode::Size, "a message is too large")),
                    Error::Utf8(_) => Some((CloseCode::Invalid, "a text message is not UTF-8")),
                    Error::Protocol(_) => Some((CloseCode::Protocol, "a WebSocket protocol rule was broken")),
                    _ => None,
                };
                if matches!(e, Error::Capacity(CapacityError::MessageTooLong { .. })) {
                    send_error(&tx, None, &CallError::new(ErrorClass::Limit, codes::FRAME_TOO_LARGE, format!("a message is larger than the {} bytes this backend accepts", shared.cfg.limits.max_frame_bytes))).await;
                    let mut r = LogRecord::new("refused");
                    r.connection = Some(conn_id);
                    r.outcome = Some("limit".into());
                    r.code = Some(codes::FRAME_TOO_LARGE);
                    shared.sink.emit(&r);
                }
                break;
            }
            Ok(Some(Ok(m))) => m,
        };
        match msg {
            Message::Text(t) => {
                // After the `hello`s the channel is sealed: a text message is a peer that skipped it (R24).
                if conn.receiver.is_some() {
                    ending = Some((CloseCode::Protocol, "after the hello every message is sealed"));
                    break;
                }
                if !on_text(&shared, &mut conn, &tx, t.as_str()).await {
                    ending = Some(ended_by_frame(&conn));
                    break;
                }
            }
            Message::Binary(b) => {
                // A sealed frame opens to what used to be a text message; one that does not open ends the connection.
                let Some(rx) = conn.receiver.as_mut() else {
                    ending = Some((CloseCode::Protocol, "the hello comes first"));
                    break;
                };
                let Ok(plain) = rx.open(&b) else {
                    ending = Some((CloseCode::Protocol, "a sealed frame does not open"));
                    break;
                };
                if !on_text(&shared, &mut conn, &tx, &plain).await {
                    ending = Some(ended_by_frame(&conn));
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {} // ping/pong are answered by the library; any frame counts as life
        }
    }
    // Stop whatever this connection still runs: nobody is waiting for it.
    for map in [&conn.in_flight, &conn.subs] {
        if let Ok(m) = map.lock() {
            for f in m.values() {
                f.abandon();
            }
        }
    }
    let _ = tx.send(Message::Close(ending.map(|(code, reason)| CloseFrame { code, reason: reason.into() }))).await;
    drop(tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

/// Why a connection that a frame ended ended, for its close frame: a `hello` that was refused, a client that could not sign in
/// five times, or a `bye`.
fn ended_by_frame(conn: &Conn) -> (CloseCode, &'static str) {
    if conn.said_bye {
        (CloseCode::Normal, "bye")
    } else if conn.hello.is_none() {
        (CloseCode::Protocol, "the hello was refused")
    } else if conn.auth_failures >= 5 {
        (CloseCode::Policy, "too many failed sign-ins")
    } else {
        (CloseCode::Normal, "closed")
    }
}

async fn send_error(tx: &mpsc::Sender<Message>, id: Option<u64>, e: &CallError) {
    let text = proto::to_text(&ErrorMsg::from_error(id, e));
    let _ = tx.send(Message::text(text)).await;
}

/// Returns false when the connection should end.
async fn on_text(shared: &Arc<Shared>, conn: &mut Conn, tx: &mpsc::Sender<Message>, text: &str) -> bool {
    let frame = match proto::parse_client(text) {
        Ok(f) => f,
        Err(e) => {
            send_error(tx, None, &e).await;
            return true;
        }
    };
    match frame {
        // The exchange happens once a connection (R24): a second `hello` would re-key the receiving half under a client that
        // does not know it, so it is refused as the message it is not, and the channel stays as it was (WASM-013 T20).
        ClientFrame::Hello(_) if conn.hello.is_some() => {
            send_error(tx, None, &CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "the hello was already exchanged on this connection")).await;
            true
        }
        ClientFrame::Hello(h) => on_hello(shared, conn, tx, h).await,
        ClientFrame::Bye(_) => {
            conn.said_bye = true;
            // The client is leaving for good: its session and what it kept go now.
            if let Some(s) = conn.hello.as_ref().and_then(|h| h.session.clone()) {
                let caller = conn.claims.as_ref().map(|c| c.sub.clone()).unwrap_or_else(|| format!("ip:{}", conn.peer.ip()));
                let freed = shared.idem.end_session(&caller, &s);
                let mut r = LogRecord::new("bye");
                r.connection = Some(conn.id);
                r.note = Some(format!("session ended; {freed} stored answers freed"));
                shared.sink.emit(&r);
            }
            false
        }
        ClientFrame::Auth(a) => {
            if conn.hello.is_none() {
                send_error(tx, None, &CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "send hello first")).await;
                return true;
            }
            match shared.validator.validate(&a.token).await {
                Ok(c) => {
                    conn.auth_failures = 0;
                    let reply = AuthOk { t: "auth-ok".into(), sub: c.sub.clone(), expires_in: c.exp - crate::jwt::now() };
                    let mut r = LogRecord::new("auth");
                    r.connection = Some(conn.id);
                    r.subject = Some(c.sub.clone());
                    r.outcome = Some("ok".into());
                    shared.sink.emit(&r);
                    conn.claims = Some(c);
                    let _ = tx.send(Message::text(proto::to_text(&reply))).await;
                    true
                }
                Err(e) => {
                    conn.auth_failures += 1;
                    let mut r = LogRecord::new("auth");
                    r.connection = Some(conn.id);
                    r.outcome = Some("authentication".into());
                    r.code = Some(e.code);
                    shared.sink.emit(&r);
                    send_error(tx, None, &e).await;
                    // A client that cannot present a valid token five times is not a client.
                    conn.auth_failures < 5
                }
            }
        }
        ClientFrame::Call(c) => {
            on_call(shared, conn, tx, c).await;
            true
        }
        ClientFrame::Cancel(c) => {
            let grace = shared.cfg.limits.cancel_grace_ms;
            let target = conn.in_flight.lock().ok().and_then(|m| m.get(&c.id).cloned());
            if let Some(f) = target {
                f.cancel(grace);
            }
            true
        }
        ClientFrame::Subscribe(s) => {
            on_subscribe(shared, conn, tx, s).await;
            true
        }
        ClientFrame::Unsubscribe(u) => {
            let target = conn.subs.lock().ok().and_then(|m| m.get(&u.id).cloned());
            if let Some(f) = target {
                f.cancel(shared.cfg.limits.cancel_grace_ms);
            }
            let _ = tx.send(Message::text(proto::to_text(&Unsubscribed { t: "unsubscribed".into(), id: u.id }))).await;
            true
        }
        ClientFrame::PutBegin(_) | ClientFrame::PutChunk(_) | ClientFrame::PutEnd(_) | ClientFrame::GetFile(_) => {
            on_file_frame(shared, conn, tx, frame).await;
            true
        }
    }
}

// ── files (WASM-014 R15) ──────────────────────────────────────────────────────

/// The caller of a file frame: a signed-in subject, or an error already sent.
async fn file_caller(shared: &Arc<Shared>, conn: &Conn, tx: &mpsc::Sender<Message>, id: u64) -> Option<(String, std::collections::BTreeSet<String>)> {
    if conn.hello.is_none() {
        send_error(tx, Some(id), &CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "send hello first")).await;
        return None;
    }
    let Some(c) = &conn.claims else {
        send_error(tx, Some(id), &CallError::new(ErrorClass::Authentication, codes::TOKEN_MISSING, "no token: authenticate before moving files")).await;
        return None;
    };
    if let Err(e) = shared.validator.recheck(c) {
        send_error(tx, Some(id), &e).await;
        return None;
    }
    Some((c.sub.clone(), c.roles.clone()))
}

async fn on_file_frame(shared: &Arc<Shared>, conn: &mut Conn, tx: &mpsc::Sender<Message>, frame: ClientFrame) {
    let id = match &frame {
        ClientFrame::PutBegin(p) => p.id,
        ClientFrame::PutChunk(p) => p.id,
        ClientFrame::PutEnd(p) => p.id,
        ClientFrame::GetFile(p) => p.id,
        _ => return,
    };
    if !conn.rate.take() {
        send_error(tx, Some(id), &CallError::new(ErrorClass::Limit, codes::RATE_LIMITED, "too many messages on this connection; slow down")).await;
        return;
    }
    let Some((subject, roles)) = file_caller(shared, conn, tx, id).await else { return };
    let files = shared.files.clone();
    let mut log = LogRecord::new("file");
    log.connection = Some(conn.id);
    log.subject = Some(subject.clone());
    let started = Instant::now();
    // The disk work is blocking; keep it off the connection's task.
    let result: Result<String, CallError> = match frame {
        ClientFrame::PutBegin(p) => {
            log.note = Some("put-begin".into());
            let (f, s, r) = (files.clone(), subject.clone(), roles.clone());
            match tokio::task::spawn_blocking(move || f.begin(&s, &r, &p)).await {
                Ok(Ok((upload, have))) => {
                    conn.upload = Some(upload.clone());
                    Ok(proto::to_text(&PutReady { t: "put-ready".into(), id, upload, have }))
                }
                Ok(Err(e)) => Err(e),
                Err(_) => Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the file store failed")),
            }
        }
        ClientFrame::PutChunk(c) => {
            let Some(upload) = conn.upload.clone() else {
                send_error(tx, Some(id), &CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "begin an upload first")).await;
                return;
            };
            log.bytes_in = Some(c.data.len());
            let (f, up) = (files.clone(), upload.clone());
            match tokio::task::spawn_blocking(move || f.chunk(&up, c.offset, &c.data)).await {
                Ok(Ok(have)) => Ok(proto::to_text(&PutReady { t: "put-ready".into(), id, upload, have })),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the file store failed")),
            }
        }
        ClientFrame::PutEnd(_) => {
            log.note = Some("put-end".into());
            let Some(upload) = conn.upload.take() else {
                send_error(tx, Some(id), &CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "begin an upload first")).await;
                return;
            };
            let f = files.clone();
            match tokio::task::spawn_blocking(move || f.end(&upload)).await {
                Ok(Ok((file, size))) => Ok(proto::to_text(&PutDone { t: "put-done".into(), id, file, size })),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the file store failed")),
            }
        }
        ClientFrame::GetFile(g) => {
            log.note = Some("get-file".into());
            match files.offer(&g.file, &subject, conn.peer.ip()) {
                Ok(o) => Ok(proto::to_text(&FileUrl { t: "file-url".into(), id, path: format!("/dl/{}", o.token), expires_in: o.expires_in, size: o.size, sha256: o.sha256 })),
                Err(e) => Err(e),
            }
        }
        _ => return,
    };
    log.duration_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
    match result {
        Ok(text) => {
            log.outcome = Some("ok".into());
            shared.sink.emit(&log);
            let _ = tx.send(Message::text(text)).await;
        }
        Err(e) => {
            log.outcome = Some(e.class.wire().to_string());
            log.code = Some(e.code);
            shared.sink.emit(&log);
            send_error(tx, Some(id), &e).await;
        }
    }
}

/// Decide whether a client may talk to this backend (WASM-014 R2, R3).
pub fn negotiate(server_contract: &str, client_protocol: u32, client_contract: &str) -> (Accepted, String, Option<String>) {
    if client_protocol < PROTOCOL_MIN {
        return (
            Accepted::Refused,
            format!("this application speaks an older protocol ({client_protocol}) than this backend still serves (from {PROTOCOL_MIN}): update the application"),
            Some(server_contract.to_string()),
        );
    }
    if client_protocol > PROTOCOL {
        return (
            Accepted::Refused,
            format!("this application speaks a newer protocol ({client_protocol}) than this backend ({PROTOCOL}): update the backend"),
            None,
        );
    }
    let (Some(s), Some(c)) = (parse_semver(server_contract), parse_semver(client_contract)) else {
        return (Accepted::Refused, format!("the contract version \"{client_contract}\" is not major.minor.patch"), None);
    };
    if c.0 < s.0 {
        return (
            Accepted::Refused,
            format!("this application was built for contract {client_contract}; the backend is at {server_contract} and no longer serves that major version: update the application"),
            Some(server_contract.to_string()),
        );
    }
    if c.0 > s.0 {
        return (Accepted::Refused, format!("this application was built for contract {client_contract}, which is newer than the backend's {server_contract}: update the backend"), None);
    }
    if c.1 > s.1 {
        return (Accepted::Refused, format!("this application (contract {client_contract}) uses features the backend (contract {server_contract}) does not have yet: update the backend"), None);
    }
    if c.1 < s.1 {
        return (
            Accepted::Warn,
            format!("this application was built for contract {client_contract}; the backend is at {server_contract}. They are compatible; update the application when convenient"),
            Some(server_contract.to_string()),
        );
    }
    (Accepted::Ok, String::new(), None)
}

async fn on_hello(shared: &Arc<Shared>, conn: &mut Conn, tx: &mpsc::Sender<Message>, h: proto::Hello) -> bool {
    use cobolt_wire::seal::{self, KEY_LEN, NONCE_LEN};
    let (accepted, message, update_to) = negotiate(&shared.backend.interface.contract, h.protocol, &h.contract);
    // The exchange (R24): the client's key and nonce must be there and usable before anything is answered, or the
    // connection is a *transport* failure and closes. A refusal for the version carries no key.
    let mut peer = None;
    if accepted != Accepted::Refused {
        peer = seal::decode_b64::<KEY_LEN>(&h.key).zip(seal::decode_b64::<NONCE_LEN>(&h.nonce));
        if peer.is_none() {
            send_error(tx, None, &CallError::transport(codes::CLOSED, "the key exchange failed")).await;
            let mut r = LogRecord::new("refused");
            r.connection = Some(conn.id);
            r.outcome = Some("transport".into());
            shared.sink.emit(&r);
            return false;
        }
    }
    let mut own_nonce = [0u8; NONCE_LEN];
    let _ = getrandom::fill(&mut own_nonce);
    let sealed = match peer {
        Some((key, nonce)) => seal::establish(seal::Role::Server, h.protocol, &shared.channel_key, &own_nonce, &key, &nonce).ok(),
        None => None,
    };
    if accepted != Accepted::Refused && sealed.is_none() {
        send_error(tx, None, &CallError::transport(codes::CLOSED, "the key exchange failed")).await;
        return false;
    }
    // A named session is new, or one the store still holds (WASM-014 R9): the client may repeat its keys.
    let session = match &h.session {
        Some(s) if accepted != Accepted::Refused => Some(if shared.idem.open_session(s) { proto::SessionState::Continued } else { proto::SessionState::New }),
        _ => None,
    };
    let reply = ServerHello {
        t: "hello".into(),
        protocol: PROTOCOL,
        protocol_min: PROTOCOL_MIN,
        contract: shared.backend.interface.contract.clone(),
        accepted,
        message,
        update_to,
        server: shared.cfg.name.clone(),
        max_frame_bytes: shared.cfg.limits.max_frame_bytes as u64,
        key: if sealed.is_some() { seal::encode_b64(&shared.channel_key.public()) } else { String::new() },
        nonce: if sealed.is_some() { seal::encode_b64(&own_nonce) } else { String::new() },
        session,
    };
    let _ = tx.send(Message::text(proto::to_text(&reply))).await;
    if accepted == Accepted::Refused {
        let mut r = LogRecord::new("refused");
        r.connection = Some(conn.id);
        r.outcome = Some("version".into());
        shared.sink.emit(&r);
        return false;
    }
    if let Some(channel) = sealed {
        let (sender, receiver) = channel.split();
        conn.receiver = Some(receiver);
        if let Ok(mut slot) = conn.seal_slot.lock() {
            *slot = Some(sender);
        }
        let _ = tx.send(Message::Ping(SEAL_ON.to_vec().into())).await;
    }
    conn.hello = Some(Hello { client_interface: shared.backend.interface_for(&h.contract).cloned(), session: h.session.clone(), contract: h.contract });
    true
}

// ── a call ────────────────────────────────────────────────────────────────────

async fn on_call(shared: &Arc<Shared>, conn: &mut Conn, tx: &mpsc::Sender<Message>, call: proto::Call) {
    let started = Instant::now();
    let id = call.id;
    let call_no = shared.next_call.fetch_add(1, Ordering::SeqCst);
    let name = call.program.trim().to_ascii_uppercase();
    let bytes_in: usize = call.args.iter().map(|a| a.json.get().len()).sum();

    let log_fail = |shared: &Shared, conn: &Conn, subject: Option<&str>, e: &CallError, program: Option<&str>| {
        shared.stats.calls_failed.fetch_add(1, Ordering::SeqCst);
        let mut r = LogRecord::new("call");
        r.call = Some(call_no);
        r.connection = Some(conn.id);
        r.program = program.map(str::to_owned);
        r.subject = subject.map(str::to_owned);
        r.duration_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
        r.outcome = Some(e.class.wire().to_string());
        r.code = Some(e.code);
        r.bytes_in = Some(bytes_in);
        shared.sink.emit(&r);
    };

    macro_rules! refuse {
        ($e:expr, $subject:expr, $program:expr) => {{
            let e: CallError = $e;
            log_fail(shared, conn, $subject, &e, $program);
            send_error(tx, Some(id), &e).await;
            return;
        }};
    }

    if conn.hello.is_none() {
        refuse!(CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "send hello first"), None, None);
    }
    if !conn.rate.take() {
        refuse!(CallError::new(ErrorClass::Limit, codes::RATE_LIMITED, "too many calls on this connection; slow down"), None, None);
    }

    let prog = shared.backend.program(&name).cloned();
    let public = prog.as_ref().is_some_and(|p| p.sig.public);

    // Authentication — before the program is even looked at, unless it is public.
    let mut claims: Option<Claims> = None;
    if !public {
        let c = match &call.token {
            Some(t) => shared.validator.validate(t).await,
            None => match &conn.claims {
                Some(c) => shared.validator.recheck(c).map(|_| c.clone()),
                None => Err(CallError::new(ErrorClass::Authentication, codes::TOKEN_MISSING, "no token: authenticate before calling")),
            },
        };
        match c {
            Ok(c) => claims = Some(c),
            Err(e) => refuse!(e, None, None),
        }
    } else if let Some(c) = &conn.claims {
        // A public program still sees who calls, when someone is signed in.
        if shared.validator.recheck(c).is_ok() {
            claims = Some(c.clone());
        }
    }
    let subject = claims.as_ref().map(|c| c.sub.clone());

    let Some(prog) = prog else {
        refuse!(CallError::new(ErrorClass::NotFound, codes::UNKNOWN_PROGRAM, "no such program"), subject.as_deref(), None);
    };

    let key = subject.clone().unwrap_or_else(|| format!("ip:{}", conn.peer.ip()));
    // The session this call belongs to: the one the client named, or this connection.
    let idem_session = conn.hello.as_ref().and_then(|h| h.session.clone()).unwrap_or_else(|| format!("c{}", conn.id));
    if !shared.user_limiter.take(&key) {
        refuse!(CallError::new(ErrorClass::Limit, codes::RATE_LIMITED, "too many calls from this user; slow down"), subject.as_deref(), Some(&name));
    }

    // Authorisation — before the program starts.
    if !public {
        let c = claims.as_ref().expect("authenticated above");
        if !c.has_any_role(&prog.sig.roles) {
            refuse!(CallError::new(ErrorClass::Authorisation, codes::ROLE_REFUSED, "the caller's roles do not allow this program"), subject.as_deref(), Some(&name));
        }
    }

    // A stream is subscribed to, not called.
    if prog.sig.stream {
        refuse!(CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "this program is a stream: subscribe to it"), subject.as_deref(), Some(&name));
    }

    // `per-connection`: the state belongs to the first user this connection served (WASM-003 Q2).
    if let Some(state) = &conn.state {
        let admitted = state.lock().unwrap_or_else(|e| e.into_inner()).admit(subject.as_deref());
        if let Err(e) = admitted {
            refuse!(e, subject.as_deref(), Some(&name));
        }
    }

    // How long this call may take: the client's own limit, never above the backend's.
    let ceiling = if prog.sig.long_running { shared.cfg.limits.long_call_timeout_ms } else { shared.cfg.limits.call_timeout_ms };
    let timeout_ms = call.timeout_ms.map(|t| t.min(ceiling)).unwrap_or(ceiling);

    // Concurrency.
    let Ok(conn_permit) = conn.calls.clone().try_acquire_owned() else {
        refuse!(CallError::new(ErrorClass::Limit, codes::TOO_MANY_CALLS, "too many calls in flight on this connection"), subject.as_deref(), Some(&name));
    };
    let Ok(global_permit) = shared.calls.clone().try_acquire_owned() else {
        refuse!(CallError::new(ErrorClass::Limit, codes::TOO_MANY_CALLS, "the backend is busy; try again"), subject.as_deref(), Some(&name));
    };

    let modes: Vec<Mode> = call.args.iter().map(|a| a.mode).collect();
    let arg_texts: Vec<String> = call.args.iter().map(|a| a.json.get().to_string()).collect();
    let client_interface = conn.hello.as_ref().and_then(|h| h.client_interface.clone());
    let client_contract = conn.hello.as_ref().map(|h| h.contract.clone()).unwrap_or_default();

    // Idempotency (WASM-014 R9, R10): a key seen before is answered from the store and the
    // program is not run again; the same key with another request is refused.
    let idem_key = call.key.clone().filter(|k| (8..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_graphic()));
    let fingerprint = idem::fingerprint(&name, &modes.iter().zip(arg_texts.iter()).map(|(m, t)| format!("{}:{t}", if *m == Mode::Ref { "ref" } else { "val" })).collect::<Vec<_>>());
    if let Some(k) = &idem_key {
        let give_up = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match shared.idem.begin(&key, &idem_session, k, &fingerprint) {
                idem::Begin::Fresh => break,
                idem::Begin::Replay(outcome) => {
                    shared.stats.replays.fetch_add(1, Ordering::SeqCst);
                    let mut rec = LogRecord::new("call");
                    rec.call = Some(call_no);
                    rec.connection = Some(conn.id);
                    rec.program = Some(name.clone());
                    rec.subject = subject.clone();
                    rec.duration_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                    rec.bytes_in = Some(bytes_in);
                    rec.note = Some("answered from the idempotency store".into());
                    match outcome {
                        idem::Outcome::Reply { args, returning, .. } => {
                            let texts: Vec<Option<String>> = args;
                            match build_reply(shared, &prog, &name, id, &modes, call.returning, client_interface.as_ref(), &client_contract, &texts, returning.as_ref()) {
                                Ok(reply) => {
                                    let text = proto::to_text(&reply);
                                    rec.bytes_out = Some(text.len());
                                    rec.outcome = Some("ok".into());
                                    shared.sink.emit(&rec);
                                    let _ = tx.send(Message::text(text)).await;
                                }
                                Err(e) => {
                                    rec.outcome = Some(e.class.wire().to_string());
                                    rec.code = Some(e.code);
                                    shared.sink.emit(&rec);
                                    send_error(tx, Some(id), &e).await;
                                }
                            }
                        }
                        idem::Outcome::Failure(e) => {
                            rec.outcome = Some(e.class.wire().to_string());
                            rec.code = Some(e.code);
                            shared.sink.emit(&rec);
                            send_error(tx, Some(id), &e).await;
                        }
                    }
                    return;
                }
                idem::Begin::Wait => {
                    if Instant::now() > give_up {
                        refuse!(CallError::new(ErrorClass::Limit, codes::CALL_TIMEOUT, "the first call with this key is still running"), subject.as_deref(), Some(&name));
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                idem::Begin::Mismatch => {
                    refuse!(CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, "this idempotency key was used with a different request"), subject.as_deref(), Some(&name));
                }
            }
        }
    }

    // Ordering: calls of one connection run in the order they were made, unless the
    // program is declared independent — which a connection that keeps state ignores:
    // its calls take turns.
    let session = conn.state.clone();
    let ticket = if prog.sig.independent && session.is_none() {
        None
    } else {
        let t = conn.next_ticket;
        conn.next_ticket += 1;
        Some(t)
    };
    let served = conn.served.clone();
    let running = Running::new(prog.sig.long_running);
    if let Ok(mut m) = conn.in_flight.lock() {
        m.insert(id, running.clone());
    }
    let in_flight = conn.in_flight.clone();
    let tx = tx.clone();
    let shared = shared.clone();
    let conn_id = conn.id;
    let file_lock_wait_ms = shared.cfg.limits.file_lock_wait_ms;
    let engine = shared.engine.clone();
    let configurations = shared.cfg.configurations.clone();
    let files: Option<Arc<dyn BackendFiles>> = subject.clone().map(|s| Arc::new(CallFiles { store: shared.files.clone(), subject: s }) as Arc<dyn BackendFiles>);
    let progress: Option<Box<dyn Fn(u8, &str) + Send>> = if prog.sig.long_running {
        let (ptx, last) = (tx.clone(), Mutex::new(Instant::now() - Duration::from_secs(1)));
        Some(Box::new(move |percent, message| {
            // At most ten a second; the last one, 100 %, is never dropped.
            if let Ok(mut l) = last.lock() {
                if percent < 100 && l.elapsed() < Duration::from_millis(100) {
                    return;
                }
                *l = Instant::now();
            }
            let text = proto::to_text(&Progress { t: "progress".into(), id, percent, message: message.to_string() });
            if percent >= 100 {
                let _ = ptx.blocking_send(Message::text(text));
            } else {
                let _ = ptx.try_send(Message::text(text));
            }
        }))
    } else {
        None
    };

    tokio::spawn(async move {
        let _permits = (conn_permit, global_permit);
        // Wait for this call's turn.
        if let Some(t) = ticket {
            let mut rx = served.subscribe();
            let _ = rx.wait_for(|v| *v == t).await;
        }
        let claim_map: HashMap<String, String> = claims.as_ref().map(|c| c.flat.clone().into_iter().collect()).unwrap_or_default();
        let prog2 = prog.clone();
        let opts = ExecOptions {
            claims: claim_map,
            roles: claims.as_ref().map(|c| c.roles.iter().cloned().collect()).unwrap_or_default(),
            cancel: running.hard.clone(),
            cancel_requested: running.soft.clone(),
            file_lock_wait: Duration::from_millis(file_lock_wait_ms),
            progress,
            emit: None,
            files,
            configurations,
            outside: shared.questions.as_ref().map(|q| q.during(Duration::from_millis(timeout_ms), running.hard.clone())),
            // The identity programs are not WebSocket exports (WASM-009 D4).
            identity: None,
            refused: Some(refusal_log(&shared, Some(call_no), conn_id, &name, subject.clone())),
            drafts: shared.cfg.mode == crate::config::RunMode::Development,
            // A page's call never asks a refresh in a release run (spec 118 T19).
            refreshes: false,
        };
        let args2 = arg_texts.clone();
        let mode = if session.is_some() { StateMode::PerConnection } else { StateMode::PerCall };
        let work = tokio::task::spawn_blocking(move || match session {
            // The claims are installed again at every call, so a refreshed token is what the program sees.
            Some(s) => s.lock().unwrap_or_else(|e| e.into_inner()).execute(&prog2, &args2, opts),
            None => engine.execute(&prog2, &args2, opts),
        });
        let outcome: Result<ExecResult, CallError> = match tokio::time::timeout(Duration::from_millis(timeout_ms), work).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(CallError::new(ErrorClass::Server, codes::PROGRAM_FAULT, "the program failed unexpectedly")),
            Err(_) => {
                running.hard.store(true, Ordering::SeqCst);
                Err(CallError::new(ErrorClass::Limit, codes::CALL_TIMEOUT, format!("the call ran over its time limit of {timeout_ms} ms and was stopped")))
            }
        };
        if let Ok(mut m) = in_flight.lock() {
            m.remove(&id);
        }
        // Next in line may go.
        if ticket.is_some() {
            served.send_modify(|v| *v += 1);
        }
        // What is kept for a repeat: an answer, and a failure the program itself reported.
        // A timeout, a limit, a cancel or a fault must stay retryable.
        if let Some(k) = &idem_key {
            let keep = match &outcome {
                Ok(res) => Some(idem::Outcome::Reply { args: res.args.iter().map(|a| Some(a.clone())).collect(), returning: res.returning.clone(), warnings: Vec::new() }),
                Err(e) if e.class == ErrorClass::Application && e.code != codes::CANCELLED => Some(idem::Outcome::Failure(e.clone())),
                Err(_) => None,
            };
            shared.idem.finish(&key, &idem_session, k, &fingerprint, keep);
        }

        let mut rec = LogRecord::new("call");
        rec.call = Some(call_no);
        rec.connection = Some(conn_id);
        rec.program = Some(name.clone());
        rec.subject = subject.clone();
        rec.duration_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
        rec.bytes_in = Some(bytes_in);
        rec.state = Some(mode.as_str());
        match outcome {
            Ok(res) => {
                let texts: Vec<Option<String>> = res.args.iter().map(|a| Some(a.clone())).collect();
                match build_reply(&shared, &prog, &name, id, &modes, call.returning, client_interface.as_ref(), &client_contract, &texts, res.returning.as_ref()) {
                    Ok(reply) => {
                        let text = proto::to_text(&reply);
                        rec.bytes_out = Some(text.len());
                        rec.outcome = Some("ok".into());
                        shared.stats.calls_ok.fetch_add(1, Ordering::SeqCst);
                        shared.sink.emit(&rec);
                        let _ = tx.send(Message::text(text)).await;
                    }
                    Err(e) => {
                        shared.stats.calls_failed.fetch_add(1, Ordering::SeqCst);
                        rec.outcome = Some(e.class.wire().to_string());
                        rec.code = Some(e.code);
                        shared.sink.emit(&rec);
                        send_error(&tx, Some(id), &e).await;
                    }
                }
            }
            Err(e) => {
                shared.stats.calls_failed.fetch_add(1, Ordering::SeqCst);
                rec.outcome = Some(e.class.wire().to_string());
                rec.code = Some(e.code);
                shared.sink.emit(&rec);
                send_error(&tx, Some(id), &e).await;
            }
        }
    });
}

/// The files a program may reach for the caller it is serving: that caller's uploads,
/// and an offer made to that caller.
struct CallFiles {
    store: Arc<FileStore>,
    subject: String,
}

impl BackendFiles for CallFiles {
    fn resolve(&self, file_id: &str) -> Option<std::path::PathBuf> {
        self.store.uploaded_path(file_id, &self.subject)
    }

    fn publish(&self, path: &std::path::Path) -> Result<String, String> {
        self.store.publish(path, &self.subject)
    }
}

/// The reply to a call: each by-reference answer and the `RETURNING` answer, projected to
/// the layouts the caller's contract version knew, plus the program's deprecation warning.
#[allow(clippy::too_many_arguments)]
/// The `refused` record of a request a call's runtime refused (spec 117 T16d): which call, whose, its code and its
/// fixed-vocabulary note. Never the statement or anything else the caller sent. Then its `audit` record (T65): the
/// same, with the insight, version, page and visual the request named, each a plain name or `?`, never a filter value.
fn refusal_log(shared: &Arc<Shared>, call: Option<u64>, connection: u64, program: &str, subject: Option<String>) -> crate::engine::Refusals {
    let (sink, program) = (shared.sink.clone(), program.to_string());
    Box::new(move |code, note, about| {
        let mut r = LogRecord::new("refused");
        r.call = call;
        r.connection = Some(connection);
        r.program = Some(program.clone());
        r.subject = subject.clone();
        // Code 0 is not a refusal: a report printed for the caller (T83), which only the audit names.
        r.outcome = Some(if code == 0 { "ok" } else { "application" }.into());
        r.code = Some(code).filter(|c| *c != 0);
        r.note = Some(note.into());
        if code != 0 {
            sink.emit(&r);
        }
        let named = |n: &str| Some(n.to_string()).filter(|n| !n.is_empty());
        let mut a = r;
        a.event = "audit";
        (a.insight, a.version, a.page, a.visual) = (named(&about.insight), named(&about.version), named(&about.page), named(&about.visual));
        sink.emit(&a);
    })
}

fn build_reply(
    shared: &Shared,
    prog: &ExportedProgram,
    name: &str,
    id: u64,
    modes: &[Mode],
    wants_returning: bool,
    client_interface: Option<&InterfaceDescription>,
    client_contract: &str,
    args: &[Option<String>],
    returning: Option<&String>,
) -> Result<Reply, CallError> {
    let current = client_contract == shared.backend.interface.contract;
    let client_sig = client_interface.and_then(|i| i.program(name));
    let mut out_args: Vec<Option<Box<RawValue>>> = Vec::new();
    for (i, text) in args.iter().enumerate() {
        let Some(text) = text else {
            out_args.push(None);
            continue;
        };
        if modes.get(i) != Some(&Mode::Ref) {
            out_args.push(None);
            continue;
        }
        let projected = match client_sig.and_then(|s| s.params.get(i)) {
            Some(p) if !current => mapping::project_json(&p.layout, text, usize::MAX >> 4).map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, format!("cannot project the answer: {e}")))?,
            _ => text.clone(),
        };
        out_args.push(Some(RawValue::from_string(projected).map_err(|_| CallError::new(ErrorClass::Server, codes::INTERNAL, "the answer is not JSON"))?));
    }
    let returning = match (returning, wants_returning) {
        (Some(text), true) => {
            let projected = match client_sig.and_then(|s| s.returning.as_ref()) {
                Some(p) if !current => mapping::project_json(&p.layout, text, usize::MAX >> 4).unwrap_or_else(|_| text.clone()),
                _ => text.clone(),
            };
            RawValue::from_string(projected).ok()
        }
        _ => None,
    };
    let mut warnings = Vec::new();
    if let Some(d) = prog.sig.deprecated.as_ref() {
        warnings.push(match &d.removal {
            Some(r) => format!("{name} is deprecated (removed in contract {r}): {}", d.message),
            None => format!("{name} is deprecated: {}", d.message),
        });
    }
    Ok(Reply { t: "reply".into(), id, args: out_args, returning, warnings })
}

// ── a stream (WASM-014 R14) ───────────────────────────────────────────────────

async fn on_subscribe(shared: &Arc<Shared>, conn: &mut Conn, tx: &mpsc::Sender<Message>, s: proto::Subscribe) {
    let id = s.id;
    let name = s.program.trim().to_ascii_uppercase();
    let started = Instant::now();
    let call_no = shared.next_call.fetch_add(1, Ordering::SeqCst);
    let conn_id = conn.id;
    let refuse = |e: CallError| {
        let mut r = LogRecord::new("call");
        r.call = Some(call_no);
        r.connection = Some(conn_id);
        r.program = Some(name.clone());
        r.outcome = Some(e.class.wire().to_string());
        r.code = Some(e.code);
        r.note = Some("subscribe".into());
        shared.sink.emit(&r);
        e
    };
    macro_rules! no {
        ($e:expr) => {{
            let e = refuse($e);
            send_error(tx, Some(id), &e).await;
            return;
        }};
    }
    if conn.hello.is_none() {
        no!(CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "send hello first"));
    }
    if !conn.rate.take() {
        no!(CallError::new(ErrorClass::Limit, codes::RATE_LIMITED, "too many messages on this connection; slow down"));
    }
    let prog = shared.backend.program(&name).cloned();
    let public = prog.as_ref().is_some_and(|p| p.sig.public);
    let claims: Option<Claims> = match &conn.claims {
        Some(c) => shared.validator.recheck(c).ok().map(|_| c.clone()),
        None => None,
    };
    if !public && claims.is_none() {
        let e = match &conn.claims {
            Some(c) => shared.validator.recheck(c).err().unwrap_or_else(|| CallError::new(ErrorClass::Authentication, codes::TOKEN_MISSING, "no token: authenticate before subscribing")),
            None => CallError::new(ErrorClass::Authentication, codes::TOKEN_MISSING, "no token: authenticate before subscribing"),
        };
        no!(e);
    }
    let Some(prog) = prog else {
        no!(CallError::new(ErrorClass::NotFound, codes::UNKNOWN_PROGRAM, "no such program"));
    };
    if !prog.sig.stream {
        no!(CallError::new(ErrorClass::Validation, codes::BAD_MESSAGE, "this program is not a stream: call it"));
    }
    let subject = claims.as_ref().map(|c| c.sub.clone());
    if !public {
        let c = claims.as_ref().expect("authenticated above");
        if !c.has_any_role(&prog.sig.roles) {
            no!(CallError::new(ErrorClass::Authorisation, codes::ROLE_REFUSED, "the caller's roles do not allow this program"));
        }
    }
    let limiter_key = subject.clone().unwrap_or_else(|| format!("ip:{}", conn.peer.ip()));
    if !shared.user_limiter.take(&limiter_key) {
        no!(CallError::new(ErrorClass::Limit, codes::RATE_LIMITED, "too many calls from this user; slow down"));
    }
    let active = conn.subs.lock().map(|m| m.len()).unwrap_or(0);
    if active >= shared.cfg.limits.max_subscriptions_per_connection {
        no!(CallError::new(ErrorClass::Limit, codes::TOO_MANY_CALLS, "too many subscriptions on this connection"));
    }
    let Ok(global_permit) = shared.calls.clone().try_acquire_owned() else {
        no!(CallError::new(ErrorClass::Limit, codes::TOO_MANY_CALLS, "the backend is busy; try again"));
    };
    let arg_texts: Vec<String> = s.args.iter().map(|a| a.json.get().to_string()).collect();

    let running = Running::new(true);
    if let Ok(mut m) = conn.subs.lock() {
        m.insert(id, running.clone());
    }
    shared.stats.subscriptions_active.fetch_add(1, Ordering::SeqCst);
    let _ = tx.send(Message::text(proto::to_text(&Subscribed { t: "subscribed".into(), id }))).await;

    let (tx, shared, subs) = (tx.clone(), shared.clone(), conn.subs.clone());
    let engine = shared.engine.clone();
    let claim_map: HashMap<String, String> = claims.as_ref().map(|c| c.flat.clone().into_iter().collect()).unwrap_or_default();
    let files: Option<Arc<dyn BackendFiles>> = subject.clone().map(|s| Arc::new(CallFiles { store: shared.files.clone(), subject: s }) as Arc<dyn BackendFiles>);
    let slow = Arc::new(AtomicBool::new(false));
    tokio::spawn(async move {
        let _permit = global_permit;
        let seq = AtomicU64::new(0);
        let (etx, slow2) = (tx.clone(), slow.clone());
        let emit: Box<dyn Fn(&str) -> bool + Send> = Box::new(move |json| {
            let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
            let Ok(data) = RawValue::from_string(json.to_string()) else { return false };
            let text = proto::to_text(&Event { t: "event".into(), sub: id, seq: n, data });
            if etx.try_send(Message::text(text)).is_err() {
                // The subscriber is not keeping up: it is ended rather than buffered without bound.
                slow2.store(true, Ordering::SeqCst);
                return false;
            }
            true
        });
        let opts = ExecOptions {
            claims: claim_map,
            roles: claims.as_ref().map(|c| c.roles.iter().cloned().collect()).unwrap_or_default(),
            cancel: running.hard.clone(),
            cancel_requested: running.soft.clone(),
            file_lock_wait: Duration::from_millis(shared.cfg.limits.file_lock_wait_ms),
            progress: None,
            emit: Some(emit),
            files,
            configurations: shared.cfg.configurations.clone(),
            identity: None,
            refused: Some(refusal_log(&shared, None, conn_id, &name, subject.clone())),
            drafts: shared.cfg.mode == crate::config::RunMode::Development,
            // A page's call never asks a refresh in a release run (spec 118 T19).
            refreshes: false,
            outside: None,
        };
        let prog2 = prog.clone();
        let outcome = tokio::task::spawn_blocking(move || engine.execute(&prog2, &arg_texts, opts)).await;
        if let Ok(mut m) = subs.lock() {
            m.remove(&id);
        }
        shared.stats.subscriptions_active.fetch_sub(1, Ordering::SeqCst);

        let mut rec = LogRecord::new("call");
        rec.call = Some(call_no);
        rec.connection = Some(conn_id);
        rec.program = Some(name.clone());
        rec.subject = subject.clone();
        rec.duration_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
        rec.note = Some("stream".into());
        match outcome {
            Ok(Ok(_)) => {
                rec.outcome = Some("ok".into());
                shared.sink.emit(&rec);
                let _ = tx.send(Message::text(proto::to_text(&SubEnd { t: "sub-end".into(), sub: id }))).await;
            }
            // The client unsubscribed or went away: it asked for this, so nothing is said.
            Ok(Err(e)) if e.code == codes::CANCELLED && !slow.load(Ordering::SeqCst) => {
                rec.outcome = Some("cancelled".into());
                shared.sink.emit(&rec);
            }
            Ok(Err(e)) => {
                let e = if slow.load(Ordering::SeqCst) {
                    CallError::new(ErrorClass::Limit, codes::TOO_MANY_CALLS, "the subscription was ended: the client was not keeping up with the stream")
                } else {
                    e
                };
                rec.outcome = Some(e.class.wire().to_string());
                rec.code = Some(e.code);
                shared.sink.emit(&rec);
                send_error(&tx, Some(id), &e).await;
            }
            Err(_) => {
                let e = CallError::new(ErrorClass::Server, codes::PROGRAM_FAULT, "the program failed unexpectedly");
                rec.outcome = Some("server".into());
                shared.sink.emit(&rec);
                send_error(&tx, Some(id), &e).await;
            }
        }
    });
}

/// The marker the handshake queues behind the server's `hello`: a Ping payload no client can send (a
/// peer's Ping is answered by the library, never queued here).
const SEAL_ON: &[u8] = b"prc-seal-on";

/// The sealed channel's key pair, from the operating system's random source (WASM-003 R24).
fn new_channel_key() -> cobolt_wire::seal::KeyPair {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the operating system's random source");
    let k = cobolt_wire::seal::KeyPair::from_bytes(b);
    b.fill(0);
    k
}

#[cfg(test)]
mod negotiate_tests {
    use super::*;

    /// WASM-014 T1 (R1–R3): every outcome of the version negotiation, with the message a person reads.
    #[test]
    fn negotiate_table() {
        let (lo, hi) = (PROTOCOL_MIN, PROTOCOL);
        // (client protocol, client contract, server contract, outcome, the message must contain, update_to)
        let rows: Vec<(u32, &str, &str, Accepted, &str, Option<&str>)> = vec![
            (hi, "1.2.0", "1.2.0", Accepted::Ok, "", None),
            (hi, "1.0.0", "1.2.0", Accepted::Warn, "compatible", Some("1.2.0")),
            (hi, "1.2.0", "1.2.5", Accepted::Ok, "", None),
            (hi, "1.3.0", "1.2.0", Accepted::Refused, "update the backend", None),
            (hi, "2.0.0", "1.2.0", Accepted::Refused, "update the backend", None),
            (hi, "1.9.0", "2.0.0", Accepted::Refused, "update the application", Some("2.0.0")),
            (hi, "one.two", "1.2.0", Accepted::Refused, "major.minor.patch", None),
            (lo.saturating_sub(1), "1.2.0", "1.2.0", Accepted::Refused, "update the application", Some("1.2.0")),
            (0, "1.2.0", "1.2.0", Accepted::Refused, "update the application", Some("1.2.0")),
            (hi + 1, "1.2.0", "1.2.0", Accepted::Refused, "update the backend", None),
        ];
        println!("{:<8} {:<8} {:<8} {:<8} message", "protocol", "client", "server", "outcome");
        for (p, client, server, want, needle, update) in rows {
            let (got, message, update_to) = negotiate(server, p, client);
            println!("{p:<8} {client:<8} {server:<8} {got:<8?} {message}");
            assert_eq!(got, want, "protocol {p}, client {client}, server {server}");
            assert!(message.contains(needle), "the message `{message}` should say `{needle}`");
            assert_eq!(update_to.as_deref(), update, "update_to for protocol {p}, client {client}, server {server}");
            if got != Accepted::Ok {
                assert!(message.len() > 20 && message.chars().next().is_some_and(|c| c.is_alphabetic()), "a person can read `{message}`");
            }
        }
    }
}
