// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A Backend on the loopback for the browser tests (moved from `e2e_chrome`, shared since spec 117 P13).

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A backend on the loopback that speaks the backend's protocol as far as the player uses it
/// (`cobolt_wire::proto`, WASM-014 T6: `hello` answered `hello`, `{"t":"call","id","key",…}` answered
/// `{"t":"reply","id","args","returning"}`, as `examples/mock_backend.rs`): it answers every call `pong` (or what
/// [`Backend::start_answering`]'s answer gives for it) after `delay_ms`,
/// or holds it forever (`delay_ms` = `u64::MAX`). [`Backend::kill`] drops it with its connections, as a
/// server that goes down; [`Backend::start`] on the same port brings it back. [`Backend::refuse`] keeps the port
/// but closes every connection, the open ones and each new one at once — a backend that is down for good, whose
/// listener still counts the attempts ([`Backend::attempts`]).
pub struct Backend {
    port: u16,
    pub delay_ms: Arc<AtomicU64>,
    pub calls: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    refusing: Arc<AtomicBool>,
    attempts: Arc<Mutex<Vec<Instant>>>,
    conns: Arc<Mutex<Vec<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

/// What a call is answered: its `returning`, from the call as the player sent it.
pub type Answer = Arc<dyn Fn(&serde_json::Value) -> serde_json::Value + Send + Sync>;

impl Backend {
    pub fn start(port: u16, delay_ms: u64, calls: Arc<Mutex<Vec<String>>>) -> Backend {
        Backend::start_answering(port, delay_ms, calls, Arc::new(|_| serde_json::Value::from("pong")))
    }

    /// [`Backend::start`], each call answered `answer(call)`.
    pub fn start_answering(port: u16, delay_ms: u64, calls: Arc<Mutex<Vec<String>>>, answer: Answer) -> Backend {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("the backend's port is free");
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (delay, stop, conns) = (Arc::new(AtomicU64::new(delay_ms)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
        let (refusing, attempts) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
        let (d, st, cs, log, rf, at) = (delay.clone(), stop.clone(), conns.clone(), calls.clone(), refusing.clone(), attempts.clone());
        let answer = answer.clone();
        let thread = std::thread::spawn(move || {
            while !st.load(Ordering::SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                at.lock().unwrap().push(Instant::now());
                if rf.load(Ordering::SeqCst) {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    continue;
                }
                stream.set_nonblocking(false).unwrap();
                cs.lock().unwrap().push(stream.try_clone().unwrap());
                let (d, log, answer) = (d.clone(), log.clone(), answer.clone());
                std::thread::spawn(move || {
                    let Ok(mut ws) = tungstenite::accept(stream) else { return };
                    // The sealed channel (WASM-003 R24): agreed at the two `hello`s, then one binary frame per message.
                    let mut tx: Option<cobolt_wire::seal::Sender> = None;
                    let mut rx: Option<cobolt_wire::seal::Receiver> = None;
                    while let Ok(msg) = ws.read() {
                        let text = match msg {
                            tungstenite::Message::Text(t) if rx.is_none() => t.as_str().to_owned(),
                            tungstenite::Message::Binary(b) => match rx.as_mut().and_then(|r| r.open(&b).ok()) {
                                Some(t) => t,
                                None => break,
                            },
                            tungstenite::Message::Close(_) => break,
                            _ => continue,
                        };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
                        if v["t"] == "hello" {
                            use cobolt_wire::seal::{decode_b64, encode_b64, establish, KeyPair, Role, KEY_LEN, NONCE_LEN};
                            let peer = v["key"].as_str().and_then(decode_b64::<KEY_LEN>).zip(v["nonce"].as_str().and_then(decode_b64::<NONCE_LEN>));
                            let Some((peer_key, peer_nonce)) = peer else { break };
                            let (mut seed, mut nonce) = ([0u8; 32], [0u8; NONCE_LEN]);
                            let _ = getrandom::fill(&mut seed);
                            let _ = getrandom::fill(&mut nonce);
                            let keys = KeyPair::from_bytes(seed);
                            let Ok(channel) = establish(Role::Server, 2, &keys, &nonce, &peer_key, &peer_nonce) else { break };
                            let hello = serde_json::json!({"t": "hello", "protocol": 2, "protocol_min": 2, "contract": v["contract"], "accepted": "ok", "message": "", "server": "e2e", "max_frame_bytes": 1 << 20, "key": encode_b64(&keys.public()), "nonce": encode_b64(&nonce)});
                            if ws.send(tungstenite::Message::text(hello.to_string())).is_err() {
                                break;
                            }
                            let (t, r) = channel.split();
                            tx = Some(t);
                            rx = Some(r);
                            continue;
                        }
                        if v["t"] != "call" {
                            continue;
                        }
                        log.lock().unwrap().push(text.clone());
                        let wait = d.load(Ordering::SeqCst);
                        if wait == u64::MAX {
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(wait));
                        let id = v["id"].as_u64().unwrap_or(0);
                        let reply = serde_json::json!({"t": "reply", "id": id, "args": [], "returning": answer(&v)}).to_string();
                        let Some(frame) = tx.as_mut().and_then(|t| t.seal(&reply).ok()) else { break };
                        if ws.send(tungstenite::Message::Binary(frame.into())).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Backend { port, delay_ms: delay, calls, stop, refusing, attempts, conns, thread: Some(thread) }
    }

    /// Close every connection and refuse the next ones (`true`), or take them again (`false`). Answers when it began.
    pub fn refuse(&self, on: bool) -> Instant {
        self.refusing.store(on, Ordering::SeqCst);
        if on {
            self.attempts.lock().unwrap().clear();
            for c in self.conns.lock().unwrap().drain(..) {
                let _ = c.shutdown(std::net::Shutdown::Both);
            }
        }
        Instant::now()
    }

    /// When each connection reached the listener since [`Backend::refuse`], in seconds after `t0`.
    pub fn attempts(&self, t0: Instant) -> Vec<f64> {
        self.attempts.lock().unwrap().iter().map(|t| t.saturating_duration_since(t0).as_secs_f64()).collect()
    }

    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}/ws", self.port)
    }

    pub fn kill(mut self) -> (u16, Arc<Mutex<Vec<String>>>) {
        self.stop.store(true, Ordering::SeqCst);
        for c in self.conns.lock().unwrap().drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        (self.port, self.calls.clone())
    }
}

