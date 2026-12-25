// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Rust client of the backend channel (WASM-003 R7, R8, R13; WASM-014).
//!
//! It is what makes `CALL … WITH WEBSOCKET LINKAGE` work in a desktop or native
//! host: [`WsClient`] implements [`cobolt_wire::call::Transport`]. The browser has
//! its own client in the player; the rules are the same.
//!
//! **One connection, one actor.** A [`WsClient`] is a handle (cheap to clone, every
//! clone shares the connection). The connection is owned by one task on a private
//! runtime thread; the interpreter's thread talks to it through channels and
//! blocks only on its own call, so a form keeps painting while a call is pending.
//!
//! **What the client does so the developer does not have to:** connect lazily,
//! say `hello` and check the answer, send the bearer token as the first message
//! after it (never in the URL), correlate answers by id, refresh an expired token
//! and repeat the call once, ping-pong with the server, reconnect by the one
//! retry policy (`cobolt_wire::retry`, WASM-003 R25: windows of 10, 20 and 30 s,
//! then give up), repeat a call a lost connection interrupted **only** when its
//! program is declared safe to repeat, re-subscribe streams, and report — for a
//! call it could not finish — whether the backend *may have run it*. While it
//! retries the client is *blocked* ([`WsClient::link_status`]); no call's timeout
//! runs meanwhile and new calls wait.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::Message;

use cobolt_wire::call::{ArgMode, CallObserver, CallReply, CallRequest, DownloadRequest, DownloadResult, StreamNote, Transport, UploadRequest, UploadResult};
use cobolt_wire::contract::{InterfaceDescription, PROTOCOL};
use cobolt_wire::error::{codes, CallError, ErrorClass};
use cobolt_wire::proto::{self, Accepted, ServerFrame, ServerHello};

// ── configuration ─────────────────────────────────────────────────────────────

/// Where the bearer token comes from. `refresh` is asked when the backend says
/// the token expired; `None` means there is no fresher one.
pub trait TokenSource: Send + Sync {
    fn token(&self) -> Option<String>;
    fn refresh(&self) -> Option<String> {
        self.token()
    }
}

/// A token that is a fixed string.
pub struct StaticToken(pub String);

impl TokenSource for StaticToken {
    fn token(&self) -> Option<String> {
        Some(self.0.clone())
    }
    fn refresh(&self) -> Option<String> {
        None
    }
}

/// A token read from the environment (`env:NAME`) or from a file (`file:PATH`)
/// each time it is asked for, so a developer can replace it while the program
/// runs. Anything else is the token itself.
pub struct SpecToken(pub String);

impl TokenSource for SpecToken {
    fn token(&self) -> Option<String> {
        let spec = self.0.trim();
        let text = if let Some(name) = spec.strip_prefix("env:") {
            std::env::var(name).ok()?
        } else if let Some(path) = spec.strip_prefix("file:") {
            std::fs::read_to_string(path).ok()?.trim().to_string()
        } else {
            spec.to_string()
        };
        (!text.is_empty()).then_some(text)
    }
}

#[derive(Clone)]
pub struct ClientConfig {
    /// `wss://host:port/ws` (or `ws://127.0.0.1:port/ws` for a development run).
    pub url: String,
    /// The contract version this application was built against.
    pub contract: String,
    pub client_name: String,
    /// One more trusted root, PEM (a development certificate or a private CA).
    pub extra_root_pem: Option<Vec<u8>>,
    pub token: Option<Arc<dyn TokenSource>>,
    /// The backend's interface description, for which programs are safe to repeat.
    pub interface: Option<InterfaceDescription>,
    /// Sent as the `Origin` header (a browser sends its own).
    pub origin: Option<String>,
    pub connect_timeout: Duration,
    /// How long a call may take on the client's clock.
    pub call_timeout: Duration,
    /// The largest call frame this application sends, in bytes (the project's
    /// `max_payload_bytes`, WASM-005 R11). A larger one fails with
    /// `limit 7000` before a byte of it is sent; the backend's own announced
    /// limit applies as well. `None`: only the backend's.
    pub max_payload: Option<u64>,
    /// How a broken connection is tried again (WASM-003 R25). The defaults are the
    /// only values an application uses; tests pass a shorter one.
    pub retry: cobolt_wire::retry::Policy,
    /// The session this client names in every `hello` (WASM-014 R9): 32 lowercase hex characters kept in memory only, so a
    /// reconnect continues the session and a new client starts another.
    pub session: String,
    /// Every call carries `token`'s token as read when the call is made, and fails with
    /// `authentication 2000` without one (spec 117 T66: an insight shown as the user signed in to a
    /// control). The connection's own sign-in never stands in for a call: when the user signs out
    /// or another signs in, the next call is theirs.
    pub per_call_token: bool,
}

impl ClientConfig {
    pub fn new(url: impl Into<String>, contract: impl Into<String>) -> Self {
        ClientConfig {
            url: url.into(),
            contract: contract.into(),
            client_name: format!("prc-client/{}", env!("CARGO_PKG_VERSION")),
            extra_root_pem: None,
            token: None,
            interface: None,
            origin: None,
            connect_timeout: Duration::from_secs(10),
            call_timeout: Duration::from_secs(60),
            max_payload: None,
            retry: cobolt_wire::retry::Policy::default(),
            session: random_hex(16),
            per_call_token: false,
        }
    }
}

/// A token read from a function each time it is asked for (spec 117 T66): a signed-in control's.
pub struct FnToken(pub cobolt_runtime::interpreter::remote::IdentityToken);

impl TokenSource for FnToken {
    fn token(&self) -> Option<String> {
        (self.0)()
    }
}

/// What the connection tells its host about the retry policy (WASM-003 R26). No
/// desktop host draws a modal from it yet (O9); it is here to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkStatus {
    /// The connection broke and is being tried again.
    pub blocked: bool,
    /// The last retry cycle gave up and no connection has worked since.
    pub unreachable: bool,
}

#[derive(Default)]
struct Link {
    blocked: AtomicBool,
    unreachable: AtomicBool,
}

// ── what the actor reports ────────────────────────────────────────────────────

enum Note {
    Progress(u8, String),
    /// The connection's hello was not ok: state, message, update-to (WASM-014 T9).
    Version(String, String, String),
    Done(Result<CallReply, CallError>),
}

/// One thing a subscription delivers.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamItem {
    /// An item of the stream; `seq` counts from 1 for each (re)subscription.
    Event { seq: u64, json: String },
    /// The connection was lost and the stream subscribed again; `seq` restarts at 1.
    Restarted,
    /// The stream program ended.
    Ended,
    /// The subscription failed or was ended by the backend.
    Failed(CallError),
}

/// A live subscription to a stream program.
pub struct Subscription {
    pub id: u64,
    pub items: std_mpsc::Receiver<StreamItem>,
    client: WsClient,
}

impl Subscription {
    pub fn unsubscribe(self) {
        let _ = self.client.shared.tx.send(Cmd::Unsubscribe { id: self.id });
    }
}

#[derive(Debug)]
enum Rpc {
    PutReady(proto::PutReady),
    PutDone(proto::PutDone),
    FileUrl(proto::FileUrl),
}

enum Cmd {
    Call { id: u64, program: String, args: Vec<(ArgMode, String)>, returning: bool, key: String, safe: bool, deadline: Instant, notes: std_mpsc::Sender<Note> },
    Cancel { id: u64 },
    Rpc { id: u64, frame: String, reply: std_mpsc::Sender<Result<Rpc, CallError>> },
    Subscribe { id: u64, program: String, args: Vec<(ArgMode, String)>, items: std_mpsc::Sender<StreamItem> },
    Unsubscribe { id: u64 },
    Hello { reply: std_mpsc::Sender<Result<ServerHello, CallError>> },
    Disconnect,
    /// Orderly end: say `bye` so the backend frees the session, then close.
    Bye,
}

// ── the handle ────────────────────────────────────────────────────────────────

struct Shared {
    tx: mpsc::UnboundedSender<Cmd>,
    cfg: ClientConfig,
    next_id: AtomicU64,
    link: Arc<Link>,
    /// What each live subscription started through [`Transport::subscribe`] has to say. Kept apart from [`Subscription`], which holds a client.
    streams: std::sync::Mutex<HashMap<u64, std_mpsc::Receiver<StreamItem>>>,
}

/// A handle on the connection. Clones share it.
#[derive(Clone)]
pub struct WsClient {
    shared: Arc<Shared>,
}

fn closed(message: &str) -> CallError {
    CallError::transport(codes::CLOSED, message.to_string())
}

/// The backend keeps an upload's state on the connection that began it, so a
/// frame that lands on a fresh connection (the old one was cut and the client
/// reconnected before the frame went out) is answered "begin an upload first".
/// That is a lost connection in effect: begin again with the upload's id and the
/// backend says how much it already holds.
fn upload_state_lost(e: &CallError) -> bool {
    e.class == ErrorClass::Validation && e.code == codes::BAD_MESSAGE && e.message.contains("begin an upload first")
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl WsClient {
    /// A client for `cfg`. Nothing connects until the first use.
    pub fn new(cfg: ClientConfig) -> WsClient {
        let (tx, rx) = mpsc::unbounded_channel();
        let actor_cfg = cfg.clone();
        let link = Arc::new(Link::default());
        let actor_link = link.clone();
        let _ = std::thread::Builder::new().name("prc-ws-client".into()).stack_size(2 * 1024 * 1024).spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(r) => r,
                Err(_) => return,
            };
            rt.block_on(Actor::new(actor_cfg, rx, actor_link).run());
        });
        WsClient { shared: Arc::new(Shared { tx, cfg, next_id: AtomicU64::new(1), link, streams: Default::default() }) }
    }

    /// Whether the connection is being tried again, or the last try gave up (R26).
    pub fn link_status(&self) -> LinkStatus {
        LinkStatus { blocked: self.shared.link.blocked.load(Ordering::SeqCst), unreachable: self.shared.link.unreachable.load(Ordering::SeqCst) }
    }

    fn id(&self) -> u64 {
        self.shared.next_id.fetch_add(1, Ordering::SeqCst)
    }

    pub fn config(&self) -> &ClientConfig {
        &self.shared.cfg
    }

    /// Connect now (if not connected) and return what the backend said in its `hello`.
    pub fn hello(&self) -> Result<ServerHello, CallError> {
        let (tx, rx) = std_mpsc::channel();
        self.shared.tx.send(Cmd::Hello { reply: tx }).map_err(|_| closed("the client has stopped"))?;
        rx.recv_timeout(self.shared.cfg.connect_timeout + Duration::from_secs(5)).map_err(|_| CallError::transport(codes::TIMEOUT, "no answer to hello").may_have_run(false))?
    }

    /// End the session for good (sign-out, the application closing): the backend frees what it kept for it (WASM-014 R9).
    pub fn end_session(&self) {
        let _ = self.shared.tx.send(Cmd::Bye);
    }

    /// Drop the connection (the next use connects again).
    pub fn disconnect(&self) {
        let _ = self.shared.tx.send(Cmd::Disconnect);
    }

    /// Subscribe to a stream program.
    pub fn subscribe(&self, program: &str, args: Vec<(ArgMode, String)>) -> Result<Subscription, CallError> {
        let id = self.id();
        let (tx, rx) = std_mpsc::channel();
        self.shared.tx.send(Cmd::Subscribe { id, program: program.trim().to_ascii_uppercase(), args, items: tx }).map_err(|_| closed("the client has stopped"))?;
        Ok(Subscription { id, items: rx, client: self.clone() })
    }

    fn rpc(&self, build: impl FnOnce(u64) -> String, timeout: Duration) -> Result<Rpc, CallError> {
        let id = self.id();
        let (tx, rx) = std_mpsc::channel();
        self.shared.tx.send(Cmd::Rpc { id, frame: build(id), reply: tx }).map_err(|_| closed("the client has stopped"))?;
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => Err(CallError::transport(codes::TIMEOUT, "the backend did not answer in time").may_have_run(true)),
        }
    }

    fn max_frame(&self) -> u64 {
        self.hello().map(|h| h.max_frame_bytes).unwrap_or(1 << 20)
    }

    /// Upload a local file into one of the backend's upload slots, in pieces,
    /// resuming after a lost connection. Returns the backend's name for the file.
    pub fn upload(&self, req: &UploadRequest, observer: &mut dyn CallObserver) -> Result<UploadResult, CallError> {
        let meta = std::fs::metadata(&req.path).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, format!("cannot read {}: {e}", req.path.display())))?;
        let size = meta.len();
        // The whole-file checksum goes ahead of the data, so the backend can verify it at the end.
        let sha = {
            let mut f = std::fs::File::open(&req.path).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, e.to_string()))?;
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, e.to_string()))?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex(&h.finalize())
        };
        let frame_cap = self.max_frame().max(8 * 1024);
        // Base64 grows data by a third; leave room for the envelope.
        let chunk = (((frame_cap.saturating_sub(2048)) / 4 * 3) as usize).clamp(1024, 4 * 1024 * 1024);
        let mut resume: Option<String> = None;
        let mut attempts = 0u32;
        let timeout = Duration::from_secs(30);
        'outer: loop {
            attempts += 1;
            let begin = self.rpc(
                |id| proto::to_text(&proto::PutBegin { t: "put-begin".into(), id, slot: req.slot.clone(), name: req.name.clone(), size, mime: req.mime.clone(), sha256: sha.clone(), resume: resume.clone() }),
                timeout,
            );
            let ready = match begin {
                Ok(Rpc::PutReady(r)) => r,
                Ok(other) => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, format!("unexpected answer to put-begin: {other:?}"))),
                Err(e) if e.class == ErrorClass::Transport && attempts < 6 => {
                    std::thread::sleep(Duration::from_millis(200 * attempts as u64));
                    continue 'outer;
                }
                Err(e) => return Err(e),
            };
            resume = Some(ready.upload.clone());
            let mut offset = ready.have;
            let mut file = std::fs::File::open(&req.path).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, e.to_string()))?;
            std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(offset)).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, e.to_string()))?;
            while offset < size {
                let want = chunk.min((size - offset) as usize);
                let mut data = vec![0u8; want];
                std::io::Read::read_exact(&mut file, &mut data).map_err(|e| CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, e.to_string()))?;
                let b64 = B64.encode(&data);
                let at = offset;
                let ack = self.rpc(|id| proto::to_text(&proto::PutChunk { t: "put-chunk".into(), id, offset: at, data: b64 }), timeout);
                match ack {
                    Ok(Rpc::PutReady(r)) => offset = r.have,
                    Ok(other) => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, format!("unexpected answer to put-chunk: {other:?}"))),
                    Err(e) if (e.class == ErrorClass::Transport || upload_state_lost(&e)) && attempts < 6 => {
                        std::thread::sleep(Duration::from_millis(200 * attempts as u64));
                        continue 'outer;
                    }
                    Err(e) => return Err(e),
                }
                observer.progress(((offset as f64 / size.max(1) as f64) * 100.0) as u8, &format!("uploading {}", req.name));
            }
            let end = self.rpc(|id| proto::to_text(&proto::PutEnd { t: "put-end".into(), id }), timeout);
            match end {
                Ok(Rpc::PutDone(d)) => return Ok(UploadResult { file: d.file, size: d.size }),
                Ok(other) => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, format!("unexpected answer to put-end: {other:?}"))),
                Err(e) if (e.class == ErrorClass::Transport || upload_state_lost(&e)) && attempts < 6 => {
                    std::thread::sleep(Duration::from_millis(200 * attempts as u64));
                    continue 'outer;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Download a file the backend offers, through the short-lived address it issues.
    pub fn download(&self, req: &DownloadRequest, observer: &mut dyn CallObserver) -> Result<DownloadResult, CallError> {
        let file = req.file.clone();
        let url = match self.rpc(|id| proto::to_text(&proto::GetFile { t: "get-file".into(), id, file }), Duration::from_secs(30))? {
            Rpc::FileUrl(u) => u,
            other => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, format!("unexpected answer to get-file: {other:?}"))),
        };
        let part = req.dest.with_extension("part");
        let _ = std::fs::remove_file(&part);
        let uri: Uri = self.shared.cfg.url.parse().map_err(|_| CallError::transport(codes::NOT_CONFIGURED, "the backend address is not a URL"))?;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| CallError::transport(codes::NO_CONNECTION, e.to_string()))?;
        let cfg = self.shared.cfg.clone();
        let total = url.size;
        let mut have = 0u64;
        let mut attempts = 0;
        while have < total || total == 0 && attempts == 0 {
            attempts += 1;
            if attempts > 6 {
                return Err(CallError::transport(codes::CLOSED, "the download keeps breaking off").may_have_run(true));
            }
            let r = rt.block_on(http_get_range(&cfg, &uri, &url.path, have, &part));
            match r {
                Ok(n) => have += n,
                Err(e) if e.class == ErrorClass::Transport => {
                    have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    std::thread::sleep(Duration::from_millis(200 * attempts as u64));
                }
                Err(e) => return Err(e),
            }
            observer.progress(((have as f64 / total.max(1) as f64) * 100.0).min(100.0) as u8, "downloading");
            if total == 0 {
                break;
            }
        }
        let mut f = std::fs::File::open(&part).map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, e.to_string()))?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut n_total = 0u64;
        loop {
            let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, e.to_string()))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            n_total += n as u64;
        }
        if n_total != total || hex(&h.finalize()) != url.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the downloaded file does not match the size and checksum the backend announced"));
        }
        std::fs::rename(&part, &req.dest).map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, format!("cannot place {}: {e}", req.dest.display())))?;
        Ok(DownloadResult { size: n_total })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Transport for WsClient {
    fn call(&mut self, request: &CallRequest) -> Result<CallReply, CallError> {
        self.call_observed(request, &mut cobolt_wire::call::NoObserver)
    }

    fn call_observed(&mut self, request: &CallRequest, observer: &mut dyn CallObserver) -> Result<CallReply, CallError> {
        let id = self.id();
        let program = request.program.trim().to_ascii_uppercase();
        let sig = self.shared.cfg.interface.as_ref().and_then(|i| i.program(&program));
        let safe = sig.map(|p| p.idempotent).unwrap_or(false);
        let long = sig.map(|p| p.long_running).unwrap_or(false);
        let key = request.idempotency_key.clone().unwrap_or_else(|| random_hex(16));
        let deadline = Instant::now() + if long { Duration::from_secs(600) } else { self.shared.cfg.call_timeout };
        let (tx, rx) = std_mpsc::channel();
        let args: Vec<(ArgMode, String)> = request.args.iter().map(|a| (a.mode, a.json.clone())).collect();
        self.shared
            .tx
            .send(Cmd::Call { id, program, args, returning: request.wants_returning, key, safe, deadline, notes: tx })
            .map_err(|_| closed("the client has stopped").may_have_run(false))?;
        let mut cancelled = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Note::Progress(p, m)) => observer.progress(p, &m),
                Ok(Note::Version(s, m, u)) => observer.backend_version(&s, &m, &u),
                Ok(Note::Done(r)) => {
                    // A refusal is the version event too: the call fails `version 600x`, and the application is told why.
                    if let Err(e) = &r {
                        if e.class == ErrorClass::Version {
                            observer.backend_version("refused", &e.message, e.detail.as_deref().unwrap_or(""));
                        }
                    }
                    if let Ok(reply) = &r {
                        for w in &reply.warnings {
                            observer.warning(w);
                        }
                    }
                    return r;
                }
                Err(std_mpsc::RecvTimeoutError::Timeout) => {
                    if !cancelled && observer.cancel_requested() {
                        cancelled = true;
                        let _ = self.shared.tx.send(Cmd::Cancel { id });
                    }
                }
                Err(std_mpsc::RecvTimeoutError::Disconnected) => return Err(closed("the client has stopped").may_have_run(true)),
            }
        }
    }

    fn upload(&mut self, request: &UploadRequest, observer: &mut dyn CallObserver) -> Result<UploadResult, CallError> {
        WsClient::upload(self, request, observer)
    }

    fn download(&mut self, request: &DownloadRequest, observer: &mut dyn CallObserver) -> Result<DownloadResult, CallError> {
        WsClient::download(self, request, observer)
    }

    fn subscribe(&mut self, request: &CallRequest) -> Result<u64, CallError> {
        let args: Vec<(ArgMode, String)> = request.args.iter().map(|a| (a.mode, a.json.clone())).collect();
        let Subscription { id, items, .. } = WsClient::subscribe(self, &request.program, args)?;
        if let Ok(mut g) = self.shared.streams.lock() {
            g.insert(id, items);
        }
        Ok(id)
    }

    fn unsubscribe(&mut self, sub: u64) {
        let known = self.shared.streams.lock().ok().and_then(|mut g| g.remove(&sub)).is_some();
        if known {
            let _ = self.shared.tx.send(Cmd::Unsubscribe { id: sub });
        }
    }

    fn next_item(&mut self, sub: u64) -> Option<StreamNote> {
        let g = self.shared.streams.lock().ok()?;
        let rx = g.get(&sub)?;
        match rx.try_recv() {
            Ok(StreamItem::Event { seq, json }) => Some(StreamNote::Item { seq, json }),
            Ok(StreamItem::Restarted) => Some(StreamNote::Restarted),
            Ok(StreamItem::Ended) => Some(StreamNote::Ended),
            Ok(StreamItem::Failed(e)) => Some(StreamNote::Failed(e)),
            Err(std_mpsc::TryRecvError::Empty) => None,
            Err(std_mpsc::TryRecvError::Disconnected) => Some(StreamNote::Ended),
        }
    }
}

// ── the process-wide default ──────────────────────────────────────────────────

/// What a host gives the client through the environment (the IDE passes these to Run
/// Form, a developer sets them for `rcrun run-form`, a deployment sets them for a
/// built application):
///
/// | variable | meaning |
/// |---|---|
/// | `COBOLT_BACKEND_URL` | the `wss://` address of the backend (`ws://` only to loopback) |
/// | `COBOLT_BACKEND_TOKEN` | the bearer token, or `env:NAME` / `file:PATH` to read it each time it is needed |
/// | `COBOLT_BACKEND_INTERFACE` | the backend's `interface.json`: the contract this application was built against and which programs are safe to repeat |
/// | `COBOLT_BACKEND_CONTRACT` | the contract version, when there is no interface file (default `1.0.0`) |
/// | `COBOLT_BACKEND_CERT` | a PEM file with one more trusted root (a development certificate) |
/// | `COBOLT_BACKEND_ORIGIN` | the `Origin` to present (a browser sends its own) |
/// | `COBOLT_BACKEND_CALL_TIMEOUT_MS` | how long a call waits for its answer (the project's `call_timeout_ms`; default 60 000) |
/// | `COBOLT_BACKEND_MAX_PAYLOAD_BYTES` | the largest call frame sent (the project's `max_payload_bytes`; default: only the backend's announced limit) |
pub fn config_from_env() -> Option<ClientConfig> {
    config_from_vars(|name| std::env::var(name).ok())
}

/// The configuration of the Backend a deployment named `key` (spec 117 M15, a Viewer's `InsightBackendConfig`): the same
/// variables with the name in them, `COBOLT_BACKEND_<key>_URL`, `COBOLT_BACKEND_<key>_TOKEN` and the rest. Nothing is taken
/// from the application's own Backend, so its token never reaches another.
pub fn named_config_from_vars(key: &str, var: impl Fn(&str) -> Option<String>) -> Option<ClientConfig> {
    config_from_vars(|name| var(&name.replacen("COBOLT_BACKEND_", &format!("COBOLT_BACKEND_{key}_"), 1)))
}

/// [`config_from_env`] over any source of variables.
pub fn config_from_vars(var: impl Fn(&str) -> Option<String>) -> Option<ClientConfig> {
    let url = var("COBOLT_BACKEND_URL").filter(|u| !u.trim().is_empty())?;
    let interface = var("COBOLT_BACKEND_INTERFACE")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| InterfaceDescription::from_json(&t).ok());
    let contract = interface
        .as_ref()
        .map(|i| i.contract.clone())
        .or_else(|| var("COBOLT_BACKEND_CONTRACT"))
        .unwrap_or_else(|| "1.0.0".to_string());
    let mut cfg = ClientConfig::new(url.trim(), contract);
    cfg.interface = interface;
    cfg.client_name = format!("rcrun/{}", env!("CARGO_PKG_VERSION"));
    if let Some(t) = var("COBOLT_BACKEND_TOKEN") {
        if !t.trim().is_empty() {
            cfg.token = Some(Arc::new(SpecToken(t)));
        }
    }
    cfg.extra_root_pem = var("COBOLT_BACKEND_CERT").and_then(|p| std::fs::read(p).ok());
    cfg.origin = var("COBOLT_BACKEND_ORIGIN").filter(|o| !o.trim().is_empty());
    // A value that is not a positive number is ignored: the default stands.
    let positive = |name: &str| var(name).and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| *n > 0);
    if let Some(ms) = positive("COBOLT_BACKEND_CALL_TIMEOUT_MS") {
        cfg.call_timeout = Duration::from_millis(ms);
    }
    cfg.max_payload = positive("COBOLT_BACKEND_MAX_PAYLOAD_BYTES");
    Some(cfg)
}

/// Register, once per process, a client built from the environment as the transport
/// every interpreter uses for `CALL … WITH WEBSOCKET LINKAGE`: the root form's, the
/// embedded child forms', a compiled application's. They all share **one connection**.
/// Returns whether a backend is configured; without one nothing is registered and a
/// remote call fails with `transport 1003 no backend configured`, never silently.
///
/// It registers too how a host calls that backend as a user signed in to a control (spec 117 T66): one
/// more connection per identity, every call of which carries that user's token, read at the call. And, configured or not,
/// the other Backends the environment names (M15).
pub fn install_default_from_env() -> bool {
    cobolt_runtime::interpreter::remote::set_named_backends(NamedFromEnv::default());
    let Some(cfg) = config_from_env() else { return false };
    let identities: Mutex<HashMap<String, WsClient>> = Mutex::default();
    let base = cfg.clone();
    cobolt_runtime::interpreter::remote::set_identity_transport_factory(move |key, token| {
        let mut held = identities.lock().unwrap_or_else(|e| e.into_inner());
        let client = held.entry(key.to_string()).or_insert_with(|| WsClient::new(identity_config(&base, token)));
        Some(Box::new(client.clone()) as Box<dyn Transport>)
    });
    let client = WsClient::new(cfg);
    cobolt_runtime::interpreter::remote::set_default_transport_factory(move || Some(Box::new(client.clone()) as Box<dyn Transport>))
}

/// The Backends the environment names, each called over one connection per user it is called as.
#[derive(Default)]
struct NamedFromEnv {
    held: Mutex<HashMap<(String, Option<String>), WsClient>>,
}

impl cobolt_runtime::interpreter::remote::NamedBackends for NamedFromEnv {
    fn configured(&self, key: &str) -> bool {
        std::env::var(cobolt_runtime::insight_call::backend_variable(key)).is_ok_and(|u| !u.trim().is_empty())
    }

    fn transport(&self, key: &str, identity: Option<(&str, cobolt_runtime::interpreter::remote::IdentityToken)>) -> Option<Box<dyn Transport>> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let slot = (key.to_string(), identity.as_ref().map(|(who, _)| who.to_string()));
        if let Some(client) = held.get(&slot) {
            return Some(Box::new(client.clone()));
        }
        let base = named_config_from_vars(key, |name| std::env::var(name).ok())?;
        let client = WsClient::new(match identity {
            Some((_, token)) => identity_config(&base, token),
            None => base,
        });
        held.insert(slot, client.clone());
        Some(Box::new(client))
    }
}

/// `base` with the token of a signed-in user in place of the application's, sent with every call.
pub fn identity_config(base: &ClientConfig, token: cobolt_runtime::interpreter::remote::IdentityToken) -> ClientConfig {
    let mut cfg = base.clone();
    cfg.token = Some(Arc::new(FnToken(token)));
    cfg.per_call_token = true;
    cfg.session = random_hex(16);
    cfg
}

// ── the connection ────────────────────────────────────────────────────────────

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Ws = tokio_tungstenite::WebSocketStream<Box<dyn Io>>;

struct Conn {
    sink: SplitSink<Ws, Message>,
    stream: SplitStream<Ws>,
    /// The halves of the sealed channel the `hello`s agreed (WASM-003 R24): every later message is one sealed frame.
    sender: cobolt_wire::seal::Sender,
    receiver: cobolt_wire::seal::Receiver,
}

fn authority(uri: &Uri) -> Result<(bool, String, u16), CallError> {
    let tls = match uri.scheme_str() {
        Some("wss") => true,
        Some("ws") => false,
        _ => return Err(CallError::transport(codes::NOT_CONFIGURED, "the backend address must start with wss:// (or ws:// for a loopback development run)")),
    };
    let host = uri.host().ok_or_else(|| CallError::transport(codes::NOT_CONFIGURED, "the backend address has no host"))?.trim_matches(|c| c == '[' || c == ']').to_string();
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    Ok((tls, host, port))
}

async fn tcp_tls(cfg: &ClientConfig, uri: &Uri) -> Result<Box<dyn Io>, CallError> {
    let (tls, host, port) = authority(uri)?;
    if !tls {
        let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().map(|a| a.is_loopback()).unwrap_or(false);
        if !loopback {
            return Err(CallError::transport(codes::NOT_CONFIGURED, "plain ws:// is only allowed to a loopback address; use wss://"));
        }
    }
    let no_conn = |m: String| CallError::transport(codes::NO_CONNECTION, m).may_have_run(false);
    let tcp = tokio::time::timeout(cfg.connect_timeout, tokio::net::TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| no_conn(format!("no answer from {host}:{port} within {} s", cfg.connect_timeout.as_secs())))?
        .map_err(|e| no_conn(format!("cannot reach {host}:{port}: {e}")))?;
    let _ = tcp.set_nodelay(true);
    if tls {
        let connector = crate::tlsutil::connector(cfg.extra_root_pem.as_deref()).map_err(|e| CallError::transport(codes::NOT_CONFIGURED, e))?;
        let s = tokio::time::timeout(cfg.connect_timeout, connector.connect(&host, tcp))
            .await
            .map_err(|_| no_conn("the TLS handshake took too long".to_string()))?
            .map_err(|e| no_conn(format!("TLS to {host}:{port} failed: {e}")))?;
        Ok(Box::new(s))
    } else {
        Ok(Box::new(tcp))
    }
}

async fn next_text(ws: &mut Ws, within: Duration, mut receiver: Option<&mut cobolt_wire::seal::Receiver>) -> Result<String, CallError> {
    loop {
        match tokio::time::timeout(within, ws.next()).await {
            Err(_) => return Err(CallError::transport(codes::TIMEOUT, "the backend did not answer").may_have_run(false)),
            Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => return Err(closed("the backend closed the connection").may_have_run(false)),
            Ok(Some(Ok(Message::Text(t)))) if receiver.is_none() => return Ok(t.as_str().to_string()),
            Ok(Some(Ok(Message::Binary(b)))) => match receiver.as_deref_mut() {
                Some(r) => return r.open(&b).map_err(|e| e.may_have_run(false)),
                None => return Err(closed("the backend sent a frame before the key exchange").may_have_run(false)),
            },
            Ok(Some(Ok(_))) => continue,
        }
    }
}

/// Connect, say `hello`, check the answer, authenticate.
async fn open(cfg: &ClientConfig) -> Result<(Conn, ServerHello), CallError> {
    let uri: Uri = cfg.url.parse().map_err(|_| CallError::transport(codes::NOT_CONFIGURED, "the backend address is not a URL"))?;
    let io = tcp_tls(cfg, &uri).await?;
    let mut req = cfg.url.as_str().into_client_request().map_err(|e| CallError::transport(codes::NOT_CONFIGURED, e.to_string()))?;
    if let Some(o) = &cfg.origin {
        if let Ok(v) = o.parse() {
            req.headers_mut().insert("Origin", v);
        }
    }
    let (mut ws, _) = tokio::time::timeout(cfg.connect_timeout, tokio_tungstenite::client_async(req, io))
        .await
        .map_err(|_| CallError::transport(codes::NO_CONNECTION, "the WebSocket handshake took too long").may_have_run(false))?
        .map_err(|e| CallError::transport(codes::NO_CONNECTION, format!("the backend refused the WebSocket: {e}")).may_have_run(false))?;

    // A key pair and a nonce for this connection, from the operating system (WASM-003 R24, D8).
    let mut key_bytes = [0u8; 32];
    let mut own_nonce = [0u8; cobolt_wire::seal::NONCE_LEN];
    getrandom::fill(&mut key_bytes).map_err(|_| closed("no random source for the key exchange").may_have_run(false))?;
    getrandom::fill(&mut own_nonce).map_err(|_| closed("no random source for the key exchange").may_have_run(false))?;
    let keys = cobolt_wire::seal::KeyPair::from_bytes(key_bytes);
    key_bytes.fill(0);
    let hello = proto::Hello {
        t: "hello".into(),
        protocol: PROTOCOL,
        contract: cfg.contract.clone(),
        client: cfg.client_name.clone(),
        key: cobolt_wire::seal::encode_b64(&keys.public()),
        nonce: cobolt_wire::seal::encode_b64(&own_nonce),
        session: Some(cfg.session.clone()),
    };
    ws.send(Message::text(proto::to_text(&hello))).await.map_err(|e| closed(&e.to_string()).may_have_run(false))?;
    let text = next_text(&mut ws, cfg.connect_timeout, None).await?;
    let server: ServerHello = match proto::parse_server(&text) {
        Ok(ServerFrame::Hello(h)) => h,
        Ok(ServerFrame::Error(e)) => return Err(e.into_error()),
        _ => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the backend's first message was not a hello").may_have_run(false)),
    };
    if server.accepted == Accepted::Refused {
        let code = if PROTOCOL < server.protocol_min {
            codes::PROTOCOL_UNSUPPORTED
        } else if major(&cfg.contract) < major(&server.contract) {
            codes::CLIENT_TOO_OLD
        } else {
            codes::CLIENT_TOO_NEW
        };
        let mut e = CallError::new(ErrorClass::Version, code, server.message.clone()).may_have_run(false);
        e.detail = server.update_to.clone();
        return Err(e);
    }
    // The backend's key and nonce are in its answer; without them the connection is a transport failure (R24).
    let peer = cobolt_wire::seal::decode_b64::<{ cobolt_wire::seal::KEY_LEN }>(&server.key).zip(cobolt_wire::seal::decode_b64::<{ cobolt_wire::seal::NONCE_LEN }>(&server.nonce));
    let Some((peer_key, peer_nonce)) = peer else {
        return Err(closed("the backend's answer carried no usable key").may_have_run(false));
    };
    let channel = cobolt_wire::seal::establish(cobolt_wire::seal::Role::Client, PROTOCOL, &keys, &own_nonce, &peer_key, &peer_nonce).map_err(|e| e.may_have_run(false))?;
    let (mut sender, mut receiver) = channel.split();
    if let Some(src) = &cfg.token {
        let mut token = src.token();
        // A token that has already expired is exchanged for a fresh one, once (WASM-003 R13).
        for attempt in 0..2 {
            let Some(t) = token.take() else { break };
            let frame = sender.seal(&proto::to_text(&proto::Auth { t: "auth".into(), token: t })).map_err(|e| e.may_have_run(false))?;
            ws.send(Message::Binary(frame.into())).await.map_err(|e| closed(&e.to_string()).may_have_run(false))?;
            let text = next_text(&mut ws, cfg.connect_timeout, Some(&mut receiver)).await?;
            match proto::parse_server(&text) {
                Ok(ServerFrame::AuthOk(_)) => break,
                Ok(ServerFrame::Error(e)) => {
                    let e = e.into_error();
                    if attempt == 0 && e.class == ErrorClass::Authentication && e.code == codes::TOKEN_EXPIRED {
                        let src = src.clone();
                        token = tokio::task::spawn_blocking(move || src.refresh()).await.ok().flatten();
                        if token.is_some() {
                            continue;
                        }
                    }
                    return Err(e.may_have_run(false));
                }
                _ => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the backend's answer to auth was not auth-ok").may_have_run(false)),
            }
        }
    }
    let (sink, stream) = ws.split();
    Ok((Conn { sink, stream, sender, receiver }, server))
}

// ── the actor ─────────────────────────────────────────────────────────────────

struct PendingCall {
    program: String,
    args: Vec<(ArgMode, String)>,
    returning: bool,
    key: String,
    safe: bool,
    deadline: Instant,
    notes: std_mpsc::Sender<Note>,
    sent: bool,
    attempts: u32,
    refreshed: bool,
    token: Option<String>,
}

impl PendingCall {
    fn frame(&self, id: u64) -> String {
        let args: Vec<proto::Arg> = self
            .args
            .iter()
            .filter_map(|(m, j)| {
                let json = serde_json::value::RawValue::from_string(j.clone()).ok()?;
                Some(proto::Arg { mode: if *m == ArgMode::Value { proto::Mode::Value } else { proto::Mode::Ref }, json })
            })
            .collect();
        proto::to_text(&proto::Call { t: "call".into(), id, program: self.program.clone(), args, returning: self.returning, key: Some(self.key.clone()), token: self.token.clone(), timeout_ms: None })
    }
}

struct Sub {
    program: String,
    args: Vec<(ArgMode, String)>,
    items: std_mpsc::Sender<StreamItem>,
}

struct Actor {
    cfg: ClientConfig,
    rx: mpsc::UnboundedReceiver<Cmd>,
    conn: Option<Conn>,
    hello: Option<ServerHello>,
    calls: HashMap<u64, PendingCall>,
    rpcs: HashMap<u64, std_mpsc::Sender<Result<Rpc, CallError>>>,
    subs: HashMap<u64, Sub>,
    /// A compatibility notice (older client, newer backend) to hand to the next answer.
    notice: Option<String>,
    /// The same hello as an event for the application: `(state, message, update_to)`, handed to the next answer.
    version: Option<(String, String, String)>,
    /// The last thing the backend said about the connection itself (an oversized frame, a
    /// refused message) and when: if the connection then ends, that is why.
    conn_error: Option<(CallError, Instant)>,
    link: Arc<Link>,
}

/// The last attempt of a cycle failed on the transport (R25).
fn unreachable_error() -> CallError {
    CallError::transport(codes::NO_CONNECTION, "the backend could not be reached").may_have_run(false)
}

async fn read(conn: &mut Option<Conn>) -> Option<Result<Message, tokio_tungstenite::tungstenite::Error>> {
    match conn {
        Some(c) => c.stream.next().await,
        None => std::future::pending().await,
    }
}

impl Actor {
    fn new(cfg: ClientConfig, rx: mpsc::UnboundedReceiver<Cmd>, link: Arc<Link>) -> Self {
        Actor { cfg, rx, conn: None, hello: None, calls: HashMap::new(), rpcs: HashMap::new(), subs: HashMap::new(), notice: None, version: None, conn_error: None, link }
    }

    async fn run(mut self) {
        let mut tick = tokio::time::interval(Duration::from_millis(200));
        loop {
            tokio::select! {
                cmd = self.rx.recv() => match cmd {
                    None => break,
                    Some(c) => self.on_cmd(c).await,
                },
                m = read(&mut self.conn) => match m {
                    Some(Ok(Message::Binary(b))) => {
                        let opened = self.conn.as_mut().map(|c| c.receiver.open(&b));
                        match opened {
                            Some(Ok(text)) => self.on_text(text).await,
                            _ => self.on_disconnect().await,
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => self.on_disconnect().await,
                    Some(Ok(_)) => {}
                },
                _ = tick.tick() => self.on_tick().await,
            }
        }
        if let Some(mut c) = self.conn.take() {
            let _ = c.sink.send(Message::Close(None)).await;
        }
    }

    async fn send(&mut self, text: String) -> bool {
        match self.conn.as_mut() {
            Some(c) => match c.sender.seal(&text) {
                Ok(frame) => c.sink.send(Message::Binary(frame.into())).await.is_ok(),
                Err(_) => false,
            },
            None => false,
        }
    }

    /// Connect if not connected. A first connection that something waits for runs
    /// the retry cycle too (O7); answers how long the client was blocked.
    async fn ensure(&mut self) -> Result<Duration, CallError> {
        if self.conn.is_some() {
            return Ok(Duration::ZERO);
        }
        self.cycle(false).await
    }

    /// The retry policy (R25): attempt *n* is given its window; one that fails
    /// early waits the window out, so the attempts take 10, 20 and 30 s whatever
    /// the failure; one that works ends the cycle at once. The client is blocked
    /// from the break (`blocked_now`) or from the first failure of a first
    /// connection, until the cycle ends; no call's timeout runs meanwhile (D12).
    /// A refusal, a bad token or a bad address will not change by trying again:
    /// it ends the cycle with its own error. Answers how long it was blocked.
    async fn cycle(&mut self, blocked_now: bool) -> Result<Duration, CallError> {
        let mut blocked_at = blocked_now.then(Instant::now);
        if blocked_now {
            self.link.blocked.store(true, Ordering::SeqCst);
        }
        let policy = self.cfg.retry;
        let mut outcome = Err(unreachable_error());
        for n in 1..=policy.attempts {
            let Some(window) = policy.window(n).map(Duration::from_millis) else { break };
            let ends = tokio::time::Instant::now() + window;
            let failed = match tokio::time::timeout(window, open(&self.cfg)).await {
                Ok(Ok((c, h))) => {
                    if h.accepted == Accepted::Warn {
                        self.notice = Some(h.message.clone());
                        self.version = Some(("warn".into(), h.message.clone(), h.update_to.clone().unwrap_or_default()));
                    }
                    self.hello = Some(h);
                    self.conn = Some(c);
                    outcome = Ok(());
                    break;
                }
                Ok(Err(e)) if e.class != ErrorClass::Transport || e.code == codes::NOT_CONFIGURED => {
                    outcome = Err(e);
                    break;
                }
                Ok(Err(e)) => e,
                Err(_) => CallError::transport(codes::TIMEOUT, format!("attempt {n} did not connect within {} ms", window.as_millis())).may_have_run(false),
            };
            tracing::debug!(target: "client", "reconnect attempt {n} of {} failed: {failed}", policy.attempts);
            if blocked_at.is_none() {
                blocked_at = Some(Instant::now());
                self.link.blocked.store(true, Ordering::SeqCst);
            }
            tokio::time::sleep_until(ends).await;
        }
        let blocked = blocked_at.map(|at| at.elapsed()).unwrap_or_default();
        for c in self.calls.values_mut() {
            c.deadline += blocked;
        }
        self.link.blocked.store(false, Ordering::SeqCst);
        let gave_up = matches!(&outcome, Err(e) if e.class == ErrorClass::Transport && e.code == codes::NO_CONNECTION);
        self.link.unreachable.store(gave_up, Ordering::SeqCst);
        if gave_up {
            self.refuse_queued();
        }
        outcome.map(|()| blocked)
    }

    /// What the application asked for while the cycle ran waited in the channel, never sent: at
    /// the give-up it fails `transport 1000` with the rest, instead of starting a cycle of its own
    /// (no fourth attempt on its own; the next call starts a new cycle, O8).
    fn refuse_queued(&mut self) {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::Call { notes, .. } => {
                    let _ = notes.send(Note::Done(Err(unreachable_error())));
                }
                Cmd::Rpc { reply, .. } => {
                    let _ = reply.send(Err(unreachable_error()));
                }
                Cmd::Subscribe { items, .. } => {
                    let _ = items.send(StreamItem::Failed(unreachable_error()));
                }
                Cmd::Hello { reply } => {
                    let _ = reply.send(Err(unreachable_error()));
                }
                Cmd::Cancel { .. } | Cmd::Unsubscribe { .. } | Cmd::Disconnect | Cmd::Bye => {}
            }
        }
    }

    async fn on_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Hello { reply } => {
                let r = self.ensure().await.and_then(|_| self.hello.clone().ok_or_else(|| closed("no hello")));
                let _ = reply.send(r);
            }
            Cmd::Bye => {
                if self.conn.is_some() {
                    self.send(proto::to_text(&proto::Bye { t: "bye".into() })).await;
                }
                if let Some(mut c) = self.conn.take() {
                    let _ = c.sink.send(Message::Close(None)).await;
                }
                self.fail_all(closed("the session was ended by the application").may_have_run(true), false);
            }
            Cmd::Disconnect => {
                if let Some(mut c) = self.conn.take() {
                    let _ = c.sink.send(Message::Close(None)).await;
                }
                self.fail_all(closed("the connection was closed by the application").may_have_run(true), false);
            }
            Cmd::Call { id, program, args, returning, key, safe, deadline, notes } => {
                let mut pc = PendingCall { program, args, returning, key, safe, deadline, notes, sent: false, attempts: 1, refreshed: false, token: None };
                if self.cfg.per_call_token {
                    let src = self.cfg.token.clone();
                    let token = tokio::task::spawn_blocking(move || src.and_then(|s| s.token())).await.ok().flatten();
                    match token {
                        Some(t) => pc.token = Some(t),
                        None => {
                            let e = CallError::new(ErrorClass::Authentication, codes::TOKEN_MISSING, "no one is signed in to make this call as: nothing was sent");
                            let _ = pc.notes.send(Note::Done(Err(e.may_have_run(false))));
                            return;
                        }
                    }
                }
                // The project's limit is known before connecting: an oversized call
                // never opens a connection.
                if let Some(e) = self.oversized(&pc, id, None) {
                    let _ = pc.notes.send(Note::Done(Err(e)));
                    return;
                }
                match self.ensure().await {
                    Ok(blocked) => pc.deadline += blocked,
                    Err(e) => {
                        let _ = pc.notes.send(Note::Done(Err(e)));
                        return;
                    }
                }
                let announced = self.hello.as_ref().map(|h| h.max_frame_bytes).filter(|n| *n > 0);
                if let Some(e) = self.oversized(&pc, id, announced) {
                    let _ = pc.notes.send(Note::Done(Err(e)));
                    return;
                }
                let frame = pc.frame(id);
                if self.send(frame).await {
                    pc.sent = true;
                }
                self.calls.insert(id, pc);
                if !self.calls.get(&id).map(|c| c.sent).unwrap_or(false) {
                    self.on_disconnect().await;
                }
            }
            Cmd::Cancel { id } => {
                if self.calls.contains_key(&id) {
                    self.send(proto::to_text(&proto::Cancel { t: "cancel".into(), id })).await;
                }
            }
            Cmd::Rpc { id, frame, reply } => {
                if let Err(e) = self.ensure().await {
                    let _ = reply.send(Err(e));
                    return;
                }
                if self.send(frame).await {
                    self.rpcs.insert(id, reply);
                } else {
                    let _ = reply.send(Err(closed("the connection was lost before the request was sent").may_have_run(false)));
                    self.on_disconnect().await;
                }
            }
            Cmd::Subscribe { id, program, args, items } => {
                self.subs.insert(id, Sub { program, args, items });
                match self.ensure().await {
                    Ok(_) => {
                        let frame = self.sub_frame(id);
                        if !self.send(frame).await {
                            self.on_disconnect().await;
                        }
                    }
                    Err(e) => {
                        if let Some(s) = self.subs.remove(&id) {
                            let _ = s.items.send(StreamItem::Failed(e));
                        }
                    }
                }
            }
            Cmd::Unsubscribe { id } => {
                if self.subs.remove(&id).is_some() {
                    self.send(proto::to_text(&proto::Unsubscribe { t: "unsub".into(), id })).await;
                }
            }
        }
    }

    /// A call frame larger than `min(the project's limit, announced)` is refused
    /// here, with the class and code the backend gives the same frame
    /// (`limit 7000`), and nothing of it is sent (WASM-005 R11).
    fn oversized(&self, pc: &PendingCall, id: u64, announced: Option<u64>) -> Option<CallError> {
        let limit = match (self.cfg.max_payload, announced) {
            (Some(a), Some(b)) => a.min(b),
            (a, b) => a.or(b)?,
        };
        let size = pc.frame(id).len() as u64;
        (size > limit).then(|| {
            CallError::new(ErrorClass::Limit, codes::FRAME_TOO_LARGE, format!("the call to {} is {size} bytes, larger than the {limit} bytes this application sends", pc.program))
                .may_have_run(false)
        })
    }

    fn sub_frame(&self, id: u64) -> String {
        let s = &self.subs[&id];
        let args: Vec<proto::Arg> = s
            .args
            .iter()
            .filter_map(|(m, j)| Some(proto::Arg { mode: if *m == ArgMode::Value { proto::Mode::Value } else { proto::Mode::Ref }, json: serde_json::value::RawValue::from_string(j.clone()).ok()? }))
            .collect();
        proto::to_text(&proto::Subscribe { t: "sub".into(), id, program: s.program.clone(), args })
    }

    /// Finish every call and request with `e`. `keep_subs` leaves subscriptions alone.
    fn fail_all(&mut self, e: CallError, keep_subs: bool) {
        for (_, c) in self.calls.drain() {
            let _ = c.notes.send(Note::Done(Err(e.clone())));
        }
        for (_, r) in self.rpcs.drain() {
            let _ = r.send(Err(e.clone()));
        }
        if !keep_subs {
            for (_, s) in self.subs.drain() {
                let _ = s.items.send(StreamItem::Failed(e.clone()));
            }
        }
    }

    async fn on_tick(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self.calls.iter().filter(|(_, c)| c.deadline < now).map(|(i, _)| *i).collect();
        for id in late {
            if let Some(c) = self.calls.remove(&id) {
                let _ = c.notes.send(Note::Done(Err(CallError::transport(codes::TIMEOUT, "the call took longer than this application waits").may_have_run(c.sent))));
                self.send(proto::to_text(&proto::Cancel { t: "cancel".into(), id })).await;
            }
        }
    }

    /// The connection ended. The retry policy runs (R25); what was in flight is
    /// decided when it ends: on success a call is repeated once if its program is
    /// declared safe, failed `transport 1001` (it may have run) otherwise, and one
    /// never sent goes out; at the give-up a sent call fails 1001 and an unsent one
    /// 1000. Streams subscribe again.
    async fn on_disconnect(&mut self) {
        self.conn = None;
        // If the backend had just said why it was ending the connection, that is the reason
        // (and a call, refused whole, did not run): it is told now, not after a retry.
        let why = match &self.conn_error {
            Some((e, at)) if at.elapsed() < Duration::from_secs(2) && matches!(e.class, ErrorClass::Limit | ErrorClass::Validation | ErrorClass::Authentication | ErrorClass::Version) => Some(e.clone().may_have_run(false)),
            _ => None,
        };
        if let Some(why) = why {
            let refused: Vec<u64> = self.calls.iter().filter(|(_, c)| c.sent && !(c.safe && c.attempts < 2)).map(|(id, _)| *id).collect();
            for id in refused {
                if let Some(c) = self.calls.remove(&id) {
                    let _ = c.notes.send(Note::Done(Err(why.clone())));
                }
            }
        }
        // A request of an upload or a download has its own resume loop, which goes through this
        // connection and so through the policy.
        for (_, r) in self.rpcs.drain() {
            let _ = r.send(Err(closed("the connection was lost during the request").may_have_run(true)));
        }
        if let Err(e) = self.cycle(true).await {
            let gave_up = e.class == ErrorClass::Transport && e.code == codes::NO_CONNECTION;
            for (_, c) in self.calls.drain() {
                let err = if gave_up && c.sent { closed("the backend could not be reached").may_have_run(true) } else { e.clone() };
                let _ = c.notes.send(Note::Done(Err(err)));
            }
            for (_, s) in self.subs.drain() {
                let _ = s.items.send(StreamItem::Failed(e.clone()));
            }
            return;
        }
        let ids: Vec<u64> = self.calls.keys().copied().collect();
        for id in ids {
            let Some(c) = self.calls.get_mut(&id) else { continue };
            if c.sent && !(c.safe && c.attempts < 2) {
                if let Some(c) = self.calls.remove(&id) {
                    let _ = c.notes.send(Note::Done(Err(closed("the connection was lost during the call").may_have_run(true))));
                }
                continue;
            }
            if c.sent {
                c.attempts += 1;
            }
            let was_sent = c.sent;
            let frame = c.frame(id);
            if self.send(frame).await {
                if let Some(c) = self.calls.get_mut(&id) {
                    c.sent = true;
                }
            } else if let Some(c) = self.calls.remove(&id) {
                let _ = c.notes.send(Note::Done(Err(closed("the connection was lost again").may_have_run(was_sent))));
            }
        }
        let subs: Vec<u64> = self.subs.keys().copied().collect();
        for id in subs {
            let frame = self.sub_frame(id);
            self.send(frame).await;
            if let Some(s) = self.subs.get(&id) {
                let _ = s.items.send(StreamItem::Restarted);
            }
        }
    }

    async fn on_text(&mut self, text: String) {
        let frame = match proto::parse_server(&text) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!(target: "client", "unreadable frame from the backend: {e}");
                return;
            }
        };
        match frame {
            ServerFrame::Reply(r) => {
                if let Some(c) = self.calls.remove(&r.id) {
                    if let Some((s, m, u)) = self.version.take() {
                        let _ = c.notes.send(Note::Version(s, m, u));
                    }
                    let mut warnings = r.warnings;
                    if let Some(n) = self.notice.take() {
                        warnings.insert(0, n);
                    }
                    let reply = CallReply {
                        args: r.args.into_iter().map(|a| a.map(|v| v.get().to_string())).collect(),
                        returning: r.returning.map(|v| v.get().to_string()),
                        warnings,
                    };
                    let _ = c.notes.send(Note::Done(Ok(reply)));
                }
            }
            ServerFrame::Error(e) => {
                let id = e.id;
                let err = e.into_error();
                match id {
                    Some(id) => self.on_error(id, err).await,
                    None => {
                        tracing::warn!(target: "client", "the backend reports: {} ({})", err.message, err.code);
                        self.conn_error = Some((err, Instant::now()));
                    }
                }
            }
            ServerFrame::Progress(p) => {
                if let Some(c) = self.calls.get(&p.id) {
                    let _ = c.notes.send(Note::Progress(p.percent, p.message));
                }
            }
            ServerFrame::Event(ev) => {
                if let Some(s) = self.subs.get(&ev.sub) {
                    let _ = s.items.send(StreamItem::Event { seq: ev.seq, json: ev.data.get().to_string() });
                }
            }
            ServerFrame::SubEnd(e) => {
                if let Some(s) = self.subs.remove(&e.sub) {
                    let _ = s.items.send(StreamItem::Ended);
                }
            }
            ServerFrame::PutReady(p) => self.rpc_done(p.id, Rpc::PutReady(p)),
            ServerFrame::PutDone(p) => self.rpc_done(p.id, Rpc::PutDone(p)),
            ServerFrame::FileUrl(p) => self.rpc_done(p.id, Rpc::FileUrl(p)),
            ServerFrame::Hello(_) | ServerFrame::AuthOk(_) | ServerFrame::Subscribed(_) | ServerFrame::Unsubscribed(_) => {}
        }
    }

    fn rpc_done(&mut self, id: u64, r: Rpc) {
        if let Some(tx) = self.rpcs.remove(&id) {
            let _ = tx.send(Ok(r));
        }
    }

    async fn on_error(&mut self, id: u64, err: CallError) {
        if let Some(tx) = self.rpcs.remove(&id) {
            let _ = tx.send(Err(err));
            return;
        }
        if let Some(s) = self.subs.remove(&id) {
            let _ = s.items.send(StreamItem::Failed(err));
            return;
        }
        let Some(mut c) = self.calls.remove(&id) else { return };
        // R13: an expired token is refreshed and the call repeated once.
        let expired = err.class == ErrorClass::Authentication && (err.code == codes::TOKEN_EXPIRED || err.code == codes::TOKEN_MISSING);
        if expired && !c.refreshed {
            if let Some(src) = self.cfg.token.clone() {
                let fresh = tokio::task::spawn_blocking(move || src.refresh()).await.ok().flatten();
                if let Some(t) = fresh {
                    c.refreshed = true;
                    c.token = Some(t.clone());
                    // The connection's own token moves on too, for the calls after this one.
                    self.send(proto::to_text(&proto::Auth { t: "auth".into(), token: t })).await;
                    let frame = c.frame(id);
                    self.calls.insert(id, c);
                    if !self.send(frame).await {
                        self.on_disconnect().await;
                    }
                    return;
                }
            }
        }
        let _ = c.notes.send(Note::Done(Err(err)));
    }
}

/// The major number of `major.minor.patch`, or `None` when it is not one.
fn major(version: &str) -> Option<u64> {
    version.split('.').next().and_then(|m| m.parse().ok())
}

// ── an HTTPS GET with a range, for downloads ──────────────────────────────────

/// Fetch `path` from the backend's own listener starting at byte `from`,
/// appending to `part`. Returns the number of bytes written.
async fn http_get_range(cfg: &ClientConfig, uri: &Uri, path: &str, from: u64, part: &std::path::Path) -> Result<u64, CallError> {
    let (tls, host, port) = authority(uri)?;
    let mut io = tcp_tls_plain(cfg, tls, &host, port).await?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes={from}-\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    io.write_all(req.as_bytes()).await.map_err(|e| closed(&e.to_string()).may_have_run(true))?;
    // The head, up to the blank line.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 * 1024 {
            return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, "the download answer has no end to its head"));
        }
        let n = io.read(&mut byte).await.map_err(|e| closed(&e.to_string()).may_have_run(true))?;
        if n == 0 {
            return Err(closed("the download was cut off").may_have_run(true));
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let status: u16 = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    match status {
        200 if from == 0 => {}
        206 => {}
        404 => return Err(CallError::new(ErrorClass::NotFound, codes::UNKNOWN_PROGRAM, "the download address has expired or is not valid")),
        other => return Err(CallError::new(ErrorClass::Server, codes::INTERNAL, format!("the download answered {other}"))),
    }
    let mut file = tokio::fs::OpenOptions::new().create(true).append(true).open(part).await.map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, e.to_string()))?;
    let mut written = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match io.read(&mut buf).await {
            Ok(n) => n,
            Err(_) => return Err(closed("the download was cut off").may_have_run(true)),
        };
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).await.map_err(|e| CallError::new(ErrorClass::Server, codes::INTERNAL, e.to_string()))?;
        written += n as u64;
    }
    file.flush().await.ok();
    Ok(written)
}

async fn tcp_tls_plain(cfg: &ClientConfig, tls: bool, host: &str, port: u16) -> Result<Box<dyn Io>, CallError> {
    let uri: Uri = format!("{}://{host}:{port}/", if tls { "wss" } else { "ws" }).parse().map_err(|_| CallError::transport(codes::NOT_CONFIGURED, "bad address"))?;
    tcp_tls(cfg, &uri).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_wire::call::ArgPayload;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |name| map.get(name).cloned()
    }

    /// A loopback address nothing listens on: reaching it fails `transport 1000`,
    /// so a `limit 7000` answer proves the client never tried.
    const NOBODY: &str = "ws://127.0.0.1:1/ws";

    /// WASM-005 R11: the project's wait and payload limit reach the client.
    #[test]
    fn the_projects_call_timeout_and_payload_limit_reach_the_client_config() {
        let cfg = config_from_vars(vars(&[
            ("COBOLT_BACKEND_URL", NOBODY),
            ("COBOLT_BACKEND_CALL_TIMEOUT_MS", "15000"),
            ("COBOLT_BACKEND_MAX_PAYLOAD_BYTES", "524288"),
        ]))
        .expect("a URL configures the client");
        assert_eq!(cfg.call_timeout, Duration::from_millis(15_000));
        assert_eq!(cfg.max_payload, Some(524_288));

        let plain = config_from_vars(vars(&[("COBOLT_BACKEND_URL", NOBODY)])).unwrap();
        assert_eq!(plain.call_timeout, Duration::from_secs(60), "the default wait is unchanged");
        assert_eq!(plain.max_payload, None, "without the setting only the backend's limit applies");

        let junk = config_from_vars(vars(&[("COBOLT_BACKEND_URL", NOBODY), ("COBOLT_BACKEND_CALL_TIMEOUT_MS", "soon"), ("COBOLT_BACKEND_MAX_PAYLOAD_BYTES", "0")])).unwrap();
        assert_eq!((junk.call_timeout, junk.max_payload), (Duration::from_secs(60), None), "a value that is not a positive number is ignored");

        assert!(config_from_vars(vars(&[("COBOLT_BACKEND_CALL_TIMEOUT_MS", "15000")])).is_none(), "no URL, no client");
        println!("client limits: set 15000 ms / 524288 B reach ClientConfig; defaults 60 s / backend's; junk ignored");
    }

    fn big_call(len: usize) -> CallRequest {
        CallRequest {
            program: "GET-CUSTOMER".into(),
            args: vec![ArgPayload { mode: ArgMode::Reference, json: format!("{{\"CUST-NAME\":\"{}\"}}", "x".repeat(len)) }],
            wants_returning: false,
            idempotency_key: None,
        }
    }

    /// WASM-005 R11: a call larger than the project's limit fails as a limit,
    /// before the client connects; one within it goes on to the connection.
    #[test]
    fn an_over_limit_call_fails_before_anything_is_sent() {
        let mut cfg = ClientConfig::new(NOBODY, "1.0.0");
        cfg.max_payload = Some(256);
        cfg.connect_timeout = Duration::from_millis(300);
        cfg.retry = cobolt_wire::retry::Policy { first_ms: 100, step_ms: 100, attempts: 3 };
        let mut client = WsClient::new(cfg);
        let e = client.call(&big_call(1000)).unwrap_err();
        assert_eq!((e.class, e.code), (ErrorClass::Limit, codes::FRAME_TOO_LARGE), "{e}");
        assert_eq!(e.may_have_run, Some(false), "nothing was sent");
        assert!(e.message.contains("256"), "the message names the limit: {e}");
        let small = client.call(&big_call(10)).unwrap_err();
        assert_eq!(small.class, ErrorClass::Transport, "within the limit the call reaches the (absent) backend: {small}");
        println!("over-limit call: {e}; within the limit: {small}");
    }

    /// … and the program's `ON EXCEPTION` runs with the class readable.
    #[cfg(feature = "loader")]
    #[test]
    fn an_over_limit_call_runs_on_exception() {
        let src = "\
       IDENTIFICATION DIVISION.
       PROGRAM-ID. CALLER.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 CUSTOMER.
          05 CUST-NAME  PIC X(900).
       01 CLASS-NAME PIC X(16).
       01 ERR-CODE   PIC 9(5).
       01 ERR-TEXT   PIC X(80).
       PROCEDURE DIVISION.
       MAIN-PARA.
           MOVE ALL \"x\" TO CUST-NAME
           CALL \"GET-CUSTOMER\" WITH WEBSOCKET LINKAGE USING CUSTOMER
               ON EXCEPTION
                   COBOL::\"WS-LAST-ERROR\" ( CLASS-NAME ERR-CODE ERR-TEXT )
                   DISPLAY \"CLASS=[\" CLASS-NAME \"]\"
                   DISPLAY \"CODE=[\" ERR-CODE \"]\"
               NOT ON EXCEPTION
                   DISPLAY \"OK\"
           END-CALL
           STOP RUN.
";
        let parsed = cobolt_parser::parse(cobolt_lexer::tokenize(src, cobolt_lexer::SourceFormat::Free));
        let program = parsed.program.expect("the caller parses");
        let (_event_tx, event_rx) = std_mpsc::channel();
        let (state_tx, _state_rx) = std_mpsc::channel();
        let (display_tx, display_rx) = std_mpsc::channel();
        let mut interp = cobolt_runtime::Interpreter::new_with_channels(program, event_rx, state_tx, display_tx);
        let mut cfg = ClientConfig::new(NOBODY, "1.0.0");
        cfg.max_payload = Some(512);
        interp.set_remote_transport(Box::new(WsClient::new(cfg)));
        interp.run().expect("ON EXCEPTION handles the failure");
        let shown: Vec<String> = display_rx.try_iter().map(|s: String| s.trim_end().to_owned()).collect();
        assert!(shown.iter().any(|l| l.starts_with("CLASS=[LIMIT ")), "{shown:?}");
        assert!(shown.iter().any(|l| l == "CODE=[07000]"), "{shown:?}");
        assert!(!shown.iter().any(|l| l == "OK"), "{shown:?}");
        println!("over-limit call in COBOL: {shown:?}");
    }
}
