// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Test support for the loopback end-to-end tests: a certificate authority of
//! one (a self-signed certificate made with RustCrypto's `p256` — no `ring`, no
//! `aws-lc-rs`), an identity provider of one (an issuer key, its JWKS and a
//! token mint), and a raw WebSocket client that can say anything, including
//! what a well-behaved client never would.
//!
//! It is the crate's `testkit` feature (WASM-015 D5), so the test crate `cobolt-web-tests` can use the same kit.
//! **RustCrypto only**: `rcgen` signs through its remote-key hook with `rsa`; no `ring`, no `aws-lc-rs`
//! (`tests/dependency_guards.rs` holds this with and without the feature).

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use p256::ecdsa::SigningKey;
use p256::pkcs8::EncodePrivateKey;
use getrandom::rand_core::UnwrapErr;
use getrandom::SysRng;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use crate::backend::Backend;
use crate::config::{ServerConfig, RunMode};
use crate::engine::Engine as ProgramEngine;
use crate::jwks::JwksFetcher;
use crate::log::MemorySink;
use crate::serve::{Options, ServerHandle};

// ── a certificate ─────────────────────────────────────────────────────────────
//
// An RSA key, not an EC one: macOS's Security framework (which `native-tls` uses
// there) imports a PKCS#8 PEM private key only when it is RSA, and trusts none
// under 2048 bits. The key is made once per machine and kept in the temp folder.

struct TestKey {
    signing: rsa::pkcs1v15::SigningKey<rsa::sha2::Sha256>,
    public_der: Vec<u8>,
}

impl rcgen::PublicKeyData for TestKey {
    fn der_bytes(&self) -> &[u8] {
        &self.public_der
    }
    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_RSA_SHA256
    }
}

impl rcgen::SigningKey for TestKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        use rsa::signature::{SignatureEncoding, Signer};
        let sig = self.signing.sign(msg);
        Ok(sig.to_vec())
    }
}

/// A self-signed certificate for `localhost` / 127.0.0.1 and its PKCS#8 key.
#[derive(Clone)]
pub struct TestCert {
    pub cert_pem: String,
    pub key_pem: String,
}

pub fn test_cert() -> TestCert {
    static CERT: std::sync::OnceLock<TestCert> = std::sync::OnceLock::new();
    CERT.get_or_init(|| {
        // A 2048-bit key takes many seconds to generate in a debug build, so the
        // pair is kept in the temp folder and reused by later runs on this machine
        // (it is a localhost test certificate; it protects nothing).
        let dir = std::env::temp_dir();
        let (cert_path, key_path) = (dir.join("prc-test-localhost.cert.pem"), dir.join("prc-test-localhost.key.pem"));
        if let (Ok(cert_pem), Ok(key_pem)) = (std::fs::read_to_string(&cert_path), std::fs::read_to_string(&key_path)) {
            return TestCert { cert_pem, key_pem };
        }
        let made = make_cert();
        let tmp = dir.join(format!("prc-test-localhost.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &made.key_pem).is_ok() && std::fs::rename(&tmp, &key_path).is_ok() {
            let _ = std::fs::write(&cert_path, &made.cert_pem);
        }
        made
    })
    .clone()
}

fn make_cert() -> TestCert {
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::pkcs8::EncodePrivateKey as _;
    let private = rsa::PrivateKey::new(&mut SysRng, 2048).expect("rsa key");
    let key_pem = private.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).expect("pkcs8").to_string();
    let public_der = rsa::PublicKey::from(&private).to_pkcs1_der().expect("pkcs1").as_bytes().to_vec();
    let key = TestKey { signing: rsa::pkcs1v15::SigningKey::<rsa::sha2::Sha256>::new(private), public_der };
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()]).expect("params");
    params.subject_alt_names.push(rcgen::SanType::IpAddress(IpAddr::from([127, 0, 0, 1])));
    params.distinguished_name.push(rcgen::DnType::CommonName, "prc-test-backend");
    params.serial_number = Some(rcgen::SerialNumber::from(1u64));
    let cert = params.self_signed(&key).expect("self-signed");
    TestCert { cert_pem: cert.pem(), key_pem }
}

// ── an identity provider ──────────────────────────────────────────────────────

/// One issuer key, its published JWKS, and a mint for tokens.
pub struct Issuer {
    pub issuer: String,
    pub kid: String,
    signing: SigningKey,
    pkcs8_der: Vec<u8>,
}

impl Issuer {
    pub fn new(issuer: &str, kid: &str) -> Self {
        use p256::elliptic_curve::Generate;
        let signing = SigningKey::generate_from_rng(&mut UnwrapErr(SysRng));
        let pkcs8_der = signing.to_pkcs8_der().expect("der").as_bytes().to_vec();
        Issuer { issuer: issuer.to_string(), kid: kid.to_string(), signing, pkcs8_der }
    }

    pub fn jwks(&self) -> String {
        let p = self.signing.verifying_key().to_sec1_point(false);
        let (x, y) = (p.x().unwrap(), p.y().unwrap());
        json!({"keys": [{"kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": self.kid,
                         "x": URL_SAFE_NO_PAD.encode(x), "y": URL_SAFE_NO_PAD.encode(y)}]})
        .to_string()
    }

    /// A token with these claims (the caller supplies `exp` etc.), signed ES256.
    pub fn mint(&self, claims: &Value) -> String {
        let mut h = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
        h.kid = Some(self.kid.clone());
        jsonwebtoken::encode(&h, claims, &jsonwebtoken::EncodingKey::from_ec_der(&self.pkcs8_der)).expect("sign")
    }

    /// A token whose header is exactly `header` and whose claims are `claims`, signed ES256 by this key over that text:
    /// what an attacker who holds a key of their own makes, with any header they like (an embedded `jwk`, a `jku`, an
    /// `x5c`, an algorithm the verifier must not take from the token).
    pub fn mint_with_header(&self, header: &Value, claims: &Value) -> String {
        use p256::ecdsa::signature::Signer;
        let input = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(claims.to_string()));
        let sig: p256::ecdsa::Signature = self.signing.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }

    /// The public key as a JWK (what an attacker would embed in a header).
    pub fn jwk(&self) -> Value {
        serde_json::from_str::<Value>(&self.jwks()).ok().and_then(|d| d["keys"][0].as_object().cloned()).map(Value::Object).unwrap_or(Value::Null)
    }

    /// Standard claims for an access token valid for `ttl` seconds.
    pub fn access(&self, sub: &str, aud: &str, ttl: i64, extra: Value) -> String {
        let now = crate::jwt::now();
        let mut c = json!({"iss": self.issuer, "sub": sub, "aud": aud, "iat": now, "exp": now + ttl});
        if let (Some(o), Some(e)) = (c.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                o.insert(k.clone(), v.clone());
            }
        }
        self.mint(&c)
    }
}

/// Serves a fixed JWKS and counts how often it is asked.
pub struct StaticJwks {
    pub doc: Mutex<String>,
    pub hits: Mutex<u64>,
}

impl StaticJwks {
    pub fn new(doc: String) -> Arc<Self> {
        Arc::new(StaticJwks { doc: Mutex::new(doc), hits: Mutex::new(0) })
    }
}

impl JwksFetcher for StaticJwks {
    fn fetch(&self, _uri: &str) -> Result<String, String> {
        *self.hits.lock().unwrap() += 1;
        Ok(self.doc.lock().unwrap().clone())
    }
}

// ── a backend on disk ─────────────────────────────────────────────────────────

/// Write a backend folder (`exports.toml`, `src/*.cbl`) under a fresh temp dir.
pub fn backend_dir(name: &str, exports: &str, sources: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-server-{name}-{}-{}", std::process::id(), rand_suffix()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("exports.toml"), exports).unwrap();
    for (file, text) in sources {
        std::fs::write(dir.join("src").join(file), text).unwrap();
    }
    dir
}

fn rand_suffix() -> u64 {
    getrandom::u64().expect("random")
}

// ── a running server ──────────────────────────────────────────────────────────

/// One rig at a time per test binary.
///
/// Measured, not assumed: started together, the thirteen rigs of `client_contract`
/// (each its own TLS server, runtime and interpreter, in a debug build) overrun the
/// client's 10 s connect budget - ten of them failed with "the TLS handshake took
/// too long" - while the same tests one after another pass every time. The cause
/// was not isolated; the rigs are therefore taken in turn. A test that starts two
/// rigs on its own thread is let through (the lock is held per thread).
static SERIAL: Mutex<()> = Mutex::new(());

thread_local! {
    static HELD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub struct Serial {
    _guard: Option<std::sync::MutexGuard<'static, ()>>,
}

impl Serial {
    fn take() -> Serial {
        HELD.with(|held| {
            if held.get() > 0 {
                held.set(held.get() + 1);
                Serial { _guard: None }
            } else {
                let guard = SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                held.set(1);
                Serial { _guard: Some(guard) }
            }
        })
    }
}

impl Drop for Serial {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get().saturating_sub(1)));
    }
}

pub struct Rig {
    pub server: ServerHandle,
    pub cert: TestCert,
    pub issuer: Arc<Issuer>,
    pub jwks: Arc<StaticJwks>,
    pub sink: MemorySink,
    pub dir: std::path::PathBuf,
    iface: cobolt_wire::contract::InterfaceDescription,
    engine_name: &'static str,
    /// Declared last: it is released after the server has shut down.
    _serial: Serial,
}

impl Rig {
    /// The interface description of the backend this rig serves (what `interface.json` would hold).
    pub fn interface(&self) -> cobolt_wire::contract::InterfaceDescription {
        self.iface.clone()
    }

    /// The name of the engine that runs this rig's programs (spec 114): `interpreter`.
    pub fn engine_name(&self) -> &'static str {
        self.engine_name
    }
}

pub const AUDIENCE: &str = "prc-api";
pub const ORIGIN: &str = "https://app.example.test";

/// The engine this crate has in its own build, by name: the interpreter's, when the `interpreter` feature is on.
#[cfg(feature = "interpreter")]
fn built_in_engines() -> Vec<Arc<dyn ProgramEngine>> {
    vec![Arc::new(crate::exec::InterpreterEngine)]
}

#[cfg(not(feature = "interpreter"))]
fn built_in_engines() -> Vec<Arc<dyn ProgramEngine>> {
    Vec::new()
}

/// What makes an engine for the Backend in a folder, under a state mode: an engine that is made *from* the Backend (the
/// module engine compiles its programs) is made here, where the Backend is known.
pub type EngineFactory = fn(&std::path::Path, crate::backend::StateMode) -> Arc<dyn ProgramEngine>;

static FACTORIES: Mutex<Vec<(&'static str, EngineFactory)>> = Mutex::new(Vec::new());

/// Add an engine to the ones a suite can run on (spec 114 T38): a test crate that has one registers it once, and the same
/// suites then run on it with `PRC_TEST_ENGINE=<name>`. A name already registered is kept as it was.
pub fn register_engine(name: &'static str, factory: EngineFactory) {
    let mut all = FACTORIES.lock().unwrap_or_else(|p| p.into_inner());
    if !all.iter().any(|(n, _)| *n == name) {
        all.push((name, factory));
    }
}

/// The names of the engines a suite can run on, the default first: this crate's own, then the registered ones.
pub fn engine_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = built_in_engines().iter().map(|e| e.name()).collect();
    names.extend(FACTORIES.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|(n, _)| *n));
    names
}

/// The name of the engine the suites run on: the one `PRC_TEST_ENGINE` names, else the default (the first of
/// [`engine_names`]). A name that is not one of them stops the test, naming the ones that are.
pub fn selected_engine_name() -> &'static str {
    let all = engine_names();
    match std::env::var("PRC_TEST_ENGINE") {
        Ok(name) if !name.trim().is_empty() => all
            .iter()
            .find(|n| **n == name.trim())
            .copied()
            .unwrap_or_else(|| panic!("PRC_TEST_ENGINE={name:?} is not an engine of this build; known: {all:?}")),
        _ => all.first().copied().expect("this build of the test kit has no engine: build it with the `interpreter` feature"),
    }
}

/// The engine the plain rigs use for the Backend in `dir`: the one [`selected_engine_name`] gives.
pub fn engine_for(dir: &std::path::Path, state: crate::backend::StateMode) -> Arc<dyn ProgramEngine> {
    let name = selected_engine_name();
    if let Some(engine) = built_in_engines().into_iter().find(|e| e.name() == name) {
        return engine;
    }
    let factory = FACTORIES.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|(n, _)| *n == name).map(|(_, f)| *f);
    (factory.expect("a registered engine has a factory"))(dir, state)
}

/// Start a TLS server with the backend in `dir`, trusting `issuer`.
pub fn rig(dir: std::path::PathBuf, extra_toml: &str) -> Rig {
    rig_with_state(dir, extra_toml, crate::backend::StateMode::PerCall)
}

/// [`rig`] on the engine given.
pub fn rig_on(engine: Arc<dyn ProgramEngine>, dir: std::path::PathBuf, extra_toml: &str) -> Rig {
    rig_with_state_on(engine, dir, extra_toml, crate::backend::StateMode::PerCall)
}

/// [`rig`], with the project's `[backend] state` (WASM-003 Q2).
pub fn rig_with_state(dir: std::path::PathBuf, extra_toml: &str, state: crate::backend::StateMode) -> Rig {
    rig_with_state_on(engine_for(&dir, state), dir, extra_toml, state)
}

/// [`rig_with_state`] on the engine given.
pub fn rig_with_state_on(engine: Arc<dyn ProgramEngine>, dir: std::path::PathBuf, extra_toml: &str, state: crate::backend::StateMode) -> Rig {
    rig_full(engine, dir, extra_toml, state, None)
}

/// [`rig`] with an `[identity]` section in `extra_toml`, its provider and reCAPTCHA reached through
/// `http` (WASM-009: the mocks of `idp_mock.rs`).
pub fn rig_with_identity(dir: std::path::PathBuf, extra_toml: &str, http: Arc<dyn crate::identity::client::Http>) -> Rig {
    rig_with_identity_on(engine_for(&dir, crate::backend::StateMode::PerCall), dir, extra_toml, http)
}

/// [`rig_with_identity`] on the engine given.
pub fn rig_with_identity_on(engine: Arc<dyn ProgramEngine>, dir: std::path::PathBuf, extra_toml: &str, http: Arc<dyn crate::identity::client::Http>) -> Rig {
    rig_full(engine, dir, extra_toml, crate::backend::StateMode::PerCall, Some(http))
}

/// [`rig`] as a **development** run with a development token secret (`unsafe_dev_token_secret`, WASM-013 R11):
/// the server accepts HS256 tokens minted with [`crate::dev::mint_dev_token`]. A release start refuses the secret.
pub fn rig_dev(dir: std::path::PathBuf, dev_secret: &str) -> Rig {
    rig_dev_on(engine_for(&dir, crate::backend::StateMode::PerCall), dir, dev_secret)
}

/// [`rig_dev`] on the engine given.
pub fn rig_dev_on(engine: Arc<dyn ProgramEngine>, dir: std::path::PathBuf, dev_secret: &str) -> Rig {
    rig_core(engine, dir, "", &format!("unsafe_dev_token_secret = {dev_secret:?}\n"), "", crate::backend::StateMode::PerCall, None, RunMode::Development)
}

fn rig_full(
    engine: Arc<dyn ProgramEngine>,
    dir: std::path::PathBuf,
    extra_toml: &str,
    state: crate::backend::StateMode,
    identity_http: Option<Arc<dyn crate::identity::client::Http>>,
) -> Rig {
    rig_core(engine, dir, extra_toml, "", "", state, identity_http, RunMode::Release)
}

/// [`rig`] for a Backend that desktop programs call (spec 117 T66): `allow_missing_origin` in `[server]`, so a
/// client that sends no `Origin` connects, and `auth_toml` in `[auth]`.
pub fn rig_for_desktop(dir: std::path::PathBuf, auth_toml: &str) -> Rig {
    let engine = engine_for(&dir, crate::backend::StateMode::PerCall);
    rig_core(engine, dir, auth_toml, "", "allow_missing_origin = true\n", crate::backend::StateMode::PerCall, None, RunMode::Release)
}

/// `top_toml` is written before the first table, `extra_toml` after `[auth]`.
fn rig_core(
    engine: Arc<dyn ProgramEngine>,
    dir: std::path::PathBuf,
    extra_toml: &str,
    top_toml: &str,
    server_toml: &str,
    state: crate::backend::StateMode,
    identity_http: Option<Arc<dyn crate::identity::client::Http>>,
    mode: RunMode,
) -> Rig {
    let serial = Serial::take();
    let cert = test_cert();
    let issuer = Arc::new(Issuer::new("https://idp.example.test/pool", "k1"));
    let jwks = StaticJwks::new(issuer.jwks());
    std::fs::write(dir.join("server-cert.pem"), &cert.cert_pem).unwrap();
    std::fs::write(dir.join("server-key.pem"), &cert.key_pem).unwrap();
    let config_text = format!(
        r#"
{top_toml}
[server]
listen = "127.0.0.1:0"
allowed_origins = ["{ORIGIN}"]
name = "test-backend"
{server_toml}
[tls]
cert_chain = "server-cert.pem"
private_key = "server-key.pem"
[auth]
issuer = ["{}"]
audiences = ["{AUDIENCE}"]
jwks_uri = "https://idp.example.test/pool/.well-known/jwks.json"
{extra_toml}
"#,
        issuer.issuer
    );
    let cfg = ServerConfig::from_toml(&config_text).expect("config");
    let resolved = cfg.resolve(mode, &dir).expect("resolve");
    let mut backend = Backend::load(&dir).expect("backend");
    backend.state = state;
    let iface = backend.interface.clone();
    let sink = MemorySink::new();
    let engine_name = engine.name();
    let server = crate::start(resolved, backend, Options { sink: Some(Arc::new(sink.clone())), fetcher: Some(jwks.clone()), identity_http, engine: Some(engine), insights_root: None }).expect("start");
    Rig { server, cert, issuer, jwks, sink, dir, iface, engine_name, _serial: serial }
}

// ── a raw client ──────────────────────────────────────────────────────────────

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_native_tls::TlsStream<tokio::net::TcpStream>>;

pub struct Raw {
    pub ws: Ws,
    /// The sealed channel, once `hello` has agreed it (WASM-003 R24): every later message is one sealed frame.
    pub sender: Option<cobolt_wire::seal::Sender>,
    pub receiver: Option<cobolt_wire::seal::Receiver>,
    /// Every WebSocket message in either direction, as a TLS-terminating proxy would read it: `(sent, text, bytes)`.
    pub wire: Vec<(bool, bool, Vec<u8>)>,}

impl Raw {
    /// Connect with an Origin header (None: send none).
    pub async fn connect(rig: &Rig, origin: Option<&str>) -> Result<Raw, String> {
        Self::connect_to(rig.server.addr, &rig.cert.cert_pem, origin).await
    }

    pub async fn connect_to(addr: std::net::SocketAddr, cert_pem: &str, origin: Option<&str>) -> Result<Raw, String> {
        let headers: Vec<_> = origin.iter().map(|o| ("Origin", *o)).collect();
        Self::connect_with(addr, cert_pem, &headers).await
    }

    /// Connect with these request headers besides the handshake's own (`Host` replaces it): what a proxy would send on.
    pub async fn connect_with(addr: std::net::SocketAddr, cert_pem: &str, headers: &[(&'static str, &str)]) -> Result<Raw, String> {
        let tcp = tokio::net::TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
        let connector = crate::tlsutil::connector(Some(cert_pem.as_bytes()))?;
        let tls = connector.connect("localhost", tcp).await.map_err(|e| format!("tls: {e}"))?;
        let mut req = format!("wss://localhost:{}/ws", addr.port()).into_client_request().map_err(|e| e.to_string())?;
        for (name, value) in headers {
            req.headers_mut().insert(*name, value.parse().unwrap());
        }
        let (ws, _) = tokio_tungstenite::client_async(req, tls).await.map_err(|e| format!("ws: {e}"))?;
        Ok(Raw { ws, sender: None, receiver: None, wire: Vec::new() })
    }

    pub async fn send(&mut self, v: Value) {
        self.send_text(&v.to_string()).await;
    }

    /// A message: sealed once the channel is agreed, plain text before it.
    pub async fn send_text(&mut self, text: &str) {
        match self.sender.as_mut() {
            Some(s) => {
                let frame = s.seal(text).expect("seal");
                self.wire.push((true, false, frame.clone()));
                self.ws.send(Message::Binary(frame.into())).await.expect("send");
            }
            None => {
                self.wire.push((true, true, text.as_bytes().to_vec()));
                self.ws.send(Message::text(text.to_string())).await.expect("send");
            }
        }
    }

    /// A text message with no sealing, whatever the state: what a peer that skipped the exchange would send.
    pub async fn send_plain(&mut self, text: &str) {
        self.ws.send(Message::text(text.to_string())).await.expect("send");
    }

    /// The next text frame as JSON (or None if the connection ended / timed out).
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            match tokio::time::timeout(std::time::Duration::from_secs(10), self.ws.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => {
                    self.wire.push((false, true, t.as_str().as_bytes().to_vec()));
                    return serde_json::from_str(t.as_str()).ok();
                }
                Ok(Some(Ok(Message::Binary(b)))) => {
                    self.wire.push((false, false, b.to_vec()));
                    let plain = self.receiver.as_mut()?.open(&b).ok()?;
                    return serde_json::from_str(&plain).ok();
                }
                Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) | Err(_) => return None,
                Ok(Some(Ok(_))) => continue,
            }
        }
    }

    pub async fn hello(&mut self, contract: &str) -> Value {
        self.hello_at(cobolt_wire::contract::PROTOCOL, contract).await
    }

    /// The `hello` exchange at `protocol`, with a fresh key pair and nonce; when the backend accepts, the channel is
    /// agreed and every later message is sealed. The reply is the backend's `hello` as JSON.
    pub async fn hello_at(&mut self, protocol: u32, contract: &str) -> Value {
        use cobolt_wire::seal::{decode_b64, encode_b64, establish, KeyPair, Role, KEY_LEN, NONCE_LEN};
        let keys = KeyPair::from_bytes(rand_bytes::<32>());
        let nonce = rand_bytes::<NONCE_LEN>();
        self.send(json!({"t": "hello", "protocol": protocol, "contract": contract, "client": "test", "key": encode_b64(&keys.public()), "nonce": encode_b64(&nonce)})).await;
        let reply = self.next().await.expect("hello reply");
        let peer = reply["key"].as_str().and_then(decode_b64::<KEY_LEN>).zip(reply["nonce"].as_str().and_then(decode_b64::<NONCE_LEN>));
        if let (Some((key, peer_nonce)), Some("ok" | "warn")) = (peer, reply["accepted"].as_str()) {
            let (s, r) = establish(Role::Client, protocol, &keys, &nonce, &key, &peer_nonce).expect("establish").split();
            self.sender = Some(s);
            self.receiver = Some(r);
        }
        reply
    }

    pub async fn auth(&mut self, token: &str) -> Value {
        self.send(json!({"t": "auth", "token": token})).await;
        self.next().await.expect("auth reply")
    }

    /// Call with raw JSON texts (the argument payloads are embedded as given).
    pub async fn call(&mut self, id: u64, program: &str, args: &[(&str, &str)], returning: bool) -> Value {
        let args_json: Vec<String> = args.iter().map(|(m, j)| format!("{{\"mode\":\"{m}\",\"json\":{j}}}")).collect();
        let text = format!("{{\"t\":\"call\",\"id\":{id},\"program\":{},\"args\":[{}],\"returning\":{returning}}}", serde_json::to_string(program).unwrap(), args_json.join(","));
        self.send_text(&text).await;
        self.next().await.expect("call reply")
    }
}

pub fn class(v: &Value) -> String {
    v.get("class").and_then(|c| c.as_str()).unwrap_or("").to_string()
}

pub fn code(v: &Value) -> u64 {
    v.get("code").and_then(|c| c.as_u64()).unwrap_or(0)
}

pub fn kinds(v: &BTreeMap<String, usize>) -> String {
    format!("{v:?}")
}

// ── an RSA identity provider ──────────────────────────────────────────────────
//
// Cognito, Keycloak and Entra sign with RS256. Signing with a 2048-bit key in a
// debug build takes a good part of a second, so the tests that need it are few.

pub struct RsaIssuer {
    pub issuer: String,
    pub kid: String,
    key_pem: String,
    public: rsa::PublicKey,
}

impl RsaIssuer {
    pub fn new(issuer: &str, kid: &str) -> Self {
        use rsa::pkcs8::DecodePrivateKey;
        let key_pem = test_cert().key_pem;
        let private = rsa::PrivateKey::from_pkcs8_pem(&key_pem).expect("the test key");
        RsaIssuer { issuer: issuer.to_string(), kid: kid.to_string(), key_pem, public: rsa::PublicKey::from(&private) }
    }

    pub fn jwks(&self) -> String {
        use rsa::traits::PublicKeyParts;
        json!({"keys": [{"kty": "RSA", "alg": "RS256", "use": "sig", "kid": self.kid,
                         "n": URL_SAFE_NO_PAD.encode(self.public.n_bytes()),
                         "e": URL_SAFE_NO_PAD.encode(self.public.e_bytes())}]})
        .to_string()
    }

    pub fn mint(&self, claims: &Value) -> String {
        let mut h = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
        h.kid = Some(self.kid.clone());
        jsonwebtoken::encode(&h, claims, &jsonwebtoken::EncodingKey::from_rsa_pem(self.key_pem.as_bytes()).expect("rsa key")).expect("sign")
    }
}

// ── a TCP proxy that can lose the connection on command ──────────────────────
//
// TLS runs end to end through it; it only moves bytes, so a test can cut a
// connection at the moment it chooses, or swallow what the server says so that
// a call that ran never reports back.

use std::sync::atomic::{AtomicU8, Ordering};

pub const PROXY_FORWARD: u8 = 0;
/// Bytes from the server are discarded (the client never hears the answer).
pub const PROXY_SWALLOW_REPLIES: u8 = 1;
/// New connections are closed at once.
pub const PROXY_REFUSE: u8 = 2;

pub struct Proxy {
    pub addr: std::net::SocketAddr,
    mode: Arc<AtomicU8>,
    kill: Arc<tokio::sync::watch::Sender<u64>>,
    /// When each connection reached the proxy, refused ones included (WASM-003 R25: the attempts).
    accepted: Arc<Mutex<Vec<std::time::Instant>>>,
    _thread: std::thread::JoinHandle<()>,
}

impl Proxy {
    pub fn start(target: std::net::SocketAddr) -> Proxy {
        let mode = Arc::new(AtomicU8::new(PROXY_FORWARD));
        let (kill_tx, kill_rx) = tokio::sync::watch::channel(0u64);
        let kill = Arc::new(kill_tx);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (m2, k2) = (mode.clone(), kill_rx);
        let accepted = Arc::new(Mutex::new(Vec::new()));
        let a2 = accepted.clone();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let _ = ready_tx.send(listener.local_addr().unwrap());
                loop {
                    let Ok((client, _)) = listener.accept().await else { continue };
                    a2.lock().unwrap().push(std::time::Instant::now());
                    if m2.load(Ordering::SeqCst) == PROXY_REFUSE {
                        drop(client);
                        continue;
                    }
                    let Ok(server) = tokio::net::TcpStream::connect(target).await else { continue };
                    let (cr, cw) = client.into_split();
                    let (sr, sw) = server.into_split();
                    // A connection made after a kill must not feel it: mark the current version as seen.
                    let mut up = k2.clone();
                    up.borrow_and_update();
                    let mut down = k2.clone();
                    down.borrow_and_update();
                    tokio::spawn(pump(cr, sw, m2.clone(), false, up));
                    tokio::spawn(pump(sr, cw, m2.clone(), true, down));
                }
            });
        });
        let addr = ready_rx.recv().unwrap();
        Proxy { addr, mode, kill, accepted, _thread: thread }
    }

    /// When each connection reached the proxy so far.
    pub fn accepted(&self) -> Vec<std::time::Instant> {
        self.accepted.lock().unwrap().clone()
    }

    pub fn set(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
    }

    /// Close every connection that goes through the proxy now.
    pub fn kill_all(&self) {
        self.kill.send_modify(|v| *v += 1);
    }
}

async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mode: Arc<AtomicU8>,
    server_to_client: bool,
    mut kill: tokio::sync::watch::Receiver<u64>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        tokio::select! {
            _ = kill.changed() => break,
            n = from.read(&mut buf) => {
                let n = n.unwrap_or(0);
                if n == 0 { break; }
                if server_to_client && mode.load(Ordering::SeqCst) == PROXY_SWALLOW_REPLIES { continue; }
                if to.write_all(&buf[..n]).await.is_err() { break; }
            }
        }
    }
    let _ = to.shutdown().await;
}

/// A plain HTTPS GET over TLS (the download address), returning status and body.
pub fn https_get(addr: std::net::SocketAddr, cert_pem: &str, path: &str, range_from: Option<u64>) -> Option<(u16, Vec<u8>)> {
    use std::io::{Read, Write};
    let mut b = native_tls::TlsConnector::builder();
    b.add_root_certificate(native_tls::Certificate::from_pem(cert_pem.as_bytes()).ok()?);
    let c = b.build().ok()?;
    let tcp = std::net::TcpStream::connect(addr).ok()?;
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(10))).ok()?;
    let mut s = c.connect("localhost", tcp).ok()?;
    let range = range_from.map(|n| format!("Range: bytes={n}-\r\n")).unwrap_or_default();
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\n{range}Connection: close\r\n\r\n").ok()?;
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some((status, raw[split + 4..].to_vec()))
}

/// `N` random bytes for a test key or nonce.
pub fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("random");
    b
}

/// The line a suite prints about its engine (spec 114 T8): which engine ran it, which this build has, and how
/// long a rig took to start. A suite run with `PRC_TEST_ENGINE=<name>` names that engine here.
pub fn print_engine_block(suite: &str, rig: &Rig, started: std::time::Duration) {
    let known = engine_names();
    println!("=== {suite} ENGINE ===");
    println!("engine: {} (PRC_TEST_ENGINE: {}; engines of this build: {})", rig.engine_name(), std::env::var("PRC_TEST_ENGINE").unwrap_or_else(|_| "not set".into()), known.join(", "));
    println!("rig: started in {:.1} ms", started.as_secs_f64() * 1000.0);
    assert_eq!(rig.engine_name(), selected_engine_name(), "the rig runs on the engine the suite selected");
}
