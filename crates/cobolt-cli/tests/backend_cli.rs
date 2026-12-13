// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `rcrun backend` (WASM-003 R20, WASM-014 R5): the developer's loop for a
//! backend, driven through the real binary - describe, check, release, a break
//! caught, and the development server answering.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXPORTS: &str = "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"PING\"\npublic = true\n";

fn ping(member: &str) -> String {
    format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. PING.\nDATA DIVISION.\nLINKAGE SECTION.\n01 LK-PONG.\n    05 {member} PIC X(4).\nPROCEDURE DIVISION RETURNING LK-PONG.\nMAIN.\n    MOVE \"pong\" TO {member}\n    GOBACK.\n"
    )
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-cli-backend-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("backend").join("src")).unwrap();
    std::fs::write(dir.join("backend").join("exports.toml"), EXPORTS).unwrap();
    std::fs::write(dir.join("backend").join("src").join("ping.cbl"), ping("REPLY")).unwrap();
    dir
}

fn rcrun(args: &[&str], dir: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun")).arg("backend").args(args).arg(dir).output().expect("rcrun runs");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn describe_check_and_release_guard_the_contract() {
    let dir = project("loop");

    let (code, out, _) = rcrun(&["describe"], &dir);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"PING\"") && out.contains("\"REPLY\""), "{out}");
    let written = dir.join("backend").join("contract").join("interface.json");
    assert!(written.is_file(), "describe writes interface.json, which the frontend's Check reads");

    let (code, out, _) = rcrun(&["check"], &dir);
    assert_eq!(code, 0);
    assert!(out.contains("contract 1.0.0") && out.contains("no released contract") && out.contains("ok"), "{out}");

    let (code, out, _) = rcrun(&["release"], &dir);
    assert_eq!(code, 0, "{out}");
    let released = dir.join("backend").join("contract").join("released").join("1.0.0.json");
    assert!(released.is_file());
    assert_eq!(rcrun(&["release"], &dir).0, 0, "releasing the same interface again changes nothing");

    // A change that breaks the released contract: the answer loses REPLY.
    std::fs::write(dir.join("backend").join("src").join("ping.cbl"), ping("ANSWER")).unwrap();
    let (code, _, err) = rcrun(&["check"], &dir);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("breaking") && err.contains("REPLY") && err.contains("RETURNING"), "{err}");
    let (code, _, err) = rcrun(&["release"], &dir);
    assert_eq!(code, 1);
    assert!(err.contains("released already with a different interface"), "{err}");

    // Raising the major version is the deliberate way through.
    std::fs::write(dir.join("backend").join("exports.toml"), EXPORTS.replace("1.0.0", "2.0.0")).unwrap();
    let (code, out, err) = rcrun(&["check"], &dir);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("allowed by the new major version"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_without_a_backend_and_an_unknown_verb_are_told_so() {
    let dir = std::env::temp_dir().join(format!("prc-cli-backend-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (code, _, err) = rcrun(&["check"], &dir);
    assert_eq!(code, 1);
    assert!(err.contains("exports.toml"), "{err}");
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun")).args(["backend", "frobnicate"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_development_server_prints_its_address_and_a_token_and_answers_its_health_probe() {
    let dir = project("run");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["backend", "run"])
        .arg(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut url = String::new();
    let mut token = String::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        match lines.next() {
            Some(Ok(l)) if l.starts_with("backend listening on ") => url = l["backend listening on ".len()..].to_string(),
            Some(Ok(l)) if l.starts_with("development token") => {
                token = lines.next().and_then(|t| t.ok()).unwrap_or_default();
                break;
            }
            Some(_) => {}
            None => break,
        }
    }
    assert!(url.starts_with("ws://127.0.0.1:"), "a development run listens on loopback, plain: {url}");
    assert_eq!(token.split('.').count(), 3, "a JSON Web Token: {token}");
    let port: u16 = url["ws://127.0.0.1:".len()..].split('/').next().unwrap().parse().unwrap();

    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
    assert!(raw.contains("\"status\":\"ok\"") && raw.contains("\"contract\":\"1.0.0\""), "{raw}");

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

const WHOAMI: &str = "IDENTIFICATION DIVISION.\nPROGRAM-ID. WHOAMI.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-SUB PIC X(40).\nLINKAGE SECTION.\n01 LK-ME.\n    05 WHO PIC X(40).\nPROCEDURE DIVISION RETURNING LK-ME.\nMAIN.\n    COBOL::\"WS-CLAIM\" ( \"sub\" WS-SUB )\n    MOVE WS-SUB TO WHO\n    GOBACK.\n";

const CALLER: &str = "       IDENTIFICATION DIVISION.
       PROGRAM-ID. CALLER.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 PONG.
          05 REPLY PIC X(4).
       01 ME.
          05 WHO PIC X(40).
       01 WS-CLASS PIC X(16).
       01 WS-CODE  PIC 9(5).
       01 WS-TEXT  PIC X(80).
       PROCEDURE DIVISION.
       MAIN.
           CALL \"PING\" WITH WEBSOCKET LINKAGE RETURNING PONG
               ON EXCEPTION
                   COBOL::\"WS-LAST-ERROR\" ( WS-CLASS WS-CODE WS-TEXT )
                   DISPLAY \"ping failed \" WS-CLASS WS-CODE
               NOT ON EXCEPTION
                   DISPLAY \"ping=\" REPLY
           END-CALL
           CALL \"WHOAMI\" WITH WEBSOCKET LINKAGE RETURNING ME
               ON EXCEPTION
                   COBOL::\"WS-LAST-ERROR\" ( WS-CLASS WS-CODE WS-TEXT )
                   DISPLAY \"whoami failed \" WS-CLASS WS-CODE
               NOT ON EXCEPTION
                   DISPLAY \"who=\" WHO
           END-CALL
           STOP RUN.
";

/// Start `rcrun backend run` on `dir`; returns the child, its address and its development token.
fn start_dev_backend(dir: &Path) -> (std::process::Child, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rcrun")).args(["backend", "run"]).arg(dir).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut url, mut token) = (String::new(), String::new());
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        match lines.next() {
            Some(Ok(l)) if l.starts_with("backend listening on ") => url = l["backend listening on ".len()..].to_string(),
            Some(Ok(l)) if l.starts_with("development token") => {
                token = lines.next().and_then(|t| t.ok()).unwrap_or_default();
                break;
            }
            Some(_) => {}
            None => break,
        }
    }
    // The pipe is kept open for the child by leaking the reader: dropping it would close stdout under the server.
    std::mem::forget(lines);
    (child, url, token)
}

#[test]
fn a_program_run_by_rcrun_calls_its_backend_with_the_token_the_development_server_printed() {
    let dir = project("caller");
    std::fs::write(dir.join("backend").join("exports.toml"), format!("{EXPORTS}\n[[export]]\nprogram = \"WHOAMI\"\n")).unwrap();
    std::fs::write(dir.join("backend").join("src").join("whoami.cbl"), WHOAMI).unwrap();
    std::fs::write(dir.join("caller.cbl"), CALLER).unwrap();
    let (mut backend, url, token) = start_dev_backend(&dir);
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");

    // With the backend's address and token in the environment, both calls are answered, the
    // second by a program that read the caller's subject from the validated token.
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun")).args(["run", "caller.cbl"]).current_dir(&dir).env("COBOLT_BACKEND_URL", &url).env("COBOLT_BACKEND_TOKEN", &token).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("ping=pong"), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(text.contains("who=developer"), "{text}");

    // With no token the public program still answers and the protected one is refused (2000, authentication).
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun")).args(["run", "caller.cbl"]).current_dir(&dir).env("COBOLT_BACKEND_URL", &url).env_remove("COBOLT_BACKEND_TOKEN").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("ping=pong"), "{text}");
    assert!(text.contains("whoami failed AUTHENTICATION") && text.contains("02000"), "{text}");

    // With no backend configured at all, the call fails visibly, never silently (1003, transport).
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun")).args(["run", "caller.cbl"]).current_dir(&dir).env_remove("COBOLT_BACKEND_URL").env_remove("COBOLT_BACKEND_TOKEN").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("ping failed TRANSPORT") && text.contains("01003"), "{text}");

    let _ = backend.kill();
    let _ = backend.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// WASM-003 T2 (R22; C5): the Backend a new Web project is created with checks
/// clean and starts as it is — its `exports.toml` and its development
/// `backend.toml` are the scaffold's, untouched.
#[test]
fn a_new_web_projects_backend_checks_clean_and_answers_its_health_probe() {
    let dir = std::env::temp_dir().join(format!("prc-cli-backend-scaffold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let request = cobolt_project_tools::create::CreateRequest::new("Shop").template("web");
    cobolt_project_tools::create::create_project_with(&dir, &request).unwrap();

    let (code, out, err) = rcrun(&["check"], &dir);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("contract 1.0.0: 1 exported program(s)") && out.trim_end().ends_with("ok"), "{out}");

    // backend.toml names a fixed loopback port; --listen moves it so the test never collides.
    let mut child = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["backend", "run", "--listen", "127.0.0.1:0"])
        .arg(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let started = Instant::now();
    let mut url = String::new();
    while started.elapsed() < Duration::from_secs(60) {
        match lines.next() {
            Some(Ok(l)) if l.starts_with("backend listening on ") => {
                url = l["backend listening on ".len()..].to_string();
                break;
            }
            Some(_) => {}
            None => break,
        }
    }
    if url.is_empty() {
        let _ = child.kill();
        let mut e = String::new();
        let _ = child.stderr.take().unwrap().read_to_string(&mut e);
        panic!("the scaffolded backend did not start: {e}");
    }
    let port: u16 = url["ws://127.0.0.1:".len()..].split('/').next().unwrap().parse().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
    println!("new Web project: `rcrun backend check` → {:?}; `backend run` up on {url} in {:.0} ms; /health 200", out.lines().next().unwrap_or(""), started.elapsed().as_secs_f64() * 1000.0);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec 117 T45: a `--relay` run is the IDE's child, and the IDE holds its standard input for as long as it lives. When
/// that input ends, however the IDE ended (a quit, a crash, a kill that runs no clean-up), the run stops and frees its
/// port, so the next IDE can start the project's Backend there. While the input is open, it keeps running.
#[test]
fn a_relay_run_stops_when_its_standard_input_ends() {
    let dir = project("relay-eof");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["backend", "run", "--listen", "127.0.0.1:0", "--relay"])
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut url = String::new();
    for line in lines.by_ref().map_while(Result::ok) {
        if let Some(u) = line.strip_prefix("backend listening on ") {
            url = u.to_string();
            break;
        }
    }
    if url.is_empty() {
        let _ = child.kill();
        let mut e = String::new();
        let _ = child.stderr.take().unwrap().read_to_string(&mut e);
        panic!("the relay run did not start: {e}");
    }
    let port: u16 = url["ws://127.0.0.1:".len()..].split('/').next().unwrap().parse().unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert!(child.try_wait().unwrap().is_none(), "a relay run whose input is open keeps running");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok(), "and keeps listening");

    // The parent gone: its end of every pipe closes at once, the ones that read the run's output included, so
    // nothing the run writes on its way out has anyone to go to.
    drop(child.stdin.take());
    drop(lines);
    let stderr = child.stderr.take();
    drop(stderr);
    let ended = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if ended.elapsed() > Duration::from_secs(15) {
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the relay run outlived its standard input");
    }
    assert!(status.unwrap().success(), "it stopped, not crashed: {status:?}");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "its port is free again");
    println!("relay run: input closed → stopped in {:.0} ms, port {port} free", ended.elapsed().as_secs_f64() * 1000.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// WASM-009 T18: `rcrun backend auth test` prints one line per check and never a configured value,
/// and fails when a check fails (here the provider is a closed loopback port). `rcrun backend check`
/// brings the identity programs in line with `[identity]` first (D4) - they join the backend, not
/// its contract - and removes them when the section goes.
#[test]
fn auth_test_prints_its_checks_without_a_value_and_backend_check_regenerates_the_identity_programs() {
    let dir = project("auth");
    let secret = "kc-client-secret-must-not-print";
    let cookie = "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=";
    let toml = "[server]\nlisten = \"127.0.0.1:0\"\nallowed_origins = [\"https://app.example.test\"]\n[identity]\nprovider = \"keycloak\"\ncookie_key = \"env:PRC_CLI_AUTH_COOKIE\"\n[identity.settings]\nissuer = \"http://127.0.0.1:9/realms/shop-realm\"\nclient_id = \"shop-client-id\"\nclient_secret = \"env:PRC_CLI_AUTH_SECRET\"\n";
    std::fs::write(dir.join("backend").join("backend.toml"), toml).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["backend", "auth", "test"])
        .arg(&dir)
        .env("PRC_CLI_AUTH_SECRET", secret)
        .env("PRC_CLI_AUTH_COOKIE", cookie)
        .output()
        .expect("rcrun runs");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    println!("rcrun backend auth test (exit {:?}):\n{stdout}{stderr}", out.status.code());
    assert_eq!(out.status.code(), Some(1), "a failed check fails the command");
    assert!(stdout.lines().next().is_some_and(|l| l.starts_with("FAIL  discovery")), "{stdout}");
    assert!(stdout.lines().count() >= 4, "one line per check: {stdout}");
    for value in [secret, cookie, "shop-client-id", "shop-realm", "127.0.0.1:9"] {
        assert!(!stdout.contains(value) && !stderr.contains(value), "{value} printed:\n{stdout}{stderr}");
    }

    let (code, _, err) = rcrun(&["auth"], &dir);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("rcrun backend auth test"), "{err}");

    // `check` writes the identity programs; the contract stays the developer's one program.
    let (code, out, err) = rcrun(&["check"], &dir);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1 exported program(s)"), "{out}");
    let generated = dir.join("backend").join("generated").join("identity");
    let files = std::fs::read_dir(&generated).map(|d| d.count()).unwrap_or(0);
    assert_eq!(files, 15, "13 programs, the copybook and the exports fragment");
    // The section removed: the programs go with it.
    std::fs::write(dir.join("backend").join("backend.toml"), "[server]\nlisten = \"127.0.0.1:0\"\n").unwrap();
    assert_eq!(rcrun(&["check"], &dir).0, 0);
    assert!(!generated.exists(), "the identity folder is removed with the section");
    println!("backend check: 15 identity files written with [identity], removed without it; contract 1 program");
    let _ = std::fs::remove_dir_all(&dir);
}

const EXEC_RUST: &str =
    "IDENTIFICATION DIVISION.\nPROGRAM-ID. RAWRUST.\nPROCEDURE DIVISION.\nMAIN.\n    EXEC RUST\n        let _x = 1;\n    END-EXEC.\n    GOBACK.\n";

/// Spec 114 T30 (R13, AC7): `--cargo` and `--wasm` are exclusive; `--wasm` refuses a Backend the module does not serve,
/// naming the construct and its file, and builds nothing; `--wasm` on a Backend the module does serve says what is
/// missing when the runner is not beside `rcrun`. None of this needs `cargo` (the refusals come before any compiler).
#[test]
fn backend_build_takes_its_way_by_flag_and_wasm_refuses_what_the_module_does_not_serve() {
    // Both flags: a usage error, exit 2, before anything is read.
    let dir = project("flags");
    let (code, _, err) = rcrun(&["build", "--cargo", "--wasm"], &dir);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--cargo and --wasm cannot be given together"), "{err}");

    // A program with an EXEC RUST block: `--wasm` refuses and names it; no `bin/` is made.
    let dir = project("execrust");
    std::fs::write(dir.join("backend").join("src").join("raw.cbl"), EXEC_RUST).unwrap();
    let (code, out, err) = rcrun(&["build", "--wasm"], &dir);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("cannot be built as a WebAssembly module"), "{err}");
    assert!(err.contains("EXEC RUST") && err.contains("raw.cbl"), "the refusal names the construct and the file: {err}");
    assert!(!dir.join("bin").exists(), "a refused build leaves no bin/");

    // A Backend with nothing the module refuses, and no runner beside `rcrun` (or one with no bill of materials): `--wasm`
    // refuses naming the runner. A checkout builds `rcrun` with no runner beside it unless the developer built one.
    let dir = project("norunner");
    let (code, out, err) = rcrun(&["build", "--wasm"], &dir);
    let runner_beside = Path::new(env!("CARGO_BIN_EXE_rcrun")).with_file_name("prc-backend-runner").is_file();
    if !runner_beside {
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains("Backend runner") && err.contains("was not found"), "{err}");
    }
    println!("rcrun backend build: both flags exit 2; --wasm on EXEC RUST exits 1 naming raw.cbl; --wasm with no runner {}; PASS 007 FAIL 000", if runner_beside { "skipped (a runner is beside rcrun)" } else { "exits 1 naming the runner" });
}

// ── `--engine wasm` (spec 114 R18, T41) ────────────────────────────────────────────────────────────────────────────────

/// `rcrun backend run <dir>` with `extra` flags, started: its address, its development token and the lines it writes to
/// standard error as they come.
fn serve(dir: &Path, extra: &[&str]) -> (std::process::Child, String, String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["backend", "run"])
        .args(extra)
        .arg(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts");
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (sink, err) = (said.clone(), child.stderr.take().unwrap());
    std::thread::spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            sink.lock().unwrap().push(line);
        }
    });
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut url, mut token) = (String::new(), String::new());
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        match lines.next() {
            Some(Ok(l)) if l.starts_with("backend listening on ") => url = l["backend listening on ".len()..].to_string(),
            Some(Ok(l)) if l.starts_with("development token") => {
                token = lines.next().and_then(|t| t.ok()).unwrap_or_default();
                break;
            }
            Some(_) => {}
            None => break,
        }
    }
    (child, url, token, said)
}

/// One call of `PING`, through the client an application uses.
fn ping_answer(url: &str, token: &str) -> Result<String, String> {
    use cobolt_wire::{CallRequest, Transport};
    let mut cfg = cobolt_server::client::ClientConfig::new(url, "1.0.0");
    cfg.token = Some(std::sync::Arc::new(cobolt_server::client::StaticToken(token.to_string())));
    let mut client = cobolt_server::client::WsClient::new(cfg);
    let reply = client.call(&CallRequest { program: "PING".into(), args: Vec::new(), wants_returning: true, idempotency_key: None }).map_err(|e| format!("{e:?}"))?;
    reply.returning.ok_or_else(|| "no RETURNING".to_string())
}

#[test]
fn the_development_server_runs_the_backends_module_with_engine_wasm_and_answers_as_the_interpreter_does() {
    let started = Instant::now();
    let dir = project("engine");
    let mut answers = Vec::new();
    let mut engine_lines = Vec::new();
    for flags in [&[][..], &["--engine", "interpreter"][..], &["--engine", "wasm"][..]] {
        let (mut child, url, token, said) = serve(&dir, flags);
        assert!(url.starts_with("ws://127.0.0.1:"), "{flags:?}: a development run listens on loopback: {url:?}");
        let answer = ping_answer(&url, &token).unwrap_or_else(|e| panic!("{flags:?}: the call failed: {e}"));
        let engine = said.lock().unwrap().iter().find(|l| l.starts_with("engine:")).cloned();
        let _ = child.kill();
        let _ = child.wait();
        engine_lines.push(engine);
        answers.push(answer);
    }
    assert_eq!(answers[0], answers[1], "the default is the interpreter");
    assert_eq!(answers[0], answers[2], "the module answers what the interpreter answers");
    assert!(answers[0].contains("\"REPLY\"") && answers[0].contains("pong"), "{}", answers[0]);
    assert_eq!((engine_lines[0].as_ref(), engine_lines[1].as_ref()), (None, None), "the interpreter prints no engine line");
    let line = engine_lines[2].as_ref().expect("--engine wasm says which engine it runs");
    let hex = line.strip_prefix("engine: WebAssembly module, sha256 ").and_then(|r| r.split(',').next()).unwrap_or_default();
    assert!(hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()), "the line carries the module's sha256: {line}");
    assert!(line.contains("1 exported program(s)"), "{line}");
    let _ = std::fs::remove_dir_all(&dir);
    println!("rcrun backend run: default, --engine interpreter and --engine wasm answered the same call ({}); the module's line: {line}; PASS 005 FAIL 000 ({} ms)", answers[0], started.elapsed().as_millis());
}

#[test]
fn engine_wasm_refuses_a_backend_the_module_does_not_serve_naming_why_and_is_for_run_only() {
    let dir = project("engine-refused");
    // An `[identity]` section: its sign-in programs stay on the Cargo path.
    std::fs::write(dir.join("backend").join("backend.toml"), "[identity]\nname = \"hello\"\n").unwrap();
    let (code, _, err) = rcrun(&["run", "--engine", "wasm"], &dir);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("cannot run on the WebAssembly module engine") && err.contains("[identity]"), "{err}");
    // A value that is neither engine, and the flag on a verb that has no engine.
    let (code, _, err) = rcrun(&["run", "--engine", "bogus"], &dir);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("`interpreter` or `wasm`"), "{err}");
    let (code, _, err) = rcrun(&["build", "--engine", "wasm"], &dir);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--cargo or --wasm"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
    println!("rcrun backend: --engine wasm on a Backend with [identity] refused naming it; a bad value and --engine on build refused (exit 2); PASS 004 FAIL 000");
}
