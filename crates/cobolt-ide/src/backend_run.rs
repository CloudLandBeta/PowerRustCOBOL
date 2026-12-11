// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The project's backend started from the IDE (WASM-003 R20, AC9; T10).
//!
//! The IDE runs `rcrun backend run <project>` as a child process — the
//! operator's decision of 2026-10-23 — so what runs is exactly the standalone
//! development server, and the IDE links no server, socket, TLS or token code.
//! Its standard output and standard error (the address, the development token,
//! one JSON log line per record) are read on two threads and handed to the
//! Output panel; Stop, a second Start and the IDE's exit kill the child.
//!
//! The development token is kept here and never handed on as a line: the
//! Output panel shows [`TOKEN_SHOWN`] where it was printed, and the Preview
//! puts [`BackendRun::token`] into the `config.json` it serves (WASM-008 R6).
//!
//! The child also relays the Visual Insight Studio's calls (spec 117 T35,
//! `--relay`): a request is one JSON line on its standard input, its answer a
//! [`RELAY_REPLY`] line on its standard output, routed here to the caller that
//! waits for it and never shown. The child makes the call through its own
//! endpoint, signed with its own secret, so the IDE still holds no token for it.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What `rcrun backend run` prints first, then the address.
const LISTENING: &str = "backend listening on ";

/// What `rcrun backend run` prints the line before the token
/// (`crates/cobolt-cli/src/main.rs`).
const TOKEN_FOLLOWS: &str = "development token";

/// What the Output panel shows in place of the token.
pub const TOKEN_SHOWN: &str = "<development token>";

/// What starts the child's answer to a relayed call (`cobolt_server::dev::RELAY_REPLY`, which the IDE does not link).
const RELAY_REPLY: &str = "relay-reply ";

/// The callers waiting for a relayed call's answer, by request id.
type Waiting = Arc<Mutex<HashMap<u64, Sender<Result<String, String>>>>>;

/// The way to the running child's relay (spec 117 T35): clone it to the threads that call.
#[derive(Clone)]
pub struct Relay {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    waiting: Waiting,
    next: Arc<AtomicU64>,
}

/// Why a relayed call has no answer; the caller words it for the developer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayError {
    /// The child ended, or was stopped, before it answered.
    Stopped,
    /// No answer in the time given.
    TimedOut,
    /// The call was made and failed, or was refused, with the Backend's own reason.
    Failed(String),
}

impl Relay {
    /// Ask the child to call with `frame` (a remote-call frame's JSON text) as an identity with `claims`, and wait for the
    /// `RETURNING` group's JSON text.
    pub fn call(&self, claims: &BTreeMap<String, String>, frame: &str, timeout: Duration) -> Result<String, RelayError> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        let line = serde_json::json!({ "id": id, "claims": claims, "frame": frame }).to_string();
        let written = {
            let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
            stdin.as_mut().is_some_and(|w| writeln!(w, "{line}").and_then(|_| w.flush()).is_ok())
        };
        if !written {
            self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Err(RelayError::Stopped);
        }
        let answer = rx.recv_timeout(timeout);
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        match answer {
            Ok(Ok(returning)) => Ok(returning),
            Ok(Err(why)) => Err(RelayError::Failed(why)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(RelayError::TimedOut),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(RelayError::Stopped),
        }
    }
}

/// A [`RELAY_REPLY`] line handed to the caller waiting for it.
fn route_reply(json: &str, waiting: &Waiting) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let Some(id) = v["id"].as_u64() else { return };
    let Some(tx) = waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) else { return };
    let answer = match (v["returning"].as_str(), v["error"].as_str()) {
        (Some(returning), _) => Ok(returning.to_owned()),
        (None, Some(error)) => Err(error.to_owned()),
        (None, None) => Err("the Backend's relay answered nothing".to_owned()),
    };
    let _ = tx.send(answer);
}

/// Something the running backend did since the last [`BackendRun::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendEvent {
    /// A line the child printed, as printed.
    Line(String),
    /// It listens on this address (`ws://127.0.0.1:PORT/ws`).
    Listening(String),
    /// It ended by itself, with this exit code (`None`: killed by a signal).
    Exited(Option<i32>),
}

pub struct BackendRun {
    /// The project folder the backend was started for.
    pub project_dir: PathBuf,
    /// The page origin it was started to accept (`--page-origin`), when the Preview told it one (WASM-013 R12).
    pub page_origin: Option<String>,
    child: Child,
    lines: Receiver<String>,
    relay: Relay,
    reading: Reading,
    exit_status: Option<ExitStatus>,
}

/// What the lines said so far: the address and the token.
#[derive(Debug, Default)]
struct Reading {
    url: Option<String>,
    token: Option<String>,
    token_next: bool,
}

impl Reading {
    /// The event for one printed line; the token's line is kept, and shown as [`TOKEN_SHOWN`].
    fn take(&mut self, line: String) -> BackendEvent {
        if self.token_next {
            self.token_next = false;
            let token = line.trim();
            if !token.is_empty() && !token.contains(' ') {
                self.token = Some(token.to_owned());
                return BackendEvent::Line(TOKEN_SHOWN.to_owned());
            }
        }
        if self.url.is_none() {
            if let Some(url) = line.strip_prefix(LISTENING) {
                self.url = Some(url.trim().to_string());
                return BackendEvent::Listening(url.trim().to_string());
            }
        }
        if self.token.is_none() && line.starts_with(TOKEN_FOLLOWS) {
            self.token_next = true;
        }
        BackendEvent::Line(line)
    }
}

/// The `rcrun` to run: beside the IDE's executable, else the one on `PATH`.
pub fn rcrun() -> PathBuf {
    crate::project_model::find_cobolt_binary().unwrap_or_else(|| PathBuf::from(format!("rcrun{}", std::env::consts::EXE_SUFFIX)))
}

fn forward(from: impl Read + Send + 'static, to: Sender<String>, waiting: Option<Waiting>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines() {
            let Ok(line) = line else { break };
            if let (Some(waiting), Some(reply)) = (&waiting, line.strip_prefix(RELAY_REPLY)) {
                route_reply(reply, waiting);
                continue;
            }
            if to.send(line).is_err() {
                break;
            }
        }
        // The child's output ended: whoever still waits for an answer will get none.
        if let Some(waiting) = waiting {
            waiting.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    });
}

impl BackendRun {
    /// Start `<rcrun> backend run <project_dir>` (the Run menu's Start Backend:
    /// where `backend/backend.toml` says).
    pub fn spawn(rcrun: &Path, project_dir: &Path) -> std::io::Result<Self> {
        Self::spawn_with(rcrun, project_dir, None, None)
    }

    /// The same, with `--listen <listen>` when given (the Preview's start,
    /// `cobolt_project_tools::web::devbackend::plan`).
    pub fn spawn_with(rcrun: &Path, project_dir: &Path, listen: Option<&str>, page_origin: Option<&str>) -> std::io::Result<Self> {
        let mut command = Command::new(rcrun);
        command.arg("backend").arg("run").arg(project_dir).arg("--relay");
        if let Some(listen) = listen {
            command.arg("--listen").arg(listen);
        }
        if let Some(origin) = page_origin {
            command.arg("--page-origin").arg(origin);
        }
        // The SQL connections' credentials the IDE keeps in its vault, as the
        // `<APP>_SQL_<NAME>_*` variables the Backend's catalog reads — what a
        // program the IDE runs in-process is handed (spec 087 R33). Only this
        // child sees them; they are never written or printed.
        command.envs(crate::runner::project_sql_credentials_for(project_dir));
        let mut child = command
            .current_dir(project_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (tx, lines) = channel();
        let waiting: Waiting = Arc::default();
        if let Some(out) = child.stdout.take() {
            forward(out, tx.clone(), Some(waiting.clone()));
        }
        if let Some(err) = child.stderr.take() {
            forward(err, tx, None);
        }
        let relay = Relay { stdin: Arc::new(Mutex::new(child.stdin.take())), waiting, next: Arc::new(AtomicU64::new(1)) };
        Ok(BackendRun { project_dir: project_dir.to_path_buf(), page_origin: page_origin.map(str::to_owned), child, lines, relay, reading: Reading::default(), exit_status: None })
    }

    /// The operating-system process id of the child.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The address, once the child has printed it.
    pub fn url(&self) -> Option<&str> {
        self.reading.url.as_deref()
    }

    /// The development token, once the child has printed it (for this run only).
    pub fn token(&self) -> Option<&str> {
        self.reading.token.as_deref()
    }

    pub fn is_running(&self) -> bool {
        self.exit_status.is_none()
    }

    /// The way to this run's relay, for the Visual Insight Studio's calls (spec 117 T35).
    pub fn relay(&self) -> Relay {
        self.relay.clone()
    }

    /// The lines printed since the last call, the address when it appears,
    /// and the exit when the child ended by itself (after its last lines).
    pub fn poll(&mut self) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        while let Ok(line) = self.lines.try_recv() {
            events.push(self.reading.take(line));
        }
        if self.exit_status.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.exit_status = Some(status);
                // What it printed while dying: the reader threads end at EOF.
                while let Ok(line) = self.lines.recv_timeout(std::time::Duration::from_millis(200)) {
                    events.push(self.reading.take(line));
                }
                events.push(BackendEvent::Exited(status.code()));
            }
        }
        events
    }

    /// Kill the child and wait for it (the Stop action).
    pub fn stop(&mut self) {
        // No more requests; a caller still waiting hears that the run stopped once the output ends.
        self.relay.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            if let Ok(status) = self.child.wait() {
                self.exit_status = Some(status);
            }
        }
    }
}

impl Drop for BackendRun {
    fn drop(&mut self) {
        // Never leave a backend listening after the IDE exits.
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant};

    /// `target/<profile>/rcrun`, beside the `deps/` folder this test runs from.
    /// `cargo test -p cobolt-ide --bin cobolt-ide` does not build it.
    fn built_rcrun() -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let profile = exe.parent().and_then(|d| d.parent()).unwrap();
        let rcrun = profile.join(format!("rcrun{}", std::env::consts::EXE_SUFFIX));
        assert!(rcrun.exists(), "{} is missing: run `cargo build -p cobolt-cli --bin rcrun` first", rcrun.display());
        rcrun
    }

    fn get_health(port: u16) -> std::io::Result<String> {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(s, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut raw = String::new();
        let _ = s.read_to_string(&mut raw);
        Ok(raw)
    }

    /// AC9, the IDE half: Start runs the project's backend, its address and log
    /// reach the IDE, `/health` answers; Stop ends the process and frees the port.
    #[test]
    fn the_ide_starts_the_backend_reads_its_log_and_stops_it() {
        let rcrun = built_rcrun();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Shop");
        use cobolt_project_tools::create::{create_project_with, CreateRequest, BACKEND_CONFIG};
        create_project_with(&dir, &CreateRequest::new("Shop").template("web")).expect("a Web project");
        // The scaffold listens on a fixed loopback port; a free one keeps the test
        // from colliding with a backend the developer is running.
        std::fs::write(dir.join(BACKEND_CONFIG), "[server]\nlisten = \"127.0.0.1:0\"\n").unwrap();

        let started = Instant::now();
        let mut run = BackendRun::spawn(&rcrun, &dir).expect("rcrun starts");
        let mut log = Vec::new();
        while run.url().is_none() && started.elapsed() < Duration::from_secs(60) {
            log.extend(run.poll());
            std::thread::sleep(Duration::from_millis(20));
        }
        let url = run.url().map(str::to_owned).unwrap_or_else(|| panic!("no address after 60 s: {log:?}"));
        println!("listening line after {} ms: {url}", started.elapsed().as_millis());
        assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
        let port: u16 = url["ws://127.0.0.1:".len()..].split('/').next().unwrap().parse().unwrap();

        let health = get_health(port).unwrap();
        assert!(health.starts_with("HTTP/1.1 200"), "{health}");
        println!("GET /health: {}", health.lines().next().unwrap_or_default());

        // The server's own log record of its start arrives as a line, live.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !log.iter().any(|e| matches!(e, BackendEvent::Line(l) if l.contains("\"event\":\"start\""))) && Instant::now() < deadline {
            log.extend(run.poll());
            std::thread::sleep(Duration::from_millis(20));
        }
        let lines: Vec<&String> = log.iter().filter_map(|e| if let BackendEvent::Line(l) = e { Some(l) } else { None }).collect();
        println!("captured {} line(s):", lines.len());
        for l in &lines {
            println!("  {l}");
        }
        assert!(lines.iter().any(|l| l.contains("\"event\":\"start\"")), "the start record: {lines:?}");
        // WASM-008 R6: the token is kept, and no line carries it.
        let token = run.token().map(str::to_owned).expect("the development token");
        assert_eq!(token.split('.').count(), 3, "a JWT");
        assert!(lines.iter().all(|l| !l.contains(&token)), "the token reached a line");
        assert!(lines.iter().any(|l| *l == TOKEN_SHOWN), "{lines:?}");

        let stopping = Instant::now();
        run.stop();
        assert!(!run.is_running());
        println!("stopped in {} ms", stopping.elapsed().as_millis());
        let pid = run.child.id();
        drop(run);
        // The port is free again: nothing answers, and it can be bound.
        let mut freed = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                freed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(freed, "port {port} still taken");
        assert!(get_health(port).is_err(), "nothing answers on {port} after Stop");
        println!("process {pid} gone, port {port} free after {} ms", stopping.elapsed().as_millis());
    }

    /// Spec 117 T35: Visual Insight Studio's calls, relayed by the run the IDE started. On a copy of the example, the
    /// developer's claims see every row and one region's see fewer; the Backend's refusal comes back as its reason; the
    /// replies never reach the Output panel; after Stop a call hears that the run stopped.
    #[test]
    fn the_run_relays_the_studios_calls_as_a_simulated_identity() {
        use cobolt_insight::cross::Filters;
        use cobolt_insight::fields::Catalog;
        use cobolt_insight::model::{DataSource, Insight, SemanticModel};
        use cobolt_insight::player::{call_frame, Answered, PlayerDoc};
        fn copy(src: &Path, dst: &Path) {
            std::fs::create_dir_all(dst).unwrap();
            for e in std::fs::read_dir(src).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if ["bin", "debug", "temp", "dist", "versions", "Knowledge Base"].contains(&name.as_str()) || name.ends_with(".lck") {
                    continue;
                }
                if e.path().is_dir() {
                    copy(&e.path(), &dst.join(&name));
                } else {
                    std::fs::copy(e.path(), dst.join(&name)).unwrap();
                }
            }
        }
        let rcrun = built_rcrun();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("PowerInsights");
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights"), &dir);
        std::fs::write(dir.join("backend/backend.toml"), "[server]\nlisten = \"127.0.0.1:0\"\n").unwrap();

        let mut run = BackendRun::spawn(&rcrun, &dir).expect("rcrun starts");
        let started = Instant::now();
        let mut log = Vec::new();
        while run.url().is_none() && started.elapsed() < Duration::from_secs(60) {
            log.extend(run.poll());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(run.url().is_some(), "no address after 60 s: {log:?}");

        let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
        let insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
        let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
        let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
        let doc = PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap();
        let page = &doc.insight.pages[0];
        let kpi = page.visuals.iter().find(|v| v.id == "v-kpi-rev").unwrap();
        let frame = call_frame(&doc.query_record(page, kpi, "draft", &doc.statement(page, kpi, &Filters::default()).unwrap().sent.to_string()));

        let relay = run.relay();
        let as_ = |regions: &str| BTreeMap::from([("regions".to_string(), regions.to_string())]);
        let answer = |r: Result<String, RelayError>| Answered::read(&serde_json::from_str(&r.unwrap()).unwrap()).unwrap();
        let everyone = answer(relay.call(&as_("*"), &frame, Duration::from_secs(60)));
        assert_eq!((everyone.status.as_str(), everyone.rows[0][0].as_f64()), ("00", Some(72225.0)), "{}", everyone.message);
        let north = answer(relay.call(&as_("North"), &frame, Duration::from_secs(60)));
        assert!(north.rows[0][0].as_f64().unwrap() < 72225.0, "{:?}", north.rows);
        let refused = relay.call(&BTreeMap::from([("sub".to_string(), "someone".to_string())]), &frame, Duration::from_secs(60));
        assert!(matches!(&refused, Err(RelayError::Failed(why)) if why.contains("sub")), "{refused:?}");

        std::thread::sleep(Duration::from_millis(200));
        log.extend(run.poll());
        assert!(log.iter().all(|e| !matches!(e, BackendEvent::Line(l) if l.starts_with(RELAY_REPLY) || l.contains("IA-STATUS"))), "no reply in the Output panel");
        assert!(log.iter().any(|e| matches!(e, BackendEvent::Line(l) if l.contains("\"event\":\"call\"") && l.contains("INSIGHT-SERVICE"))), "the calls are logged as calls: {log:?}");

        run.stop();
        assert_eq!(relay.call(&as_("*"), &frame, Duration::from_secs(5)), Err(RelayError::Stopped));
    }

    /// The token line is kept and shown masked; a token-shaped line elsewhere is left alone.
    #[test]
    fn the_token_is_kept_and_never_handed_on_as_a_line_008() {
        let mut r = Reading::default();
        let printed = [
            "backend listening on ws://127.0.0.1:47011/ws",
            "development token (valid for this run only; HS256, roles user and admin):",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJkZXYifQ.c2ln",
            "Press Ctrl-C to stop.",
        ];
        let events: Vec<BackendEvent> = printed.iter().map(|l| r.take(l.to_string())).collect();
        assert_eq!(events[0], BackendEvent::Listening("ws://127.0.0.1:47011/ws".into()));
        assert_eq!(events[2], BackendEvent::Line(TOKEN_SHOWN.into()));
        assert_eq!(events[3], BackendEvent::Line("Press Ctrl-C to stop.".into()));
        assert_eq!(r.token.as_deref(), Some(printed[2]));
        assert!(events.iter().all(|e| !matches!(e, BackendEvent::Line(l) if l.contains(printed[2]))));
        for e in &events {
            println!("{e:?}");
        }
    }

    /// A start that cannot run (no backend in the folder) ends by itself, and
    /// says why on the way out.
    #[test]
    fn a_folder_without_a_backend_exits_and_says_why() {
        let rcrun = built_rcrun();
        let root = tempfile::tempdir().unwrap();
        let mut run = BackendRun::spawn(&rcrun, root.path()).expect("rcrun starts");
        let mut log = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        while run.is_running() && Instant::now() < deadline {
            log.extend(run.poll());
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("{log:?}");
        assert!(log.contains(&BackendEvent::Exited(Some(1))), "{log:?}");
        assert!(log.iter().any(|e| matches!(e, BackendEvent::Line(l) if l.contains("exports.toml"))), "{log:?}");
    }
}
