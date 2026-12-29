// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Packaging a project to install on a server** (spec 113): one function, [`package_web`], that the IDE, `rcrun package` and the
//! MCP tool all call. It checks the project, builds the page and the Backend through the paths the Build already has, makes
//! the production `backend.toml`, runs the new Backend with `--check` against it, and writes **exactly two files** into the
//! folder it is given: `<name>.zip` (what the running application reads) and the install script of the system it is for
//! (`<name>-install.sh`, or `<name>-install.ps1` on Windows).
//!
//! The system is the machine's own unless [`PackageOptions::system`] names another (spec 115): the Backend in the zip is then
//! the application's payload joined to **that system's** runner, which is verified against the list the installer brought
//! and never made on this machine; Prove runs the same payload on this machine's own runner (the "twin"), since the file
//! for the other system cannot run here, and the notes of the result say so.
//!
//! ```text
//! <name>.zip
//!   web/                the bundle, without hosting/ (the deployment kit has no place on a server that is installed)
//!   bin/<exe>           the Backend, and bin/sbom.cdx.json
//!   backend.toml        production: made from backend/backend.toml of the project (see [`production_config`])
//!   data/               the project's data/, only a seed for a first install
//!   assets/KB/          the project's Application Knowledge Base, when it has one
//!   insights/<id>/      each insight's published versions and its target.toml (spec 117 T59, crate::insight_deploy)
//!   web/insights/<id>/  each version's page and live.json
//!   LICENSE  NOTICE  NOTICE-RUNTIME.txt
//! ```
//!
//! A **Desktop or Mobile** project's package is its Backend alone (spec 117 M15): the application is installed on people's
//! own computers and devices, and calls the server. The zip is the same without the page, and without the insights'
//! pages, which the application carries. For a Desktop project `web/` holds one small page with the project's name; for
//! a Mobile one there is no `web/`, and the server answers the Backend's own paths only (spec 127). A phone's
//! application carries the address it calls, so that address is checked first ([`mobile_address`]).
//!
//! Nothing is written into the chosen folder until everything else has succeeded: a refusal or a failure leaves it as it was.
//! The text of a refusal is English, like every report of the tools; the IDE says the rest in the developer's language.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use cobolt_compiler::backend_build::{BackendBuildOptions, BackendTarget};
use cobolt_compiler::backend_module::RunnerFiles;
use cobolt_compiler::backend_runners::{CurlFetch, Fetch, Os, RunnerError, RunnerManifest, RunnerSource, System, RUNNER_DIR_ENV};
use cobolt_compiler::project_kind::ProjectKind;
use cobolt_compiler::CompilerError;
use cobolt_web_bundle::install::{readme, BackendFacts, Install, Lang, Readme, ReadmeFolder};
/// Who calls the packaged Backend: the site beside it, or an application installed elsewhere.
pub use cobolt_web_bundle::install::Serves;
/// What a caller reads of a package of every system: a system left out and why, and the operating system of a folder.
pub use cobolt_web_bundle::install::{Missing, TargetOs};
/// The installer of a package, for a window that runs it (spec 120: the IDE's Install on This Computer).
pub use cobolt_web_bundle::install as installer;
use toml_edit::{Array, DocumentMut, Item, Value};

use super::{BuildProfile, WebBuildError, WebBuildRequest};

/// What a package is asked to be, besides the project: the language of the script and the system it is for. `Default` is
/// the package of this machine's own system, in English, as it has always been made.
#[derive(Debug, Clone, Default)]
pub struct PackageOptions {
    /// The language code of the script (`en es pt ja zh fr`; `jp` and `cn` are read too; any other is English).
    pub lang: String,
    /// The system the package is for; `None`, or this machine's own, is the package of this machine (the code path that
    /// reads no list of runners, no cache and no network).
    pub system: Option<System>,
    /// A folder holding the runner of that system (`--runner-dir`); [`RUNNER_DIR_ENV`] names one when this is `None`.
    pub runner_dir: Option<PathBuf>,
    /// The caller was told to download the runner when it is not on this machine (`--fetch-runner`). Never set on the
    /// caller's own initiative (spec 115 R8).
    pub fetch_runner: bool,
    /// The version of the release these programs belong to: it names the runner's cache and its download. Not read for
    /// this machine's own system.
    pub version: String,
    /// The folder a verified runner is kept in (`<it>/runners/<version>/<system>/`); `None` is the folder the Build keeps
    /// its builds in.
    pub cache_root: Option<PathBuf>,
    /// The folder an every-system package ([`package_web_all`]) is written into (spec 122); `None` is
    /// `<project>/dist/backend`. [`check_destination`] says which folders it may be.
    pub to: Option<PathBuf>,
}

/// The operating system of a package's script: the system's, or this machine's.
fn target_os(system: Option<System>) -> TargetOs {
    match system.map(|s| s.os) {
        Some(Os::Linux) => TargetOs::Linux,
        Some(Os::MacOs) => TargetOs::MacOs,
        Some(Os::Windows) => TargetOs::Windows,
        None => TargetOs::host(),
    }
}

/// A scratch folder that goes away when it is dropped, on the way out of a refusal as much as after a success.
struct Scratch(PathBuf);

impl Scratch {
    fn new(what: &str) -> Result<Self, String> {
        scratch_dir(what).map(Self)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One step of the packaging, for the progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The project's settings, checked before anything is built or written.
    Check,
    /// The complete Web Build (the page).
    Page,
    /// The Backend's executable.
    Backend,
    /// The new Backend started with `--check` against the production settings.
    Prove,
    /// The zip.
    Zip,
    /// The install script.
    Script,
    /// Both files are in the chosen folder.
    Done,
}

impl Step {
    /// What the step does, in English, for the tools' own reports (the IDE says it in the developer's language).
    pub fn label(self) -> &'static str {
        match self {
            Step::Check => "checking the project's settings",
            Step::Page => "building the page",
            Step::Backend => "building the Backend (the first time it compiles the platform and takes longer)",
            Step::Prove => "starting the Backend with the production settings, to check them",
            Step::Zip => "writing the zip",
            Step::Script => "writing the install script",
            Step::Done => "done",
        }
    }

    /// A stable word for each step (the IDE maps it to its own text).
    pub fn key(self) -> &'static str {
        match self {
            Step::Check => "check",
            Step::Page => "page",
            Step::Backend => "backend",
            Step::Prove => "prove",
            Step::Zip => "zip",
            Step::Script => "script",
            Step::Done => "done",
        }
    }
}

/// Why a package was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageError {
    /// The project's settings cannot give an installation: the text names the setting and where to set it.
    Refused(String),
    /// A tool failed (the build, the Backend, the disk).
    Failed(String),
}

impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackageError::Refused(why) | PackageError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for PackageError {}

/// How the Backend of a package was made (spec 114 R13, R16): which engine, why Cargo when it was Cargo, and the time of each phase.
#[derive(Debug, Clone, PartialEq)]
pub struct BackendMade {
    pub engine: cobolt_compiler::backend_module::BackendEngine,
    /// Why the Build took the Cargo path, one line per reason, as the Build words them (empty for the module path).
    pub reasons: Vec<String>,
    /// The Build's phases with their milliseconds, in order.
    pub phases: Vec<(String, u128)>,
}

/// What a package is, once made.
#[derive(Debug, Clone, PartialEq)]
pub struct Packaged {
    pub zip: PathBuf,
    pub script: PathBuf,
    pub zip_bytes: u64,
    /// The SHA-256 of the zip, the one the script checks.
    pub sha256: String,
    pub files_in_zip: usize,
    /// The package carries a Backend (a project with none gets the site only).
    pub has_backend: bool,
    /// Who calls the Backend: the site, or an application (a Desktop or Mobile project's package has no site).
    pub serves: Serves,
    /// The system the package is for; `None` only on a machine the release has no system for.
    pub system: Option<System>,
    /// The Backend's executable in the zip was started on this machine. `false` for a package for another system that
    /// carries a Backend: Prove started its twin (this machine's runner with the same payload), not the file shipped.
    pub executable_run: bool,
    /// The page's Backend address is `wss://`: the script asks for a certificate and a key.
    pub wss: bool,
    /// The secrets the Backend reads, by name; the script wants each in its environment file.
    pub required_secrets: Vec<String>,
    /// How the Backend was made; `None` for a project with no Backend.
    pub backend: Option<BackendMade>,
    /// Things the developer should know that did not stop the package.
    pub notes: Vec<String>,
    /// Seconds each step took, in order.
    pub timings: Vec<(Step, f64)>,
    pub seconds: f64,
}

impl Packaged {
    /// The one command that installs, as the script's own usage shows it.
    pub fn command(&self) -> String {
        let name = self.script.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let secrets = !self.required_secrets.is_empty();
        if name.ends_with(".ps1") {
            let wss = if self.wss { " -Cert FILE -Key FILE" } else { "" };
            let env = if secrets { " -EnvFile FILE" } else { "" };
            format!("powershell -ExecutionPolicy Bypass -File .\\{name} -NginxDir <nginx folder>{wss}{env}")
        } else {
            let wss = if self.wss { " --cert FILE --key FILE" } else { "" };
            let env = if secrets { " --env-file FILE" } else { "" };
            format!("sudo bash ./{name} <nginx folder>{wss}{env}")
        }
    }
}

// ───────────────────────────── the production settings ─────────────────────────────

/// The Backend's settings as a server runs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Production {
    /// The text of the production `backend.toml`.
    pub text: String,
    /// `[server] listen`, as the project set it (loopback).
    pub listen: String,
    /// The page's Backend address is `wss://`.
    pub uses_wss: bool,
    /// The origin added to `allowed_origins` (the page's own, from `backend_url`).
    pub origin: String,
    /// The name nginx answers to: the host of `backend_url`.
    pub server_name: String,
    /// The names the Backend reads as `env:NAME`.
    pub required_secrets: Vec<String>,
    /// `[auth] own_sessions = true`: the application checks its own sessions and the Backend accepts no token (spec 121).
    pub own_sessions: bool,
    /// `[identity]`: the Backend signs its users in itself, at `/auth/`.
    pub identity: bool,
    /// The `sql-connections.toml` the Backend reads beside `backend.toml` (BUG-032); `None` when the project has no SQL connection.
    pub sql_connections: Option<String>,
}

struct BackendUrl {
    secure: bool,
    host: String,
    port: Option<u16>,
}

fn is_loopback(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    h == "localhost" || h == "::1" || h == "0.0.0.0" || h == "::" || h.starts_with("127.")
}

/// `host:port` or `[v6]:port`, split.
fn split_host_port(s: &str) -> (String, Option<u16>) {
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            return (format!("[{host}]"), tail.strip_prefix(':').and_then(|p| p.parse().ok()));
        }
    }
    match s.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h.to_owned(), p.parse().ok()),
        _ => (s.to_owned(), None),
    }
}

fn parse_backend_url(url: &str) -> Result<BackendUrl, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("[web] backend_url is empty, so the page has no Backend to reach. Set it in Web Settings to the public address, for example wss://app.example.com/ws".into());
    }
    let (secure, rest) = if let Some(r) = url.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err(format!("[web] backend_url = \"{url}\" does not begin with wss:// or ws://. Set it in Web Settings, for example wss://app.example.com/ws"));
    };
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = split_host_port(authority);
    if host.is_empty() {
        return Err(format!("[web] backend_url = \"{url}\" names no host. Set it in Web Settings, for example wss://app.example.com/ws"));
    }
    if is_loopback(&host) {
        return Err(format!(
            "[web] backend_url = \"{url}\" points at the computer of whoever opens the page. In an installation it is the public address nginx answers on: set it in Web Settings, for example wss://app.example.com/ws"
        ));
    }
    Ok(BackendUrl { secure, host, port })
}

impl BackendUrl {
    /// The origin of the page: `https://host[:port]` for `wss://`, `http://…` for `ws://` (a default port left out).
    fn origin(&self) -> String {
        let (scheme, default) = if self.secure { ("https", 443) } else { ("http", 80) };
        match self.port {
            Some(p) if p != default => format!("{scheme}://{}:{p}", self.host),
            _ => format!("{scheme}://{}", self.host),
        }
    }
}

/// Every string of the document, each handed to `f`; a `Some` it returns replaces the string.
fn strings_mut(item: &mut Item, f: &mut dyn FnMut(&str) -> Option<String>) {
    match item {
        Item::Value(v) => value_strings_mut(v, f),
        Item::Table(t) => {
            for (_, i) in t.iter_mut() {
                strings_mut(i, f);
            }
        }
        Item::ArrayOfTables(a) => {
            for t in a.iter_mut() {
                for (_, i) in t.iter_mut() {
                    strings_mut(i, f);
                }
            }
        }
        Item::None => {}
    }
}

fn value_strings_mut(v: &mut Value, f: &mut dyn FnMut(&str) -> Option<String>) {
    let replacement = if let Value::String(s) = &*v { f(s.value()) } else { None };
    if let Some(new) = replacement {
        *v = Value::from(new);
        return;
    }
    match v {
        Value::Array(a) => {
            for x in a.iter_mut() {
                value_strings_mut(x, f);
            }
        }
        Value::InlineTable(t) => {
            for (_, x) in t.iter_mut() {
                value_strings_mut(x, f);
            }
        }
        _ => {}
    }
}

fn secrets_of(doc: &DocumentMut) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut probe = doc.clone();
    strings_mut(probe.as_item_mut(), &mut |s| {
        if let Some(name) = s.strip_prefix("env:") {
            let name = name.trim();
            if !name.is_empty() {
                found.insert(name.to_owned());
            }
        }
        None
    });
    found.into_iter().collect()
}

/// Make the production `backend.toml` from the project's own `source` (its text; `label` names it in a refusal) and the page's
/// `backend_url`. The project's comments and key order stay; the origin of `backend_url` joins `[server] allowed_origins`, once.
///
/// A refusal names the setting and where to set it. What the Backend itself refuses in a release start (an `unsafe_…` setting,
/// a secret written by value) is not repeated here: [`prove`] runs the Backend's own check.
pub fn production_config(source: &str, label: &str, backend_url: &str) -> Result<Production, String> {
    production_config_for(source, label, backend_url, Serves::Site)
}

/// Why a Mobile project's `[mobile] backend_url` is not one a phone can call once the Backend is on a server (spec 127 R6).
/// [`std::fmt::Display`] says it in English, for the tools; the IDE says it in the developer's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressProblem {
    /// There is none.
    Missing,
    /// Not `wss://`.
    NotSecure(String),
    /// Its host is this computer, or an address of a private network.
    Private(String),
    /// Its host is not a name or an IPv4 address, which is what the installer takes.
    Host(String),
    /// Its path is not `/ws`, where the installed Backend answers.
    Path(String),
}

impl std::fmt::Display for AddressProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let set = "Set it in Project Settings, Backend address, for example wss://app.example.com/ws, then build the application and package again";
        match self {
            AddressProblem::Missing => write!(f, "[mobile] backend_url is empty: the application carries the address of the server it calls, and it has none. {set}"),
            AddressProblem::NotSecure(url) => write!(f, "[mobile] backend_url = \"{url}\" does not begin with wss://, and a phone's application calls an installed Backend over an encrypted connection only. {set}"),
            AddressProblem::Private(host) => write!(f, "[mobile] backend_url names {host}, which is this computer or an address of a private network: a phone outside it cannot reach it. {set}"),
            AddressProblem::Host(url) => write!(f, "[mobile] backend_url = \"{url}\" does not name its server by a name or an IPv4 address. {set}"),
            AddressProblem::Path(url) => write!(f, "[mobile] backend_url = \"{url}\" does not end with /ws, where the installed Backend answers. {set}"),
        }
    }
}

/// `host` is this computer, or only means something inside one network.
fn is_private_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() {
        let [a, b, ..] = ip.octets();
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || (a == 100 && (64..128).contains(&b));
    }
    h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local")
}

/// The server a Mobile application calls and its port, when it is not 443; or why a phone could not call it.
pub fn mobile_address(backend_url: &str) -> Result<(String, Option<u16>), AddressProblem> {
    let url = backend_url.trim();
    if url.is_empty() {
        return Err(AddressProblem::Missing);
    }
    let secure = url.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("wss://"));
    if !secure {
        return Err(AddressProblem::NotSecure(url.to_owned()));
    }
    let rest = &url[6..];
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (host, port) = split_host_port(authority);
    if is_loopback(&host) || is_private_host(&host) {
        return Err(AddressProblem::Private(host));
    }
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Err(AddressProblem::Host(url.to_owned()));
    }
    if path.split(['?', '#']).next().unwrap_or("").trim_end_matches('/') != "/ws" {
        return Err(AddressProblem::Path(url.to_owned()));
    }
    Ok((host.to_ascii_lowercase(), port.filter(|p| *p != 443)))
}

/// **Package Project** makes an install package for a server: always of a Web project, and of a Mobile one with a Backend
/// (spec 127 R1). A Desktop project's Backend is packaged when it is asked for; the rest get the zip of their sources.
pub fn packs_for_a_server(kind: ProjectKind, project_dir: &Path) -> bool {
    match kind {
        ProjectKind::Web => true,
        ProjectKind::Mobile => project_dir.join("backend").join("exports.toml").is_file(),
        ProjectKind::Desktop => false,
    }
}

/// The origins the web view of a mobile application gives (`cobolt-mobile-shell`): iOS, then Android's two.
const MOBILE_ORIGINS: [&str; 3] = ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

/// [`production_config`] for a Backend called by the site it is installed with, or by an application: a Desktop
/// application sends no `Origin`, so `allow_missing_origin` is turned on unless the project says it; a Mobile one gives
/// its web view's.
pub fn production_config_for(source: &str, label: &str, backend_url: &str, serves: Serves) -> Result<Production, String> {
    let url = parse_backend_url(backend_url)?;
    let mut doc: DocumentMut = source.parse().map_err(|e| format!("{label} is not valid TOML: {e}"))?;

    let listen = doc.get("server").and_then(|s| s.get("listen")).and_then(Item::as_str).map(str::to_owned);
    let Some(listen) = listen else {
        return Err(format!("{label} has no [server] listen. Set it to a loopback address, for example listen = \"127.0.0.1:8443\": nginx faces the network and hands the Backend what it needs"));
    };
    let (listen_host, listen_port) = split_host_port(&listen);
    if !is_loopback(&listen_host) || listen_host == "0.0.0.0" || listen_host == "::" || listen_port.is_none() {
        return Err(format!(
            "{label}: [server] listen = \"{listen}\" is not a loopback address with a port. This package installs behind nginx: set listen = \"127.0.0.1:8443\" and nginx will be the one that faces the network"
        ));
    }
    if doc.get("tls").is_some() {
        return Err(format!("{label} has a [tls] section. This package installs behind nginx, which ends TLS: remove [tls] and give the certificate and key to the install script instead"));
    }
    if doc.get("auth").is_none() && doc.get("identity").is_none() {
        return Err(format!(
            "{label} has neither [auth] (issuer and audiences of the tokens the Backend accepts) nor [identity] (its own sign-in). A Backend that anyone may call is not installed: set one of them in {label} — or, when the application signs its users in itself and every program in backend/exports.toml is public and checks the session, say so with [auth] own_sessions = true"
        ));
    }
    if doc.get("auth").and_then(|a| a.get("local_os_user")).and_then(Item::as_bool).unwrap_or(false) {
        return Err(format!(
            "{label} says [auth] local_os_user = true: a call with no token runs as the computer's own user. This package installs behind nginx, which hands the Backend everyone's calls from the server itself, so the setting has no place there: remove it, and name the issuer and audiences of the tokens in [auth], or set [identity]"
        ));
    }
    let own_sessions = doc.get("auth").and_then(|a| a.get("own_sessions")).and_then(Item::as_bool).unwrap_or(false);

    let origin = url.origin();
    if doc.get("server").and_then(Item::as_table_like).is_none() {
        return Err(format!("{label}: [server] is not a table"));
    }
    let server = doc.get_mut("server").and_then(Item::as_table_like_mut).expect("checked above");
    let callers: &[&str] = match serves {
        Serves::Site => &[origin.as_str()],
        Serves::Desktop => &[],
        Serves::Mobile => &MOBILE_ORIGINS,
    };
    if serves == Serves::Desktop {
        server.entry("allow_missing_origin").or_insert(Item::Value(Value::from(true)));
    }
    if server.contains_key("allowed_origins") || !callers.is_empty() {
        let entry = server.entry("allowed_origins").or_insert(Item::Value(Value::Array(Array::new())));
        let Some(list) = entry.as_array_mut() else {
            return Err(format!("{label}: [server] allowed_origins is not a list of origins"));
        };
        for caller in callers {
            if !list.iter().any(|v| v.as_str() == Some(caller)) {
                list.push(*caller);
            }
        }
    }

    let required_secrets = secrets_of(&doc);
    let header = format!(
        "# Made by PowerRustCOBOL AI (Package) from {label}, for the server this package installs on.\n# The install script keeps a copy of the file that was there before it replaces it.\n"
    );
    Ok(Production {
        text: format!("{header}{doc}"),
        listen,
        uses_wss: url.secure,
        origin,
        server_name: url.host.clone(),
        required_secrets,
        own_sessions,
        identity: doc.get("identity").is_some(),
        sql_connections: None,
    })
}

/// The project's SQL connections in the package of its Backend: the file, the user and the password of each database server
/// among what the installer asks for, and a note for a SQLite file that the package does not carry.
fn add_sql_connections(production: &mut Production, app: &str, connections: &[cobolt_forms::connections::SqlConnection]) -> Vec<String> {
    use cobolt_forms::connections::sql_env_var;
    production.sql_connections = cobolt_compiler::packaged_sql_connections_toml(app, connections);
    let mut notes = Vec::new();
    for c in connections {
        if !matches!(c.backend.trim().to_ascii_lowercase().as_str(), "" | "sqlite") {
            production.required_secrets.extend(["USER", "PASSWORD"].map(|part| sql_env_var(app, &c.name, part)));
        } else if !c.path.replace('\\', "/").trim_start_matches("./").starts_with("data/") {
            notes.push(format!(
                "The SQL connection {} opens {}, which is not in the project's data folder, so the package does not carry it: say where it is on the server in sql-connections.toml, beside backend.toml.",
                c.name, c.path
            ));
        }
    }
    notes
}

/// What stands in for every secret while the settings are checked: "harmless" four times over, in hexadecimal, so that it is
/// also a 32-byte key, as `identity.cookie_key` must be (BUG-029).
const STAND_IN: &str = "6861726d6c6573736861726d6c6573736861726d6c6573736861726d6c657373";

/// Run the packaged Backend with `--check` against `production`, in a folder of its own, and return the address it would listen
/// on. Every `env:NAME` the settings read is given a harmless value in the **child's** environment only, and every `file:PATH`
/// a file of its own in that folder, so the check proves the settings and reads nothing of this computer's.
pub fn prove(production: &Production, backend_exe: &Path) -> Result<String, String> {
    let work = scratch_dir("prove")?;
    let result = (|| {
        let mut doc: DocumentMut = production.text.parse().map_err(|e| format!("the production settings are not valid TOML: {e}"))?;
        let mut n = 0;
        strings_mut(doc.as_item_mut(), &mut |s| {
            let path = s.strip_prefix("file:")?;
            if path.trim().is_empty() {
                return None;
            }
            n += 1;
            let name = format!("secret-{n}.txt");
            std::fs::write(work.join(&name), STAND_IN).ok()?;
            Some(format!("file:{name}"))
        });
        std::fs::write(work.join("backend.toml"), doc.to_string()).map_err(|e| format!("cannot write the settings to check: {e}"))?;
        let mut cmd = Command::new(backend_exe);
        cmd.args(["--check", "--config", "backend.toml"]).current_dir(&work);
        for name in &production.required_secrets {
            cmd.env(name, STAND_IN);
        }
        let out = cmd.output().map_err(|e| format!("cannot run {}: {e}", backend_exe.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            let why = stderr.trim();
            return Err(format!("the Backend does not accept the production settings:\n{}", if why.is_empty() { stdout.trim() } else { why }));
        }
        stdout
            .lines()
            .find_map(|l| l.strip_prefix("configuration ok:"))
            .and_then(|l| l.split(" on ").nth(1))
            .and_then(|l| l.split(" (").next())
            .map(|a| a.trim().to_owned())
            .ok_or_else(|| format!("the Backend's check said something unexpected: {}", stdout.trim()))
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

// ───────────────────────────── the zip ─────────────────────────────

/// One file of the zip: its name in it, its bytes' source and its mode.
struct Entry {
    name: String,
    source: Source,
    mode: u32,
}

enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

fn walk_files(base: &Path, dir: &Path, skip: &dyn Fn(&str) -> bool, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
        if skip(&rel) {
            continue;
        }
        if p.is_dir() {
            walk_files(base, &p, skip, out)?;
        } else {
            out.push((rel, p));
        }
    }
    Ok(())
}

/// Write the zip: entries in name order, a fixed time and fixed modes, so the same inputs give the same bytes.
fn write_zip(path: &Path, mut entries: Vec<Entry>) -> Result<(u64, String, usize), String> {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, DateTime};
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let file = std::fs::File::create(path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let count = entries.len();
    for e in entries {
        let bytes = match e.source {
            Source::Bytes(b) => b,
            Source::Path(p) => std::fs::read(&p).map_err(|err| format!("cannot read {}: {err}", p.display()))?,
        };
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(DateTime::default())
            .unix_permissions(e.mode)
            // The zip is unpacked on a Linux or macOS server whatever machine made it. The zip crate marks an entry
            // as made on DOS when it runs on Windows, and `unzip` then ignores the permissions: the Backend would
            // arrive without its executable bit. Say Unix on every host (which also makes the bytes the same on all).
            .system(zip::System::Unix)
            .large_file(bytes.len() as u64 >= 0xFFFF_FFFF);
        zip.start_file(e.name.as_str(), opts).map_err(|err| format!("zip: {}: {err}", e.name))?;
        zip.write_all(&bytes).map_err(|err| format!("zip: {}: {err}", e.name))?;
    }
    let mut writer = zip.finish().map_err(|e| format!("zip: {e}"))?;
    writer.flush().map_err(|e| format!("zip: {e}"))?;
    drop(writer);
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read back {}: {e}", path.display()))?;
    Ok((bytes.len() as u64, cobolt_web_bundle::hash::sha256_hex(&bytes), count))
}

fn scratch_dir(what: &str) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("prc-package-{what}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// The name a file of the package starts with: the project's name with what a file name cannot hold made a dash.
pub fn file_stem(project: &str) -> String {
    let mut s: String = project.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.') { c } else { '-' }).collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches(|c| c == '-' || c == '.').to_owned();
    if s.is_empty() {
        "app".into()
    } else {
        s
    }
}

/// The names of the two files a package of `project` is: the zip and the install script of the system it is for (`None`, or
/// the machine's own, is the script of the system this runs on).
pub fn file_names(project: &str, system: Option<System>) -> [String; 2] {
    let stem = file_stem(project);
    [format!("{stem}.zip"), format!("{stem}-install.{}", target_os(system).script_ext())]
}

/// The Backend's twin for Prove: the payload of `target_exe` (the executable of another system) joined to **this machine's**
/// runner, in `work`. The file for the other system cannot run here; the twin is what proves the settings and the module.
fn twin_of(target_exe: &Path, runner_path: &Path, work: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(target_exe).map_err(|e| format!("cannot read {}: {e}", target_exe.display()))?;
    let payload = cobolt_program_package::locate(&bytes).map_err(|e| format!("the Backend built for the other system holds no payload: {e}"))?;
    let runner = std::fs::read(runner_path).map_err(|e| format!("cannot read {}: {e}", runner_path.display()))?;
    let name = format!("twin-backend{}", System::host().map(System::exe_suffix).unwrap_or(""));
    let joined = cobolt_program_package::embed(&runner, payload, &name).map_err(|e| format!("cannot join the payload to this machine's runner: {e}"))?;
    let twin = work.join(&name);
    cobolt_program_package::write_executable(&twin, &joined).map_err(|e| format!("cannot write {}: {e}", twin.display()))?;
    Ok(twin)
}

/// Everything the zip holds, from the project's folder, the bundle, the Backend and the production settings.
fn zip_entries(project_dir: &Path, bundle: &Path, backend: Option<(&Path, &Production)>, insights: &crate::insight_deploy::Deployment) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut files = Vec::new();
    // The deployment kit (`hosting/`) is for hosting the files somewhere else: an installed server has no use for it; a source map is a debug file.
    walk_files(bundle, bundle, &|rel| rel == "hosting" || rel.ends_with(".map"), &mut files).map_err(|e| format!("cannot read the bundle {}: {e}", bundle.display()))?;
    for (rel, path) in files {
        entries.push(Entry { name: format!("web/{rel}"), source: Source::Path(path), mode: 0o644 });
    }
    if let Some((exe, production)) = backend {
        let exe_name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        entries.push(Entry { name: format!("bin/{exe_name}"), source: Source::Path(exe.to_path_buf()), mode: 0o755 });
        if let Some(sbom) = exe.parent().map(|d| d.join("sbom.cdx.json")).filter(|p| p.is_file()) {
            entries.push(Entry { name: "bin/sbom.cdx.json".into(), source: Source::Path(sbom), mode: 0o644 });
        }
        entries.push(Entry { name: "backend.toml".into(), source: Source::Bytes(production.text.clone().into_bytes()), mode: 0o644 });
        if let Some(text) = &production.sql_connections {
            entries.push(Entry { name: cobolt_compiler::SQL_CONNECTIONS_FILE.into(), source: Source::Bytes(text.clone().into_bytes()), mode: 0o644 });
        }
        let mut data = Vec::new();
        let data_dir = project_dir.join("data");
        if data_dir.is_dir() {
            // The seed is the data the developer made; a `.lck` beside a file is the lock of a run that has ended.
            walk_files(&data_dir, &data_dir, &|rel| rel.ends_with(".lck") || cobolt_insight::subscribe::stays(rel), &mut data).map_err(|e| format!("cannot read {}: {e}", data_dir.display()))?;
        }
        for (rel, path) in data {
            entries.push(Entry { name: format!("data/{rel}"), source: Source::Path(path), mode: 0o644 });
        }
        let kb_dir = project_dir.join("assets").join("KB");
        if kb_dir.is_dir() {
            let mut kb = Vec::new();
            walk_files(&kb_dir, &kb_dir, &|_| false, &mut kb).map_err(|e| format!("cannot read {}: {e}", kb_dir.display()))?;
            for (rel, path) in kb {
                entries.push(Entry { name: format!("assets/KB/{rel}"), source: Source::Path(path), mode: 0o644 });
            }
        }
        // Spec 117 T59: the insights' versions beside the Backend, their pages beside the site's.
        for (name, content) in &insights.files {
            let source = match content {
                crate::insight_deploy::Content::File(p) => Source::Path(p.clone()),
                crate::insight_deploy::Content::Made(b) => Source::Bytes(b.clone()),
            };
            entries.push(Entry { name: name.clone(), source, mode: 0o644 });
        }
    }
    entries.push(Entry { name: "LICENSE".into(), source: Source::Bytes(cobolt_compiler::LICENSE_TEXT.as_bytes().to_vec()), mode: 0o644 });
    entries.push(Entry { name: "NOTICE".into(), source: Source::Bytes(cobolt_compiler::NOTICE_TEXT.as_bytes().to_vec()), mode: 0o644 });
    entries.push(Entry { name: "NOTICE-RUNTIME.txt".into(), source: Source::Bytes(cobolt_compiler::RUNTIME_NOTICE_TEXT.as_bytes().to_vec()), mode: 0o644 });
    Ok(entries)
}

// ───────────────────────────── the function ─────────────────────────────

/// Package the project at `manifest` (a Web project, or the Backend of a Desktop or Mobile one) into `out_dir`: the zip and the install script, and nothing else, for the system
/// and in the language `options` name. `progress` is called as each [`Step`] begins.
///
/// The caller has saved what is open (the Build reads the files); this regenerates nothing of the project's.
pub fn package_web(manifest: &Path, out_dir: &Path, options: &PackageOptions, progress: &mut dyn FnMut(Step)) -> Result<Packaged, PackageError> {
    // This machine's own system reads no list of runners (spec 115 D10): the code path is the one of spec 113.
    let runners = if options.system.is_some_and(|s| Some(s) != System::host()) { RunnerManifest::find() } else { RunnerManifest::default() };
    package_web_with(manifest, out_dir, options, &runners, &CurlFetch, progress)
}

/// What a package for another system says was proven and what was not (spec 115 R6). One text, so the window that
/// shows the sentence in the developer's own language can leave this one out by comparing against it.
pub fn twin_note(system: System) -> String {
    format!(
        "Proven on this machine: the production settings and the module, started with this machine's own runner (the same payload the {system} executable carries). Not run on this machine: the {system} executable in the package itself; the install script starts it on the {system} machine."
    )
}

/// The runner of `system`, verified against `runners`: in the folder `options` or the environment name, else in the cache,
/// else downloaded when `fetch` is given. The one lookup the package and the question before a download both make.
fn find_runner(system: System, runners: &RunnerManifest, options: &PackageOptions, fetch: Option<&dyn Fetch>) -> Result<RunnerFiles, RunnerError> {
    let cache_root = options.cache_root.clone().unwrap_or_else(|| cobolt_compiler::resolve_build_root(None).0);
    let runner_dir = options.runner_dir.clone().or_else(|| std::env::var_os(RUNNER_DIR_ENV).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty()));
    let source = RunnerSource { version: &options.version, runner_dir: runner_dir.as_deref(), cache_root: &cache_root, fetch };
    cobolt_compiler::backend_runners::runner_for(system, runners, &source)
}

/// Whether making the package `options` describe for the project at `manifest` would have to download a runner (spec 115
/// D5): the package is for another system, the project has a Backend to join it to, and the runner is neither in the
/// folder named nor in the cache. Nothing is downloaded here, and a runner that is here but cannot be trusted is not "to
/// download": the package itself refuses it, in words.
pub fn needs_runner_download(manifest: &Path, options: &PackageOptions) -> bool {
    needs_runner_download_with(manifest, options, &RunnerManifest::find())
}

/// [`needs_runner_download`] with the list of runners given: for a caller that holds its own (a test).
pub fn needs_runner_download_with(manifest: &Path, options: &PackageOptions, runners: &RunnerManifest) -> bool {
    let Some(system) = options.system.filter(|s| Some(*s) != System::host()) else { return false };
    let has_backend = manifest.parent().is_some_and(|dir| dir.join("backend").join("exports.toml").is_file());
    has_backend && !options.version.is_empty() && matches!(find_runner(system, runners, options, None), Err(RunnerError::Missing { .. }))
}

/// The steps said, each with the seconds it took: the step that begins closes the one before.
struct Marker<'a> {
    timings: Vec<(Step, f64)>,
    clock: Instant,
    progress: &'a mut dyn FnMut(Step),
}

impl<'a> Marker<'a> {
    fn new(progress: &'a mut dyn FnMut(Step)) -> Self {
        Marker { timings: Vec::new(), clock: Instant::now(), progress }
    }

    fn mark(&mut self, step: Step) {
        if let Some(last) = self.timings.last_mut() {
            last.1 = self.clock.elapsed().as_secs_f64();
        }
        self.clock = Instant::now();
        self.timings.push((step, 0.0));
        (self.progress)(step);
    }

    fn finish(mut self) -> Vec<(Step, f64)> {
        if let Some(last) = self.timings.last_mut() {
            last.1 = self.clock.elapsed().as_secs_f64();
        }
        self.timings
    }
}

/// The project, checked before anything is built or written: its Build request and, with a Backend, its production settings.
struct Checked {
    name: String,
    serves: Serves,
    /// The page to build; `None` for a Desktop or Mobile project, whose package is its Backend alone.
    request: Option<WebBuildRequest>,
    /// The server the installer suggests; empty when the project names none.
    server_name: String,
    project_dir: PathBuf,
    production: Option<Production>,
    /// The insights the package carries (spec 117 T59); empty without a Backend to serve them.
    insights: crate::insight_deploy::Deployment,
}

/// Spec 121: with `[auth] own_sessions = true` no token is accepted, so a program of `exports.toml` that is not `public`
/// could never be called. The text of `exports.toml` in; the refusal names each such program.
pub fn own_sessions_check(exports: &str) -> Result<(), String> {
    let doc: toml::Table = exports.parse().map_err(|e| format!("backend/exports.toml is not valid TOML: {e}"))?;
    let closed: Vec<String> = doc
        .get("export")
        .and_then(|e| e.as_array())
        .map(|list| {
            list.iter()
                // An internal one is run by the Backend itself, so no token is asked.
                .filter(|e| !["public", "internal"].iter().any(|k| e.get(k).and_then(|p| p.as_bool()).unwrap_or(false)))
                .map(|e| e.get("program").and_then(|p| p.as_str()).unwrap_or("?").to_owned())
                .collect()
        })
        .unwrap_or_default();
    if closed.is_empty() {
        return Ok(());
    }
    let one = closed.len() == 1;
    Err(format!(
        "backend/backend.toml says [auth] own_sessions = true (the application checks its own sessions, and the Backend accepts no token), but {} in backend/exports.toml {} not public: {} could never be called. Mark {} public = true, or name a token issuer in [auth] instead",
        closed.join(", "),
        if one { "is" } else { "are" },
        if one { "it" } else { "they" },
        if one { "it" } else { "each" },
    ))
}

/// Step Check: the settings, before anything is built or written.
fn check_project(manifest: &Path) -> Result<Checked, PackageError> {
    let view = cobolt_compiler::project_manifest_view(manifest).map_err(PackageError::Refused)?;
    let serves = match view.kind {
        ProjectKind::Web => Serves::Site,
        ProjectKind::Desktop => Serves::Desktop,
        ProjectKind::Mobile => Serves::Mobile,
    };
    let mut request = match serves {
        Serves::Site => {
            let mut r = WebBuildRequest::from_manifest(manifest).map_err(PackageError::Refused)?;
            r.profile = BuildProfile::Release;
            Some(r)
        }
        _ => None,
    };
    let project_dir = manifest.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let backend_dir = project_dir.join("backend");
    let has_exports = backend_dir.join("exports.toml").is_file();
    if serves.is_app() && !has_exports {
        return Err(PackageError::Refused(
            "this project has no Backend (backend/exports.toml), so there is nothing of it to install on a server: Build makes the application its users install".into(),
        ));
    }
    let mut sql_notes = Vec::new();
    // A Mobile application is built with its Backend's address: that is the server to install on (spec 127 R5, R6).
    let mut server_name = String::new();
    if serves == Serves::Mobile {
        let url = view.mobile.as_ref().map(|m| m.backend_url.as_str()).unwrap_or_default();
        let (host, port) = mobile_address(url).map_err(|p| PackageError::Refused(p.to_string()))?;
        if let Some(port) = port {
            sql_notes.push(format!("The application calls {host} on port {port}, and the site the installer writes answers on port 443: send {port} to 443 on the server's network, or take the port out of [mobile] backend_url and build the application again."));
        }
        server_name = host;
    }
    let production = if has_exports {
        let source_path = backend_dir.join("backend.toml");
        let source = std::fs::read_to_string(&source_path).map_err(|_| PackageError::Refused(format!("{} was not found: the Backend needs its settings to be installed", source_path.display())))?;
        // Spec 119: the package names no server. The page and the Backend's settings carry a stand-in host that the
        // installer replaces with the server's name or IP address; the project's own `backend_url` is for development.
        let address = format!("wss://{}/ws", cobolt_web_bundle::install::SERVER_PLACEHOLDER);
        let mut production = production_config_for(&source, "backend/backend.toml", &address, serves).map_err(PackageError::Refused)?;
        sql_notes.extend(add_sql_connections(&mut production, &view.name, &view.sql_connections));
        if let Some(r) = &mut request {
            r.web.backend_url = address;
        }
        if production.own_sessions {
            // Spec 121: said before anything is built; the Backend's own `--check` (Prove) says it again.
            let exports = std::fs::read_to_string(backend_dir.join("exports.toml")).map_err(|e| PackageError::Refused(format!("backend/exports.toml cannot be read: {e}")))?;
            own_sessions_check(&exports).map_err(PackageError::Refused)?;
        }
        Some(production)
    } else {
        None
    };
    // Spec 117 T59: the insights' versions, checked before anything is built, so a damaged one stops the package here.
    let listed = view.insights;
    let mut insights = match (&production, listed.is_empty()) {
        (_, true) => crate::insight_deploy::Deployment::default(),
        (Some(_), false) => crate::insight_deploy::deployment(&project_dir, &listed).map_err(PackageError::Refused)?,
        (None, false) => crate::insight_deploy::Deployment {
            notes: vec!["The project has insights but no Backend to serve their data: they are not packaged.".into()],
            ..Default::default()
        },
    };
    insights.notes.extend(sql_notes);
    if serves.is_app() {
        // The application carries the insights' pages: the server keeps what its Backend reads.
        insights.files.retain(|(name, _)| !name.starts_with("web/"));
    }
    Ok(Checked { name: view.name, serves, request, server_name, project_dir, production, insights })
}

/// The page, built once whatever the number of systems: the bundle and the security headers its hosting kit carries.
struct Page {
    bundle: PathBuf,
    headers: Vec<(String, String)>,
    /// The folder of a page made here ([`name_page`]); it goes away with this value.
    _made: Option<Scratch>,
}

/// Step Page: the complete Web Build, as the Build button runs it. A package with no site has [`name_page`] instead.
fn make_page(checked: &Checked, begin: impl FnOnce()) -> Result<Page, PackageError> {
    match &checked.request {
        Some(request) => {
            begin();
            build_page(request)
        }
        None if checked.serves.has_page() => name_page(&checked.name).map_err(PackageError::Failed),
        None => {
            // No page: an empty folder, so the zip has no `web/`.
            let dir = Scratch::new("page").map_err(PackageError::Failed)?;
            Ok(Page { bundle: dir.0.clone(), headers: Vec::new(), _made: Some(dir) })
        }
    }
}

/// The one page of a server that holds an application's Backend: the project's name, so whoever installed it can see in
/// a browser that nginx and the certificate answer. Its policy allows nothing else.
fn name_page(project: &str) -> Result<Page, String> {
    let dir = Scratch::new("page")?;
    let name = project.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let html = format!("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>{name}</title>\n</head>\n<body>\n<h1>{name}</h1>\n</body>\n</html>\n");
    std::fs::write(dir.0.join("index.html"), html).map_err(|e| format!("cannot write the server's page: {e}"))?;
    let policy = cobolt_web_bundle::csp::build(&cobolt_web_bundle::csp::CspOptions::strict(), &[], &cobolt_web_bundle::Embed::Window);
    let headers = cobolt_web_bundle::csp::security_headers(&policy, cobolt_web_bundle::Isolation::RequireCorp);
    Ok(Page { bundle: dir.0.clone(), headers, _made: Some(dir) })
}

fn build_page(request: &WebBuildRequest) -> Result<Page, PackageError> {
    let report = match super::backend().build(request) {
        Ok(r) => r,
        Err(e @ WebBuildError::Refused(_)) => return Err(PackageError::Refused(e.to_string())),
        Err(e) => return Err(PackageError::Failed(e.to_string())),
    };
    let bundle = report.bundle_dir.clone();
    let hosting_nginx = std::fs::read_to_string(bundle.join("hosting").join("nginx.conf")).map_err(|e| PackageError::Failed(format!("the Build wrote no hosting/nginx.conf to read the security headers from: {e}")))?;
    let headers = cobolt_web_bundle::csp::headers_of_nginx_snippet(&hosting_nginx);
    if headers.is_empty() {
        return Err(PackageError::Failed("the Build's hosting/nginx.conf holds no security headers".into()));
    }
    Ok(Page { bundle, headers, _made: None })
}

/// The Backend of one system, built and proven; nothing for a project with no Backend.
struct Made {
    exe: Option<PathBuf>,
    made: Option<BackendMade>,
    addr: String,
    notes: Vec<String>,
    /// The Backend of another system is installed in a folder of its own, never the project's `bin/` (Run and Preview
    /// start that one); the folder goes away with this value.
    _bin: Option<Scratch>,
}

/// Steps Backend and Prove, for this machine's own system (`foreign` is `None`) or another one, joined to `runner`.
fn build_and_prove(checked: &Checked, foreign: Option<System>, runner: Option<&RunnerFiles>, m: &mut Marker) -> Result<Made, PackageError> {
    let mut out = Made { exe: None, made: None, addr: String::new(), notes: Vec::new(), _bin: None };
    let Some(production) = &checked.production else { return Ok(out) };
    m.mark(Step::Backend);
    let mut opts = BackendBuildOptions::default();
    if let (Some(system), Some(runner)) = (foreign, runner) {
        let bin = Scratch::new("target-bin").map_err(PackageError::Failed)?;
        opts.target = Some(BackendTarget { system, runner: runner.clone(), bin_dir: bin.0.clone() });
        out._bin = Some(bin);
    }
    let built = cobolt_compiler::backend_build::build_backend(&checked.project_dir, &opts).map_err(|e| match e {
        CompilerError::BackendForeignRefused { .. } => PackageError::Refused(e.to_string()),
        e => PackageError::Failed(format!("the Backend did not build: {e}")),
    })?;
    // Only the Cargo path links the C runtime in (spec 113 R13); the module path carries it in the prebuilt runner.
    if cfg!(windows) && built.engine == cobolt_compiler::backend_module::BackendEngine::Cargo {
        out.notes.push("The Backend is built with its C runtime inside, so it starts on a Windows that has not installed the Visual C++ Redistributable; the first package compiles the platform for that and takes longer.".into());
    }
    out.notes.extend(built.notes.iter().cloned());
    out.made = Some(BackendMade {
        engine: built.engine,
        reasons: built.reasons.iter().map(|r| r.to_string()).collect(),
        phases: built.phases.iter().map(|p| (p.name.to_string(), p.millis)).collect(),
    });
    m.mark(Step::Prove);
    // The file for another system cannot run here: its twin does (the same payload on this machine's own runner), and the
    // result says what was proven and what was not (spec 115 R6).
    let twin_dir = match foreign {
        Some(_) => Some(Scratch::new("twin").map_err(PackageError::Failed)?),
        None => None,
    };
    let proven = match &twin_dir {
        Some(dir) => {
            let own = cobolt_compiler::backend_module::backend_runner_path(None)
                .map_err(|why| PackageError::Failed(format!("this machine's own Backend runner is needed to check the settings of a package for another system, and it was not found: {why}")))?;
            twin_of(&built.binary, &own, &dir.0).map_err(PackageError::Failed)?
        }
        None => built.binary.clone(),
    };
    out.addr = prove(production, &proven).map_err(PackageError::Refused)?;
    if let Some(system) = foreign {
        out.notes.push(twin_note(system));
    }
    out.exe = Some(built.binary);
    Ok(out)
}

/// Steps Zip and Script: the package of one system, written into `out_dir` only once every file of it is made (a failure
/// leaves the folder as it was). With `launcher`, the file a person double-clicks joins the two (spec 118 R5).
#[allow(clippy::too_many_arguments)]
fn write_package(checked: &Checked, page: &Page, made: &Made, os: TargetOs, system: Option<System>, lang: &str, out_dir: &Path, launcher: bool, m: &mut Marker) -> Result<Packaged, PackageError> {
    m.mark(Step::Zip);
    let production = checked.production.as_ref();
    let stage = Scratch::new("stage").map_err(PackageError::Failed)?;
    let stem = file_stem(&checked.name);
    let entries = zip_entries(&checked.project_dir, &page.bundle, made.exe.as_deref().zip(production), &checked.insights).map_err(PackageError::Failed)?;
    let zip_path = stage.0.join(format!("{stem}.zip"));
    let (zip_bytes, sha256, files_in_zip) = write_zip(&zip_path, entries).map_err(PackageError::Failed)?;

    m.mark(Step::Script);
    let port = made.addr.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok()).unwrap_or(0);
    let facts = match (production, &made.exe) {
        (Some(p), Some(exe)) => Some(BackendFacts {
            exe: exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            addr: made.addr.clone(),
            port,
            required_secrets: p.required_secrets.clone(),
            has_kb: checked.project_dir.join("assets").join("KB").is_dir(),
            identity: p.identity,
        }),
        _ => None,
    };
    let install = Install {
        project: &checked.name,
        stem: stem.clone(),
        slug: cobolt_web_bundle::deploy::slug(&checked.name),
        os,
        lang: Lang::from_code(lang),
        zip_sha256: sha256.clone(),
        headers: &page.headers,
        backend: facts,
        // Spec 119: the installer asks the server's name or IP address; a site with no Backend answers to any name.
        server_name: if production.is_some() { checked.server_name.clone() } else { "_".into() },
        wss: production.is_some_and(|p| p.uses_wss),
        // Spec 117 T60: the site serves the insights the zip carries.
        insights: !checked.insights.insights.is_empty() && !checked.serves.is_app(),
        serves: checked.serves,
    };
    // Each file of the package: its name, its bytes' place in the stage, and whether it is run.
    let mut files: Vec<(String, PathBuf, bool)> = vec![(format!("{stem}.zip"), zip_path, false)];
    let script_path = stage.0.join(install.script_name());
    std::fs::write(&script_path, install.script()).map_err(|e| PackageError::Failed(format!("cannot write the script: {e}")))?;
    files.push((install.script_name(), script_path.clone(), true));
    if launcher {
        if let Some((name, text)) = install.launcher() {
            let path = stage.0.join(&name);
            std::fs::write(&path, text).map_err(|e| PackageError::Failed(format!("cannot write {name}: {e}")))?;
            files.push((name, path, true));
        }
    }

    // ── into the chosen folder: each is copied beside its final name first, so a failure leaves nothing new ──
    let created_dir = !out_dir.exists();
    std::fs::create_dir_all(out_dir).map_err(|e| PackageError::Failed(format!("cannot create {}: {e}", out_dir.display())))?;
    let parts: Vec<(PathBuf, PathBuf)> = files.iter().map(|(name, _, _)| (out_dir.join(format!(".{name}.part")), out_dir.join(name))).collect();
    let moved = (|| -> std::io::Result<()> {
        for ((_, from, run), (part, _)) in files.iter().zip(&parts) {
            std::fs::copy(from, part)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(part, std::fs::Permissions::from_mode(if *run { 0o755 } else { 0o644 }))?;
            }
            #[cfg(not(unix))]
            let _ = run;
        }
        for (part, last) in &parts {
            std::fs::rename(part, last)?;
        }
        Ok(())
    })();
    if let Err(e) = moved {
        for (part, _) in &parts {
            let _ = std::fs::remove_file(part);
        }
        if created_dir {
            let _ = std::fs::remove_dir(out_dir);
        }
        return Err(PackageError::Failed(format!("cannot write into {}: {e}", out_dir.display())));
    }
    m.mark(Step::Done);
    Ok(Packaged {
        zip: parts[0].1.clone(),
        script: parts[1].1.clone(),
        zip_bytes,
        sha256,
        files_in_zip,
        has_backend: production.is_some(),
        serves: checked.serves,
        system,
        executable_run: !(system.is_some_and(|s| Some(s) != System::host()) && production.is_some()),
        wss: install.wss,
        required_secrets: production.map(|p| p.required_secrets.clone()).unwrap_or_default(),
        backend: made.made.clone(),
        notes: checked.insights.notes.clone(),
        timings: Vec::new(),
        seconds: 0.0,
    })
}

/// [`package_web`] with the list of runners and the download it uses given: for a caller that holds its own (a test).
pub fn package_web_with(
    manifest: &Path,
    out_dir: &Path,
    options: &PackageOptions,
    runners: &RunnerManifest,
    fetch: &dyn Fetch,
    progress: &mut dyn FnMut(Step),
) -> Result<Packaged, PackageError> {
    // The system the package is for, when it is not this machine's own.
    let foreign: Option<System> = options.system.filter(|s| Some(*s) != System::host());
    let started = Instant::now();
    let mut m = Marker::new(progress);

    m.mark(Step::Check);
    let checked = check_project(manifest)?;
    // The runner of another system: found and verified before anything is built, since a Backend with no runner to join
    // cannot be packaged. A project with no Backend needs none: its package is the site and a script.
    let mut runner: Option<RunnerFiles> = None;
    if let (Some(system), true) = (foreign, checked.production.is_some()) {
        if options.version.is_empty() {
            return Err(PackageError::Failed(format!("the release this program belongs to is not known, so the runner of {system} cannot be looked for")));
        }
        runner = Some(find_runner(system, runners, options, options.fetch_runner.then_some(fetch)).map_err(runner_error)?);
    }

    let page = make_page(&checked, || m.mark(Step::Page))?;
    let made = build_and_prove(&checked, foreign, runner.as_ref(), &mut m)?;
    let mut packaged = write_package(&checked, &page, &made, target_os(foreign), foreign.or_else(System::host), &options.lang, out_dir, false, &mut m)?;
    packaged.notes.splice(0..0, made.notes);
    packaged.timings = m.finish();
    packaged.seconds = started.elapsed().as_secs_f64();
    Ok(packaged)
}

fn runner_error(e: RunnerError) -> PackageError {
    match e {
        RunnerError::Fetch { .. } | RunnerError::Io { .. } => PackageError::Failed(e.to_string()),
        _ => PackageError::Refused(e.to_string()),
    }
}

// ───────────────────────────── every system (spec 118) ─────────────────────────────

/// The package of one system inside the package of every system.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemPackage {
    /// The folder's name in `dist/backend/`: the system (`macos-aarch64`), or the operating system (`macos`) for a project with
    /// no Backend, whose package runs on any processor.
    pub folder: String,
    pub os: TargetOs,
    /// The file a person double-clicks (`.command`, `.cmd`), when the system has one.
    pub launcher: Option<PathBuf>,
    pub packaged: Packaged,
}

/// What [`package_web_all`] made.
#[derive(Debug, Clone, PartialEq)]
pub struct PackagedAll {
    /// The package folder: `<project>/dist/backend`, or the one the caller named (spec 122).
    pub dir: PathBuf,
    pub readme: PathBuf,
    /// This machine's own system first.
    pub systems: Vec<SystemPackage>,
    /// The systems that are not in the package, and why (also in the README).
    pub missing: Vec<Missing>,
    pub has_backend: bool,
    pub serves: Serves,
    pub wss: bool,
    pub required_secrets: Vec<String>,
    pub seconds: f64,
}

/// The folder every-system packages go into (spec 118 R1): `<project>/dist/backend`.
pub fn all_systems_dir(project_dir: &Path) -> PathBuf {
    project_dir.join("dist").join("backend")
}

/// The file every package folder holds (spec 122): a folder that has it was made by Package Project, and the next package
/// may replace it. A folder that does not have it is never emptied.
pub const PACKAGE_MARKER: &str = ".prc-package";

/// Where a package goes (spec 122): `to`, or `<project>/dist/backend`.
pub fn package_destination(project_dir: &Path, to: Option<&Path>) -> PathBuf {
    to.map(Path::to_path_buf).unwrap_or_else(|| all_systems_dir(project_dir))
}

/// May a package be written into `dest` (spec 122)? The package becomes that folder, replacing it, so it must be an
/// absolute path whose parent exists and be either a folder that does not exist yet, an empty folder, the folder of an
/// earlier package (it holds [`PACKAGE_MARKER`]) or `<project>/dist/backend`. A folder holding anything else (the project,
/// a home folder, another program's files) is refused, never emptied.
pub fn check_destination(dest: &Path, project_dir: &Path) -> Result<(), String> {
    let shown = dest.display();
    if !dest.is_absolute() {
        return Err(format!("the package folder must be an absolute path: {shown}"));
    }
    if dest.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("the package folder must not go through ..: {shown}"));
    }
    if dest == all_systems_dir(project_dir) {
        return Ok(());
    }
    match dest.parent() {
        Some(parent) if parent.is_dir() => {}
        Some(parent) => return Err(format!("the folder that would hold the package does not exist: {}", parent.display())),
        None => return Err(format!("the package cannot replace {shown}: choose a folder inside it")),
    }
    if dest.exists() {
        if !dest.is_dir() {
            return Err(format!("{shown} is a file, not a folder"));
        }
        let empty = std::fs::read_dir(dest).map(|mut d| d.next().is_none()).unwrap_or(false);
        if !empty && !dest.join(PACKAGE_MARKER).is_file() {
            return Err(format!(
                "{shown} already holds files that are not a package, and the package replaces the folder it goes into: choose a new folder, an empty one, or the folder of an earlier package"
            ));
        }
    }
    Ok(())
}

/// The word that names an operating system's usual system in a README line about it.
fn usual_system(os: TargetOs) -> String {
    match os {
        TargetOs::Linux => "linux-x86_64",
        TargetOs::MacOs => "macos-aarch64",
        TargetOs::Windows => "windows-x86_64",
    }
    .to_owned()
}

fn os_of(system: System) -> TargetOs {
    target_os(Some(system))
}

/// Package the project at `manifest` (a Web project, or the Backend of a Desktop or Mobile one) for **every system this machine can make** (spec 118), into
/// `<project>/dist/backend/`: `README.txt` and one folder per system, each the package of spec 113 plus its launcher. The page
/// is built once. This machine's own system comes first and must succeed; each other system the installer's list of runners
/// names is added when its runner can be had (downloaded and verified if it is not here: R3), and otherwise named with its
/// reason. The folder of the last package is replaced only once the new one is complete (R13). `progress` is called with
/// the folder each step is for (`None` for the steps done once).
pub fn package_web_all(manifest: &Path, options: &PackageOptions, progress: &mut dyn FnMut(Option<&str>, Step)) -> Result<PackagedAll, PackageError> {
    package_web_all_with(manifest, options, &RunnerManifest::find(), &CurlFetch, progress)
}

/// [`package_web_all`] with the list of runners and the download it uses given: for a caller that holds its own (a test).
pub fn package_web_all_with(
    manifest: &Path,
    options: &PackageOptions,
    runners: &RunnerManifest,
    fetch: &dyn Fetch,
    progress: &mut dyn FnMut(Option<&str>, Step),
) -> Result<PackagedAll, PackageError> {
    let started = Instant::now();
    progress(None, Step::Check);
    let checked = check_project(manifest)?;
    // Spec 122: the folder is checked before anything is built; the package is made beside it and takes its place.
    let out = package_destination(&checked.project_dir, options.to.as_deref());
    check_destination(&out, &checked.project_dir).map_err(PackageError::Refused)?;
    let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "package".into());
    let dist = out.parent().map(Path::to_path_buf).unwrap_or_else(|| checked.project_dir.join("dist"));
    let page = make_page(&checked, || progress(None, Step::Page))?;

    let stage = dist.join(format!(".{out_name}.part"));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| PackageError::Failed(format!("cannot create {}: {e}", stage.display())))?;
    let result = (|| -> Result<(Vec<SystemPackage>, Vec<Missing>), PackageError> {
        let mut systems: Vec<SystemPackage> = Vec::new();
        let mut missing: Vec<Missing> = Vec::new();
        let one = |folder: &str, os: TargetOs, system: Option<System>, made: &Made, progress: &mut dyn FnMut(Option<&str>, Step)| -> Result<SystemPackage, PackageError> {
            let mut say = |s: Step| progress(Some(folder), s);
            let mut m = Marker::new(&mut say);
            let dir = stage.join(folder);
            let mut packaged = write_package(&checked, &page, made, os, system, &options.lang, &dir, true, &mut m)?;
            packaged.timings = m.finish();
            packaged.notes.splice(0..0, made.notes.iter().cloned());
            let launcher = std::fs::read_dir(&dir)
                .ok()
                .and_then(|d| d.filter_map(Result::ok).map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "command" || x == "cmd")));
            Ok(SystemPackage { folder: folder.to_owned(), os, launcher, packaged })
        };

        if checked.production.is_none() {
            // No Backend: the page and a script, the same zip for every operating system (R2).
            let none = Made { exe: None, made: None, addr: String::new(), notes: Vec::new(), _bin: None };
            for os in [TargetOs::Linux, TargetOs::MacOs, TargetOs::Windows] {
                let folder = match os {
                    TargetOs::Linux => "linux",
                    TargetOs::MacOs => "macos",
                    TargetOs::Windows => "windows",
                };
                systems.push(one(folder, os, None, &none, progress)?);
            }
            return Ok((systems, missing));
        }

        // This machine's own system: it must be made (R4).
        let host = System::host();
        let host_folder = host.map(|s| s.to_string()).unwrap_or_else(|| "this-computer".into());
        {
            let mut say = |s: Step| progress(Some(&host_folder), s);
            let mut m = Marker::new(&mut say);
            let made = build_and_prove(&checked, None, None, &mut m)?;
            drop(m);
            systems.push(one(&host_folder, TargetOs::host(), host, &made, progress)?);
        }

        // Every other system the list has a runner for: downloaded if it is not here (R3), left out with its reason (R4).
        let fetching = PackageOptions { fetch_runner: true, ..options.clone() };
        for system in System::TARGETS.into_iter().filter(|s| Some(*s) != host) {
            if runners.expected(system, cobolt_compiler::backend_runners::RunnerFile::Runner).is_none() {
                continue;
            }
            let folder = system.to_string();
            let attempt = (|| -> Result<SystemPackage, PackageError> {
                if options.version.is_empty() {
                    return Err(PackageError::Failed(format!("the release this program belongs to is not known, so the runner of {system} cannot be looked for")));
                }
                let runner = find_runner(system, runners, &fetching, Some(fetch)).map_err(runner_error)?;
                let mut say = |s: Step| progress(Some(&folder), s);
                let mut m = Marker::new(&mut say);
                let made = build_and_prove(&checked, Some(system), Some(&runner), &mut m)?;
                drop(m);
                one(&folder, os_of(system), Some(system), &made, progress)
            })();
            match attempt {
                Ok(p) => systems.push(p),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(stage.join(&folder));
                    missing.push(Missing::Failed { system: folder, why: e.to_string() });
                }
            }
        }

        // An operating system with no folder and no failure said: only a machine of it, or one with its runner, makes it.
        for os in [TargetOs::Linux, TargetOs::MacOs, TargetOs::Windows] {
            let made = systems.iter().any(|p| p.os == os);
            let said = missing.iter().any(|m| matches!(m, Missing::Failed { system, .. } if System::parse(system).is_some_and(|s| os_of(s) == os)));
            if !made && !said {
                missing.push(Missing::OnlyOn { system: usual_system(os), os });
            }
        }
        Ok((systems, missing))
    })();
    let (mut systems, missing) = match result {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(e);
        }
    };

    // The README, from the facts of the package (R11).
    let production = checked.production.as_ref();
    let secrets = production.map(|p| p.required_secrets.clone()).unwrap_or_default();
    let readme_text = readme(&Readme {
        project: &checked.name,
        version: &options.version,
        lang: Lang::from_code(&options.lang),
        folders: systems
            .iter()
            .map(|p| ReadmeFolder {
                folder: p.folder.clone(),
                os: p.os,
                arch: p.packaged.system.filter(|_| p.packaged.has_backend).map(|s| s.to_string().split_once('-').map(|(_, a)| a.to_owned()).unwrap_or_default()),
                script: file_name(&p.packaged.script),
                launcher: p.launcher.as_deref().map(file_name),
            })
            .collect(),
        missing: missing.clone(),
        wss: production.is_some_and(|p| p.uses_wss),
        secrets: &secrets,
        own_sessions: production.is_some_and(|p| p.own_sessions),
        serves: checked.serves,
    });
    let readme_stage = stage.join("README.txt");
    if let Err(e) = std::fs::write(&readme_stage, readme_text) {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(PackageError::Failed(format!("cannot write README.txt: {e}")));
    }
    // Spec 122: the mark that lets the next package replace this folder.
    let marker = format!("{} — an install package made by PowerRustCOBOL AI {}. Package Project may replace this folder.\n", checked.name, options.version);
    if let Err(e) = std::fs::write(stage.join(PACKAGE_MARKER), marker) {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(PackageError::Failed(format!("cannot write {PACKAGE_MARKER}: {e}")));
    }

    // The stage takes the place of the last package; that one is put back if the swap fails (R13).
    let previous = dist.join(format!(".{out_name}.previous"));
    let _ = std::fs::remove_dir_all(&previous);
    let had = out.exists();
    let swapped = (|| -> std::io::Result<()> {
        if had {
            std::fs::rename(&out, &previous)?;
        }
        if let Err(e) = std::fs::rename(&stage, &out) {
            if had {
                let _ = std::fs::rename(&previous, &out);
            }
            return Err(e);
        }
        Ok(())
    })();
    if let Err(e) = swapped {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(PackageError::Failed(format!("cannot write {}: {e}", out.display())));
    }
    let _ = std::fs::remove_dir_all(&previous);
    // The paths were the stage's: they are the folder's now.
    let moved = |p: &Path| -> PathBuf { p.strip_prefix(&stage).map(|rel| out.join(rel)).unwrap_or_else(|_| p.to_path_buf()) };
    for s in &mut systems {
        s.packaged.zip = moved(&s.packaged.zip);
        s.packaged.script = moved(&s.packaged.script);
        s.launcher = s.launcher.as_deref().map(moved);
    }
    Ok(PackagedAll {
        dir: out.clone(),
        readme: out.join("README.txt"),
        systems,
        missing,
        has_backend: production.is_some(),
        serves: checked.serves,
        wss: production.is_some_and(|p| p.uses_wss),
        required_secrets: secrets,
        seconds: started.elapsed().as_secs_f64(),
    })
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "# the project's own comment\n[server]\nlisten = \"127.0.0.1:8443\"\n\n[auth]\nissuer = [\"https://login.example.com\"]\naudiences = [\"api\"]\n\n[[configuration]]\nname = \"CRM\"\nAuthToken = \"env:CRM_TOKEN\"\nOther = \"env:ALPHA_KEY\"\nDup = \"env:CRM_TOKEN\"\n";

    #[test]
    fn the_production_settings_keep_the_comments_and_add_the_origin_once() {
        let mut checks = 0;
        let p = production_config(GOOD, "backend/backend.toml", "wss://oficina.example.com/ws").unwrap();
        assert!(p.text.starts_with("# Made by PowerRustCOBOL AI (Package) from backend/backend.toml"));
        assert!(p.text.contains("# the project's own comment"), "the developer's comment survives");
        assert!(p.text.contains("allowed_origins = [\"https://oficina.example.com\"]"), "{}", p.text);
        assert_eq!((p.uses_wss, p.origin.as_str(), p.server_name.as_str(), p.listen.as_str()), (true, "https://oficina.example.com", "oficina.example.com", "127.0.0.1:8443"));
        assert_eq!(p.required_secrets, ["ALPHA_KEY", "CRM_TOKEN"], "each name once, in order");
        checks += 7;
        // A port other than the default stays in the origin; ws:// is http.
        assert_eq!(production_config(GOOD, "x", "wss://h.example.com:8443/ws").unwrap().origin, "https://h.example.com:8443");
        assert_eq!(production_config(GOOD, "x", "wss://h.example.com:443/ws").unwrap().origin, "https://h.example.com");
        let plain = production_config(GOOD, "x", "ws://h.example.com/ws").unwrap();
        assert_eq!((plain.origin.as_str(), plain.uses_wss), ("http://h.example.com", false));
        checks += 3;
        // An origin the project already lists is not added again; others are kept.
        let listed = GOOD.replace("listen = \"127.0.0.1:8443\"", "listen = \"127.0.0.1:8443\"\nallowed_origins = [\"https://a.example.com\", \"https://oficina.example.com\"]");
        let p = production_config(&listed, "x", "wss://oficina.example.com/ws").unwrap();
        assert_eq!(p.text.matches("https://oficina.example.com").count(), 1);
        assert!(p.text.contains("https://a.example.com"));
        // Running it again over its own output changes nothing more.
        let again = production_config(&p.text, "x", "wss://oficina.example.com/ws").unwrap();
        assert_eq!(again.text.matches("https://oficina.example.com").count(), 1);
        checks += 4;
        println!("production settings: {checks} checks, 0 failed");
    }

    #[test]
    fn every_setting_the_package_cannot_install_is_refused_naming_it() {
        let ok_url = "wss://oficina.example.com/ws";
        let cases: [(&str, String, &str, &str); 11] = [
            ("no [server] listen", "[auth]\nissuer = [\"https://i\"]\n".into(), ok_url, "no [server] listen"),
            ("a network listen address", GOOD.replace("127.0.0.1:8443", "0.0.0.0:8443"), ok_url, "loopback"),
            ("a public listen address", GOOD.replace("127.0.0.1:8443", "10.0.0.5:8443"), ok_url, "loopback"),
            ("a [tls] section", format!("{GOOD}\n[tls]\ncert_chain = \"c.pem\"\n"), ok_url, "[tls]"),
            ("neither [auth] nor [identity]", "[server]\nlisten = \"127.0.0.1:8443\"\n".into(), ok_url, "[auth]"),
            ("the computer's user", "[server]\nlisten = \"127.0.0.1:8443\"\nallow_missing_origin = true\n\n[auth]\nlocal_os_user = true\n".into(), ok_url, "local_os_user"),
            ("an empty backend_url", GOOD.into(), "", "backend_url is empty"),
            ("a backend_url on this computer", GOOD.into(), "ws://127.0.0.1:8443", "computer of whoever opens the page"),
            ("a backend_url that is not a socket address", GOOD.into(), "https://oficina.example.com/ws", "wss:// or ws://"),
            ("settings that are not TOML", "[server\nlisten".into(), ok_url, "not valid TOML"),
            ("allowed_origins that is not a list", GOOD.replace("listen = \"127.0.0.1:8443\"", "listen = \"127.0.0.1:8443\"\nallowed_origins = \"https://a\""), ok_url, "not a list"),
        ];
        for (what, source, url, expect) in &cases {
            let e = production_config(source, "backend/backend.toml", url).expect_err(what);
            assert!(e.contains(expect), "{what}: {e}");
        }
        println!("production settings: {} refusals, each names its setting", cases.len());
    }

    /// A Desktop application sends no `Origin` and a Mobile one its web view's: each is let in, and no page's origin is
    /// added; what the project says itself stays.
    #[test]
    fn an_applications_backend_lets_the_application_in_and_names_no_page() {
        let url = "wss://prc-server.invalid/ws";
        let of = |source: &str, serves| production_config_for(source, "backend/backend.toml", url, serves).unwrap_or_else(|e| panic!("{serves:?}: {e}"));
        let desktop = of(GOOD, Serves::Desktop);
        assert!(desktop.text.contains("allow_missing_origin = true") && !desktop.text.contains("allowed_origins"), "{}", desktop.text);
        assert!(desktop.uses_wss && desktop.text.contains("# the project's own comment"));
        let said = GOOD.replace("listen = \"127.0.0.1:8443\"", "listen = \"127.0.0.1:8443\"\nallow_missing_origin = false\nallowed_origins = [\"https://tool.example.com\"]");
        let kept = of(&said, Serves::Desktop);
        assert!(kept.text.contains("allow_missing_origin = false") && kept.text.contains("[\"https://tool.example.com\"]"), "{}", kept.text);
        let mobile = of(&said, Serves::Mobile);
        assert!(mobile.text.contains("allowed_origins = [\"https://tool.example.com\", \"tauri://localhost\", \"http://tauri.localhost\", \"https://tauri.localhost\"]"), "{}", mobile.text);
        assert!(!of(GOOD, Serves::Mobile).text.contains("allow_missing_origin"));
        for p in [&desktop, &kept, &mobile] {
            assert!(!p.text.contains("prc-server.invalid"), "no page's origin: {}", p.text);
        }
    }

    /// The Check of a Desktop and of a Mobile project: its Backend is what is packaged, so one without is refused; a
    /// Mobile one suggests the server its application calls, and says when that is not on the site's port; a Desktop
    /// one's server has a page that says the project's name and no more, and a Mobile one's has none (spec 127 R7).
    #[test]
    fn a_desktop_or_mobile_project_is_packaged_for_its_backend_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let project = |name: &str, more: &str| {
            let dir = tmp.path().join(name);
            std::fs::create_dir_all(dir.join("backend")).unwrap();
            let manifest = dir.join(format!("{name}.project.toml"));
            std::fs::write(&manifest, format!("[project]\nname = \"{name} & Co\"\nversion = \"1.0.0\"\n{more}")).unwrap();
            std::fs::write(dir.join("backend").join("backend.toml"), GOOD).unwrap();
            (dir, manifest)
        };
        let mobile = "kind = \"mobile\"\n\n[mobile]\nplatform = \"android\"\ndevice = \"phone\"\nbackend_url = \"wss://shop.example.com:9443/ws\"\n";
        for (name, more, serves, server) in [("Desk", "", Serves::Desktop, ""), ("Phone", mobile, Serves::Mobile, "shop.example.com")] {
            let (dir, manifest) = project(name, more);
            let e = check_project(&manifest).err().expect("no Backend");
            assert!(matches!(&e, PackageError::Refused(why) if why.contains("no Backend (backend/exports.toml)")), "{e}");
            std::fs::write(dir.join("backend").join("exports.toml"), "[contract]\nversion = \"1.0.0\"\n").unwrap();
            let c = check_project(&manifest).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((c.name.as_str(), c.serves, c.server_name.as_str(), c.request.is_none()), (format!("{name} & Co").as_str(), serves, server, true));
            let mut began = false;
            let page = make_page(&c, || began = true).unwrap();
            assert!(!began, "there is no page to build");
            assert_eq!(c.insights.notes.iter().any(|n| n.contains("port 9443") && n.contains("port 443")), serves == Serves::Mobile, "{:?}", c.insights.notes);
            let entries = zip_entries(&dir, &page.bundle, None, &c.insights).unwrap();
            assert_eq!(entries.iter().filter(|e| e.name.starts_with("web/")).count(), usize::from(serves == Serves::Desktop));
            if serves == Serves::Mobile {
                continue;
            }
            let html = std::fs::read_to_string(page.bundle.join("index.html")).unwrap();
            assert!(html.contains(&format!("<h1>{name} &amp; Co</h1>")), "{html}");
            assert!(page.headers.iter().any(|(k, v)| k == "Content-Security-Policy" && v.contains("default-src 'none'")));
            let left = page.bundle.clone();
            drop(page);
            assert!(!left.exists(), "the page's folder goes away");
        }
    }

    /// Spec 127 R6: a phone calls the address its application was built with, so one it could not reach stops the
    /// package at the first step, naming the setting; and which projects Package Project packs for a server.
    #[test]
    fn a_mobile_application_must_call_a_server_a_phone_can_reach() {
        for (url, host, port) in [
            ("wss://app.example.com/ws", "app.example.com", None),
            (" WSS://App.Example.com:443/ws/ ", "app.example.com", None),
            ("wss://app.example.com:9443/ws?v=1", "app.example.com", Some(9443)),
            ("wss://203.0.113.7/ws", "203.0.113.7", None),
            ("wss://100.128.0.1/ws", "100.128.0.1", None),
            ("wss://local.example.com/ws", "local.example.com", None),
        ] {
            assert_eq!(mobile_address(url), Ok((host.to_owned(), port)), "{url}");
        }
        let private = |h: &str| AddressProblem::Private(h.to_owned());
        for (url, want) in [
            ("", AddressProblem::Missing),
            ("  ", AddressProblem::Missing),
            ("ws://app.example.com/ws", AddressProblem::NotSecure("ws://app.example.com/ws".into())),
            ("https://app.example.com/ws", AddressProblem::NotSecure("https://app.example.com/ws".into())),
            ("wss://127.0.0.1:8443/ws", private("127.0.0.1")),
            ("wss://localhost/ws", private("localhost")),
            ("wss://app.localhost/ws", private("app.localhost")),
            ("wss://my-mac.local/ws", private("my-mac.local")),
            ("wss://[::1]/ws", private("[::1]")),
            ("wss://10.1.2.3/ws", private("10.1.2.3")),
            ("wss://172.16.0.9/ws", private("172.16.0.9")),
            ("wss://192.168.0.10/ws", private("192.168.0.10")),
            ("wss://169.254.3.4/ws", private("169.254.3.4")),
            ("wss://100.64.0.1/ws", private("100.64.0.1")),
            ("wss:///ws", AddressProblem::Host("wss:///ws".into())),
            ("wss://user@app.example.com/ws", AddressProblem::Host("wss://user@app.example.com/ws".into())),
            ("wss://[2001:db8::7]/ws", AddressProblem::Host("wss://[2001:db8::7]/ws".into())),
            ("wss://app.example.com", AddressProblem::Path("wss://app.example.com".into())),
            ("wss://app.example.com/socket", AddressProblem::Path("wss://app.example.com/socket".into())),
        ] {
            let said = mobile_address(url).expect_err(url);
            assert_eq!(said, want, "{url}");
            assert!(said.to_string().contains("[mobile] backend_url") && said.to_string().contains("Project Settings"), "{said}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!([ProjectKind::Web, ProjectKind::Mobile, ProjectKind::Desktop].map(|k| packs_for_a_server(k, dir)), [true, false, false], "no Backend");
        std::fs::create_dir_all(dir.join("backend")).unwrap();
        std::fs::write(dir.join("backend").join("exports.toml"), "[contract]\nversion = \"1.0.0\"\n").unwrap();
        std::fs::write(dir.join("backend").join("backend.toml"), GOOD).unwrap();
        assert_eq!([ProjectKind::Web, ProjectKind::Mobile, ProjectKind::Desktop].map(|k| packs_for_a_server(k, dir)), [true, true, false]);
        let manifest = dir.join("Phone.project.toml");
        std::fs::write(&manifest, "[project]\nname = \"Phone\"\nversion = \"1.0.0\"\nkind = \"mobile\"\n\n[mobile]\nplatform = \"android\"\ndevice = \"phone\"\nbackend_url = \"ws://127.0.0.1:8443/ws\"\n").unwrap();
        let to = dir.join("out");
        let mut steps = Vec::new();
        let e = package_web(&manifest, &to, &PackageOptions::default(), &mut |s| steps.push(s)).unwrap_err();
        assert!(matches!(&e, PackageError::Refused(why) if why.contains("does not begin with wss://")), "{e}");
        assert_eq!((steps, to.exists()), (vec![Step::Check], false), "nothing was built or written");
    }

    /// Spec 122: the folders a package may go into, and the ones it may not.
    #[test]
    fn a_package_goes_only_where_it_replaces_nothing_but_a_package() {
        let root = std::env::temp_dir().join(format!("prc-dest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("Shop");
        std::fs::create_dir_all(project.join("webforms")).unwrap();
        std::fs::write(project.join("Shop.project.toml"), "").unwrap();
        let dist_backend = all_systems_dir(&project);
        std::fs::create_dir_all(&dist_backend).unwrap();
        std::fs::write(dist_backend.join("README.txt"), "an old package with no marker").unwrap();
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let earlier = root.join("earlier");
        std::fs::create_dir_all(&earlier).unwrap();
        std::fs::write(earlier.join(PACKAGE_MARKER), "").unwrap();
        std::fs::write(earlier.join("README.txt"), "").unwrap();
        let theirs = root.join("theirs");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("photo.jpg"), "").unwrap();
        let ok = [dist_backend.clone(), root.join("new"), empty.clone(), earlier.clone(), project.join("pkg")];
        for d in &ok {
            assert_eq!(check_destination(d, &project), Ok(()), "{}", d.display());
        }
        let refused = [
            (project.clone(), "not a package"),
            (root.clone(), "not a package"),
            (theirs.clone(), "not a package"),
            (theirs.join("photo.jpg"), "is a file"),
            (root.join("missing").join("pkg"), "does not exist"),
            (PathBuf::from("pkg"), "absolute path"),
            (root.join("new").join("..").join("theirs"), "must not go through .."),
            // The top of the disk: `/`, or `C:\` on Windows (where `/` is not an absolute path).
            (root.ancestors().last().unwrap().to_path_buf(), "choose a folder inside it"),
        ];
        for (d, want) in &refused {
            let e = check_destination(d, &project).unwrap_err();
            assert!(e.contains(want), "{}: {e}", d.display());
        }
        assert_eq!(package_destination(&project, None), dist_backend);
        assert_eq!(package_destination(&project, Some(&empty)), empty);
        let _ = std::fs::remove_dir_all(&root);
        println!("package folder: {} accepted, {} refused", ok.len(), refused.len());
    }

    /// Spec 121: `[auth] own_sessions = true` is a choice of its own; it is installed only when every export is public.
    #[test]
    fn own_sessions_is_accepted_and_every_export_must_be_public() {
        let own = "[server]\nlisten = \"127.0.0.1:8443\"\n\n[auth]\nown_sessions = true\n";
        let p = production_config(own, "backend/backend.toml", "wss://oficina.example.com/ws").unwrap_or_else(|e| panic!("{e}"));
        assert!(p.own_sessions && p.text.contains("own_sessions = true"), "{}", p.text);
        assert!(!production_config(GOOD, "x", "wss://oficina.example.com/ws").unwrap().own_sessions, "an issuer is not own sessions");
        let none = production_config("[server]\nlisten = \"127.0.0.1:8443\"\n", "backend/backend.toml", "wss://o.example.com/ws").unwrap_err();
        assert!(none.contains("[auth] own_sessions = true"), "the refusal names the third choice: {none}");
        let all_public = "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"HEALTH\"\npublic = true\n\n[[export]]\nprogram = \"CNDLOGIN\"\npublic = true\n";
        assert_eq!(own_sessions_check(all_public), Ok(()));
        assert_eq!(own_sessions_check(&format!("{all_public}\n[[export]]\nprogram = \"SEND-REPORT\"\ninternal = true\n")), Ok(()), "no caller reaches it");
        let one = own_sessions_check(&format!("{all_public}\n[[export]]\nprogram = \"CNDMENU\"\n")).unwrap_err();
        assert!(one.contains("CNDMENU in backend/exports.toml is not public"), "{one}");
        let two = own_sessions_check(&format!("{all_public}\n[[export]]\nprogram = \"A\"\npublic = false\n\n[[export]]\nprogram = \"B\"\n")).unwrap_err();
        assert!(two.contains("A, B in backend/exports.toml are not public"), "{two}");
        // A file with CRLF line ends in part, as cnd-prc-project's, reads the same.
        assert_eq!(own_sessions_check(&all_public.replace("CNDLOGIN\"\npublic", "CNDLOGIN\"\r\npublic")), Ok(()));
        println!("own_sessions: accepted, named in the refusal, 1 and 2 closed exports named, CRLF read");
    }

    /// BUG-032: the package carries the project's SQL connections, and the installer asks who signs in to each server.
    #[test]
    fn the_sql_connections_go_beside_backend_toml() {
        use cobolt_forms::connections::SqlConnection;
        let sqlite = |name: &str, path: &str| SqlConnection { path: path.into(), ..SqlConnection::new(name) };
        let server = SqlConnection { backend: "postgresql".into(), host: "db.example.com".into(), database: "stock".into(), user: "dev".into(), ..SqlConnection::new("STOCK") };
        let mut p = production_config(GOOD, "x", "wss://oficina.example.com/ws").unwrap();
        let asked = p.required_secrets.len();
        let notes = add_sql_connections(&mut p, "Shop.project", &[sqlite("LEDGER", "data/ledger.db"), sqlite("OLD", "/srv/old.db"), server]);
        assert_eq!(p.required_secrets[asked..], ["SHOP_PROJECT_SQL_STOCK_USER", "SHOP_PROJECT_SQL_STOCK_PASSWORD"]);
        assert!(notes.len() == 1 && notes[0].contains("OLD") && notes[0].contains("/srv/old.db"), "{notes:?}");
        let text = p.sql_connections.clone().unwrap();
        assert!(text.contains("path = \"data/ledger.db\"") && text.contains("host = \"db.example.com\"") && !text.contains("user = "), "{text}");

        let root = std::env::temp_dir().join(format!("prc-package-sql-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (project, bundle, exe) = fixture(&root);
        let names = |p: &Production| zip_entries(&project, &bundle, Some((&exe, p)), &Default::default()).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert!(names(&p).contains(&"sql-connections.toml".to_string()), "{:?}", names(&p));
        add_sql_connections(&mut p, "Shop.project", &[]);
        assert!(!names(&p).contains(&"sql-connections.toml".to_string()), "no connection, no file");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// BUG-029: a Backend whose cookie key comes from a variable or a file is given a key it accepts while its settings are
    /// checked: 32 bytes, as 64 hexadecimal digits.
    #[cfg(unix)]
    #[test]
    fn the_settings_are_checked_with_secrets_that_are_also_keys() {
        use std::os::unix::fs::PermissionsExt;
        let bytes: Vec<u8> = (0..STAND_IN.len() / 2).map(|i| u8::from_str_radix(&STAND_IN[2 * i..2 * i + 2], 16).unwrap()).collect();
        assert_eq!(bytes, b"harmless".repeat(4));
        let dir = std::env::temp_dir().join(format!("prc-stand-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // It says what it was given, as a Backend says what is wrong with its settings.
        let exe = dir.join("backend");
        std::fs::write(&exe, "#!/bin/sh\ncat secret-1.txt >&2\nprintf ' %s' \"$PR_COOKIE_KEY\" >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let toml = "[server]\nlisten = \"127.0.0.1:8443\"\n\n[identity]\nprovider = \"keycloak\"\ncookie_key = \"env:PR_COOKIE_KEY\"\n\n[identity.settings]\nissuer = \"https://login.example.com/realms/shop\"\nclient_id = \"shop\"\nclient_secret = \"file:/etc/shop/secret\"\n";
        let production = production_config(toml, "backend/backend.toml", "wss://shop.example.com/ws").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(production.required_secrets, ["PR_COOKIE_KEY"]);
        let said = prove(&production, &exe).unwrap_err();
        assert!(said.ends_with(&format!("{STAND_IN} {STAND_IN}")), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project folder with a bundle, a Backend, data and a knowledge base, built by hand.
    fn fixture(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let project = root.join("proj");
        let bundle = project.join("dist").join("web");
        for (rel, text) in [
            ("dist/web/index.html", "<html></html>"),
            ("dist/web/app.12345678.js", "js"),
            ("dist/web/hosting/nginx.conf", "hosted elsewhere"),
            ("dist/web/hosting/deploy/README-en.md", "kit"),
            ("dist/web/app.js.map", "map"),
            ("dist/web/.well-known/security.txt", "Contact: x"),
            ("data/customers.dat", "rec1"),
            ("data/sub/orders.dat", "rec2"),
            ("data/customers.dat.lck", ""),
            ("data/insights/subscriptions.toml", "who receives what"),
            ("data/insights/sharing/sales.json", "who may open it"),
            ("data/deliveries/monday/ana/2026-12-28-0730/overview.pdf", "hers"),
            ("assets/KB/index.json", "{}"),
            ("forms/main.cfrm", "a form"),
            ("src/COMMON.cbl", "cobol"),
            ("generated/main.cbl", "cobol"),
            ("bin/app-backend", "ELF"),
            ("bin/sbom.cdx.json", "{}"),
        ] {
            let p = project.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        (project.clone(), bundle, project.join("bin").join("app-backend"))
    }

    fn listing(zip_path: &Path) -> Vec<String> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(zip_path).unwrap()).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().into_owned()).collect()
    }

    /// Spec 117 T59: the insights' deployment goes into the zip with the Backend that serves it, and not into a site
    /// with no Backend.
    #[test]
    fn the_zip_carries_the_insights_beside_their_backend() {
        use crate::insight_deploy::{Content, Deployment};
        let tmp = tempfile::tempdir().unwrap();
        let (project, bundle, exe) = fixture(tmp.path());
        let page = project.join("insights/sales/versions/v0001/bundle/index.html");
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(&page, "<p>v1</p>").unwrap();
        let deployed = Deployment {
            target: cobolt_insight::state::PRODUCTION,
            files: vec![
                ("insights/sales/versions/v0001/bundle/index.html".into(), Content::File(page.clone())),
                ("web/insights/sales/v0001/index.html".into(), Content::File(page)),
                ("insights/sales/target.toml".into(), Content::Made(b"format = 1\n".to_vec())),
                ("web/insights/sales/live.json".into(), Content::Made(b"{\"version\":1}\n".to_vec())),
            ],
            notes: vec![],
            insights: vec!["sales".into()],
        };
        let production = production_config(GOOD, "backend/backend.toml", "wss://oficina.example.com/ws").unwrap();
        let with = tmp.path().join("with.zip");
        write_zip(&with, zip_entries(&project, &bundle, Some((&exe, &production)), &deployed).unwrap()).unwrap();
        let names = listing(&with);
        for want in ["insights/sales/versions/v0001/bundle/index.html", "web/insights/sales/v0001/index.html", "insights/sales/target.toml", "web/insights/sales/live.json", "web/index.html", "backend.toml"] {
            assert!(names.iter().any(|x| x == want), "{want}: {names:?}");
        }
        let mut z = zip::ZipArchive::new(std::fs::File::open(&with).unwrap()).unwrap();
        let mut live = String::new();
        std::io::Read::read_to_string(&mut z.by_name("web/insights/sales/live.json").unwrap(), &mut live).unwrap();
        assert_eq!(live, "{\"version\":1}\n");
        let site = tmp.path().join("site.zip");
        write_zip(&site, zip_entries(&project, &bundle, None, &deployed).unwrap()).unwrap();
        assert!(!listing(&site).iter().any(|x| x.contains("insights/")), "no Backend, no insights");
    }

    #[test]
    fn the_zip_holds_what_runs_and_nothing_else_and_is_the_same_bytes_twice() {
        let started = Instant::now();
        let tmp = tempfile::tempdir().unwrap();
        let (project, bundle, exe) = fixture(tmp.path());
        let production = production_config(GOOD, "backend/backend.toml", "wss://oficina.example.com/ws").unwrap();
        let entries = || zip_entries(&project, &bundle, Some((&exe, &production)), &Default::default()).unwrap();
        let (a, b) = (tmp.path().join("a.zip"), tmp.path().join("b.zip"));
        let (bytes_a, sha_a, n) = write_zip(&a, entries()).unwrap();
        let (bytes_b, sha_b, _) = write_zip(&b, entries()).unwrap();
        assert_eq!((bytes_a, &sha_a), (bytes_b, &sha_b), "the same inputs give the same bytes");
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        let names = listing(&a);
        assert_eq!(n, names.len());
        for want in ["web/index.html", "web/app.12345678.js", "web/.well-known/security.txt", "bin/app-backend", "bin/sbom.cdx.json", "backend.toml", "data/customers.dat", "data/sub/orders.dat", "assets/KB/index.json", "LICENSE", "NOTICE", "NOTICE-RUNTIME.txt"] {
            assert!(names.iter().any(|x| x == want), "{want} is in the zip: {names:?}");
        }
        for bad in ["hosting", "forms/", "src/", "generated/", "agentic_ai", ".cfrm", ".wcfrm", ".cbl", ".map", "Project KB", ".pdb", ".lck", "subscriptions", "deliveries", "sharing"] {
            assert!(!names.iter().any(|x| x.contains(bad)), "{bad} must not be in the zip: {names:?}");
        }
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "entries are in name order");
        // The production settings, and the modes, are what the script expects.
        let mut z = zip::ZipArchive::new(std::fs::File::open(&a).unwrap()).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut z.by_name("backend.toml").unwrap(), &mut text).unwrap();
        assert!(text.contains("allowed_origins"));
        assert_eq!(z.by_name("bin/app-backend").unwrap().system(), zip::System::Unix, "made as a Unix entry on every host, so `unzip` keeps the modes");
        assert_eq!(z.by_name("bin/app-backend").unwrap().unix_mode(), Some(0o100755));
        assert_eq!(z.by_name("web/index.html").unwrap().unix_mode(), Some(0o100644));
        // A project with no Backend: the site only.
        let site_only = tmp.path().join("site.zip");
        write_zip(&site_only, zip_entries(&project, &bundle, None, &Default::default()).unwrap()).unwrap();
        let site = listing(&site_only);
        assert!(site.iter().all(|x| x.starts_with("web/") || x == "LICENSE" || x.starts_with("NOTICE")), "{site:?}");
        println!(
            "zip: {n} entries, {bytes_a} bytes, sha256 {}..., twice byte-equal; hosting/forms/src/generated/maps left out; site-only has {} entries; {} ms",
            &sha_a[..12],
            site.len(),
            started.elapsed().as_millis()
        );
    }

    fn elf_stand_in(tag: u8) -> Vec<u8> {
        let mut bytes = vec![0x7f, b'E', b'L', b'F'];
        bytes.extend((0..2048u32).map(|i| (i as u8).wrapping_add(tag)));
        bytes
    }

    #[test]
    fn the_twin_is_the_same_payload_on_this_machines_runner() {
        let started = Instant::now();
        let tmp = tempfile::tempdir().unwrap();
        let (other_runner, own_runner) = (elf_stand_in(1), elf_stand_in(2));
        let payload: Vec<u8> = b"the application's payload ".repeat(64);
        let shipped = cobolt_program_package::embed(&other_runner, &payload, "app-backend").unwrap();
        let (shipped_path, own_path) = (tmp.path().join("app-backend"), tmp.path().join("prc-backend-runner"));
        std::fs::write(&shipped_path, &shipped).unwrap();
        std::fs::write(&own_path, &own_runner).unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&work).unwrap();

        let twin = twin_of(&shipped_path, &own_path, &work).unwrap();
        let twin_bytes = std::fs::read(&twin).unwrap();
        assert!(twin_bytes.starts_with(&own_runner), "the twin begins with this machine's runner, whole");
        assert!(!twin_bytes.starts_with(&other_runner), "and not with the other system's");
        assert_eq!(cobolt_program_package::locate(&twin_bytes).unwrap(), payload.as_slice(), "the payload inside the twin is the one the shipped file carries");
        assert_eq!(cobolt_program_package::locate(&shipped).unwrap(), payload.as_slice());
        assert_eq!(std::fs::read(&shipped_path).unwrap(), shipped, "the shipped file is not touched");

        // A file with no payload is said so, not run.
        let bare = tmp.path().join("bare");
        std::fs::write(&bare, &other_runner).unwrap();
        let why = twin_of(&bare, &own_path, &work).unwrap_err();
        assert!(why.contains("holds no payload"), "{why}");
        // A runner that is not there is said so.
        let why = twin_of(&shipped_path, &tmp.path().join("nowhere"), &work).unwrap_err();
        assert!(why.contains("cannot read"), "{why}");
        println!("twin: payload of {} bytes, {} bytes shipped, {} bytes twin, same payload; no payload and no runner are refused; {} ms", payload.len(), shipped.len(), twin_bytes.len(), started.elapsed().as_millis());
    }

    #[test]
    fn the_two_files_are_named_for_the_system_the_package_is_for() {
        let linux = System { os: Os::Linux, arch: cobolt_compiler::backend_runners::Arch::X86_64 };
        let mac = System { os: Os::MacOs, arch: cobolt_compiler::backend_runners::Arch::Aarch64 };
        let windows = System { os: Os::Windows, arch: cobolt_compiler::backend_runners::Arch::X86_64 };
        for (system, ext) in [(Some(linux), "sh"), (Some(mac), "sh"), (Some(windows), "ps1"), (None, TargetOs::host().script_ext())] {
            assert_eq!(file_names("Power Oficina", system), ["Power-Oficina.zip".to_string(), format!("Power-Oficina-install.{ext}")], "{system:?}");
        }
        assert_eq!(target_os(Some(linux)), TargetOs::Linux);
        assert_eq!(target_os(None), TargetOs::host());
    }

    #[test]
    fn the_file_stem_is_one_a_file_can_hold() {
        for (project, want) in [("PowerOficina", "PowerOficina"), ("Power Oficina", "Power-Oficina"), ("a/b:c", "a-b-c"), ("***", "app"), ("Ação", "A-o")] {
            assert_eq!(file_stem(project), want, "{project}");
        }
    }

    #[test]
    fn a_project_that_is_not_web_is_refused_before_anything_is_written() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        let missing = tmp.path().join("nope.project.toml");
        let mut steps = Vec::new();
        let e = package_web(&missing, &out, &PackageOptions { lang: "en".into(), ..Default::default() }, &mut |s| steps.push(s)).unwrap_err();
        assert!(matches!(e, PackageError::Refused(_)), "{e}");
        assert_eq!(steps, [Step::Check], "a refusal stops at the first step");
        assert!(!out.exists(), "and the chosen folder was not made");
    }
}
