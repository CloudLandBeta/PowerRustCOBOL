// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T22 (R24): how a refresh's connectors reach their services, `cobolt_insight::enrich::connector::Outside`
//! over HTTP. The Backend makes one for each of its own refreshes ([`crate::refresh`]), and one that reaches the model for
//! the readers' questions and nothing else ([`Questions`]).
//!
//! No redirect is followed, so the values and the key go to the address the connector names and nowhere else. TLS is
//! the operating system's, its certificates checked. An error says what kind it was and never the address, which holds
//! the values.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_insight::ask::{Asker, CONFIGURATION};
use cobolt_insight::enrich::connector::{Call, Method, Outside, Reply};

use crate::config::Configurations;

/// The most of one answer that is read.
const LARGEST: u64 = 16 * 1024 * 1024;

pub struct Http {
    agent: ureq::Agent,
    /// Set when the refresh is to stop.
    cancel: Arc<AtomicBool>,
}

impl Http {
    pub fn new(cancel: Arc<AtomicBool>) -> Result<Http, String> {
        Ok(Http { agent: agent()?, cancel })
    }

    fn stopped(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err("The refresh was stopped. What had been answered is kept; the next refresh goes on from there.".into());
        }
        Ok(())
    }
}

fn agent() -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| format!("TLS: {e}"))?;
    Ok(ureq::AgentBuilder::new().tls_connector(Arc::new(tls)).redirects(0).user_agent("PowerRustCOBOL").build())
}

/// The model that answers an insight's questions (spec 117 M10): the settings' `[[configuration]]` INSIGHT-ASK.
pub struct Questions {
    asker: Arc<Asker>,
    agent: ureq::Agent,
}

impl Questions {
    /// The one `configurations` name, if they name one; or what is wrong with it.
    pub fn of(configurations: &Configurations) -> Result<Option<Questions>, String> {
        let Some(values) = configurations.get(CONFIGURATION) else { return Ok(None) };
        let get = |name: &str| values.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.expose().to_string());
        let asker = Asker::from_settings(&get).map_err(|e| format!("backend.toml's [[configuration]] \"{CONFIGURATION}\": {e}"))?;
        Ok(Some(Questions { asker: Arc::new(asker), agent: agent()? }))
    }

    /// The way to the model for one call, which has `time` left and stops with `cancel`.
    pub fn during(&self, time: Duration, cancel: Arc<AtomicBool>) -> Arc<dyn Outside> {
        // The answer is sent before the call's own time ends, or the reader would not learn why there is none.
        let until = Instant::now() + time.saturating_sub(Duration::from_secs(1));
        Arc::new(Question { http: Http { agent: self.agent.clone(), cancel }, asker: self.asker.clone(), until })
    }
}

/// [`Questions::during`]: the model, and no key by its name.
struct Question {
    http: Http,
    asker: Arc<Asker>,
    until: Instant,
}

impl Outside for Question {
    fn send(&self, call: &Call) -> Result<Reply, String> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() || self.http.cancel.load(Ordering::SeqCst) {
            return Err("there was no time left.".into());
        }
        self.http.send(&Call { timeout: call.timeout.min(left), ..call.clone() })
    }

    fn key(&self, _: &str) -> Option<String> {
        None
    }

    fn wait(&self, time: Duration) -> Result<(), String> {
        self.http.wait(time)
    }

    fn now(&self) -> i64 {
        self.http.now()
    }

    fn asker(&self) -> Option<&Asker> {
        Some(&self.asker)
    }
}

impl Outside for Http {
    fn send(&self, call: &Call) -> Result<Reply, String> {
        let mut r = match call.method {
            Method::Get => self.agent.get(&call.url),
            Method::Post => self.agent.post(&call.url),
        }
        .timeout(call.timeout);
        for (k, v) in &call.headers {
            r = r.set(k, v);
        }
        let answer = match &call.body {
            Some(b) => r.send_string(b),
            None => r.call(),
        };
        let answer = match answer {
            Ok(a) | Err(ureq::Error::Status(_, a)) => a,
            // Its `Display` holds the address; its kind does not.
            Err(ureq::Error::Transport(t)) => return Err(format!("{}.", t.kind())),
        };
        let status = answer.status();
        let retry_after = answer.header("Retry-After").and_then(|v| v.trim().parse().ok());
        let mut bytes = Vec::new();
        answer.into_reader().take(LARGEST + 1).read_to_end(&mut bytes).map_err(|_| "its answer was cut short.".to_string())?;
        if bytes.len() as u64 > LARGEST {
            return Err(format!("its answer is over {} MB.", LARGEST / 1024 / 1024));
        }
        Ok(Reply { status, retry_after, body: String::from_utf8_lossy(&bytes).into_owned() })
    }

    fn key(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn wait(&self, time: Duration) -> Result<(), String> {
        let end = Instant::now() + time;
        loop {
            self.stopped()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(200)));
        }
    }

    fn now(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }
}
