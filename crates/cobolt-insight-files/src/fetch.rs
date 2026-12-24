// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What a service answers, kept in a file (spec 117 M9, T70): the [`cobolt_insight::files::FetchFile`] of both engines
//! and of the IDE's preview.
//!
//! - **Kept.** The file is used until it is `keep` seconds old, and then asked for again. Beside it, `<file>.asked` holds
//!   the request it answers, so a changed address or header is asked at once. Callers of the same file wait for one
//!   request instead of each sending theirs.
//! - **Whole.** The answer is written under another name and takes the file's place only when it is complete: a reader
//!   never sees half of one, and a failure leaves the file as it was.
//! - **The key** is read from the Backend's environment when it is sent. No message, file or program holds it, and it
//!   goes to the request's own server only: a redirect to another one is refused.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use base64::Engine;
use cobolt_insight::files::{Fetch, SignIn};

/// The most of an answer that is kept.
const LARGEST: u64 = 256 * 1024 * 1024;

/// How many redirects are followed.
const REDIRECTS: usize = 5;

/// Leaves in `file` what `ask` answers, asking the service only when what is there is too old or answers another request.
pub fn fetch(ask: &Fetch, file: &Path) -> Result<(), String> {
    fetch_with(ask, file, &|name| std::env::var(name).ok())
}

/// [`fetch`], its key from `env`: the IDE answers it from its key store.
pub fn fetch_with(ask: &Fetch, file: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    ask.check()?;
    let one = turn(file);
    let _mine = one.lock().unwrap_or_else(PoisonError::into_inner);
    let asked = beside(file, "asked");
    let request = ask.to_text();
    if fresh(file, ask.keep_seconds) && std::fs::read_to_string(&asked).is_ok_and(|was| was == request) {
        return Ok(());
    }
    let server = cobolt_insight::files::host_of(&ask.address).map_or("the service", |(_, h)| h);
    let answer = send(ask, env).map_err(|e| format!("{server}: {e}"))?;
    keep(answer, file, &asked, &request).map_err(|e| format!("{server}: {e}"))
}

/// One lock for each file.
fn turn(file: &Path) -> Arc<Mutex<()>> {
    static TURNS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    TURNS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner).entry(file.to_path_buf()).or_default().clone()
}

fn beside(file: &Path, what: &str) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(what);
    file.with_file_name(name)
}

/// Whether `file` is there and under `keep` seconds old. A time in the future is a clock that was moved: not fresh.
fn fresh(file: &Path, keep: u32) -> bool {
    let age = std::fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    age.is_some_and(|a| a < Duration::from_secs(keep.into()))
}

fn send(ask: &Fetch, env: &dyn Fn(&str) -> Option<String>) -> Result<ureq::Response, String> {
    let key = match &ask.sign_in {
        None => None,
        Some((how, variable)) => {
            let key = env(variable).map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
            let key = key.ok_or_else(|| format!("its key is not set: give it in the environment variable {variable}"))?;
            if key.contains(['\r', '\n']) {
                return Err(format!("the key in {variable} has more than one line"));
            }
            Some(sign(*how, &key))
        }
    };
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(!ask.verify_tls)
        .danger_accept_invalid_hostnames(!ask.verify_tls)
        .build()
        .map_err(|_| "a secure connection could not be prepared".to_string())?;
    // Redirects are followed here, not by the client, which would send the key wherever it is told to.
    let agent = ureq::AgentBuilder::new().tls_connector(Arc::new(tls)).redirects(0).user_agent("PowerRustCOBOL").timeout(Duration::from_secs(ask.timeout_seconds.into())).build();
    let mut at = url::Url::parse(&ask.address).map_err(|_| "the address is not one".to_string())?;
    for _ in 0..=REDIRECTS {
        let mut r = agent.request_url("GET", &at);
        for (k, v) in &ask.headers {
            r = r.set(k, v);
        }
        if let Some((k, v)) = &key {
            r = r.set(k, v);
        }
        let answer = match r.call() {
            Ok(a) | Err(ureq::Error::Status(_, a)) => a,
            // Its `Display` holds the whole address; its kind does not.
            Err(ureq::Error::Transport(t)) => return Err(unreachable_words(&t)),
        };
        match answer.status() {
            200..=299 => return Ok(answer),
            301 | 302 | 303 | 307 | 308 if ask.redirects => {
                let next = answer.header("Location").and_then(|l| at.join(l).ok()).ok_or("it redirects to nowhere")?;
                let same = next.host_str() == at.host_str() && next.port_or_known_default() == at.port_or_known_default() && next.scheme() == at.scheme();
                let safer = next.host_str() == at.host_str() && at.scheme() == "http" && next.scheme() == "https";
                if !same && !safer {
                    return Err(format!("it redirects to another server, {}: use that server's address", next.host_str().unwrap_or("unnamed")));
                }
                at = next;
            }
            code @ (401 | 403) => return Err(format!("it refused the request (HTTP {code}): check the connection's key")),
            code => return Err(format!("it answered HTTP {code}")),
        }
    }
    Err("it redirects without end".into())
}

fn unreachable_words(t: &ureq::Transport) -> String {
    match t.kind() {
        ureq::ErrorKind::Dns => "there is no such server".into(),
        ureq::ErrorKind::ConnectionFailed => "it cannot be reached".into(),
        ureq::ErrorKind::InsecureRequestHttpsOnly => "its connection is not secure".into(),
        _ => "it did not answer in time, or broke off".into(),
    }
}

/// The header a key is sent in, as a project's REST connection sends it from a form.
fn sign(how: SignIn, key: &str) -> (&'static str, String) {
    match how {
        SignIn::Bearer => ("Authorization", format!("Bearer {key}")),
        SignIn::Basic if key.contains(':') => ("Authorization", format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(key))),
        SignIn::Basic => ("Authorization", format!("Basic {key}")),
        SignIn::ApiKey => ("X-API-Key", key.to_string()),
    }
}

fn keep(answer: ureq::Response, file: &Path, asked: &Path, request: &str) -> Result<(), String> {
    static PARTS: AtomicU64 = AtomicU64::new(0);
    if let Some(folder) = file.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|e| format!("its answer cannot be kept ({e})"))?;
    }
    // Another process may be fetching the same file: each writes a name of its own.
    let part = beside(file, &format!("{}-{}.part", std::process::id(), PARTS.fetch_add(1, Ordering::Relaxed)));
    let done = write_part(answer, &part).and_then(|()| {
        let _ = std::fs::remove_file(asked);
        std::fs::rename(&part, file).and_then(|()| std::fs::write(asked, request)).map_err(|e| format!("its answer cannot be kept ({e})"))
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn write_part(answer: ureq::Response, part: &Path) -> Result<(), String> {
    let mut out = std::fs::File::create(part).map_err(|e| format!("its answer cannot be kept ({e})"))?;
    let mut from = answer.into_reader().take(LARGEST + 1);
    let mut block = vec![0; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = from.read(&mut block).map_err(|_| "its answer was cut short".to_string())?;
        if n == 0 {
            return out.flush().map_err(|e| format!("its answer cannot be kept ({e})"));
        }
        size += n as u64;
        if size > LARGEST {
            return Err(format!("its answer has more than {} MB", LARGEST / 1_048_576));
        }
        out.write_all(&block[..n]).map_err(|e| format!("its answer cannot be kept ({e})"))?;
    }
}
