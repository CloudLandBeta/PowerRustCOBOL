// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A connector (spec 118 T22, R19 tier 3, R22–R24): an outside service an Enrich step asks, described by a `.cconn` in
//! `insights/reference/`. It is the provider `web.<name>`.
//!
//! ```toml
//! format = 1
//! name = "companies"
//! label = "Company details from Acme Data"
//! sends_to = "Acme Data"            # who receives the values: shown in the Studio and in every message
//! licence = "CC0-1.0"
//! url = "https://acme.example/terms"
//!
//! [request]
//! url = "https://api.acme.example/v1/companies?ids={id}"
//! batch = 50                        # values in one request, separated by commas (1, the default: one per request)
//! per_minute = 60
//! auth = { env = "ACME_DATA_KEY", header = "Authorization", prefix = "Bearer " }
//!
//! [[inputs]]
//! name = "id"
//!
//! [response]
//! items = "/data"                   # where a batch's records are, and which value each is about
//! about = "/id"
//!
//! [[outputs]]
//! name = "legal_name"
//! from = "/attributes/name"         # a JSON pointer inside the record
//! ```
//!
//! **What leaves the Backend, and when.** Only the values the step maps to the inputs, only to the address above, and
//! only while a materialized query is refreshed: a reader's query and the IDE's preview never send anything. A row
//! with an empty input is not sent. The key is read in the Backend, from the environment variable the file names; the
//! file, a flow, the Studio and every message are without it. No message holds a value that was sent.
//!
//! **What comes back is kept** ([`Cache`], R21) in the Backend's folder, so a value is sent once per expiry: by
//! connector and input values (their SHA-256, not the values), until the step's `expiry_days`. What the service does
//! not know is kept too. Changing the connector's request, inputs, response or outputs empties its cache.
//!
//! The requests themselves go through [`Outside`], which the Backend gives to a refresh and to nothing else.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Provenance, Tier};
use crate::flow::{Provider, ProviderColumn, Sensitivity, Step};
use crate::formula::{Type, Value};
use crate::model::ColumnType;

/// The `.cconn` format this version reads.
pub const CONNECTOR_FORMAT: u32 = 1;

/// The file's extension.
pub const EXTENSION: &str = "cconn";

/// The caches' folder, relative to the Backend's.
pub const CACHE_DIR: &str = "data/insights/enrichment";

/// How long an answer is kept when the step does not say (R21).
pub const DEFAULT_EXPIRY_DAYS: u32 = 30;

/// The longest a step may keep an answer.
pub const MAX_EXPIRY_DAYS: u32 = 3650;

/// How many times a request is sent again when the service is busy or cannot be reached.
const RETRIES: u32 = 3;

/// The longest wait a service's `Retry-After` is given.
const LONGEST_WAIT: u64 = 120;

/// A cache is written every so many requests, so a refresh that is stopped keeps what was paid for.
const SAVE_EVERY: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    #[default]
    Get,
    Post,
}

impl Method {
    pub fn word(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

/// Where the operator's key is, and the header it is sent in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    /// The environment variable of the Backend that holds it.
    pub env: String,
    #[serde(default = "authorization")]
    pub header: String,
    /// What comes before the key in the header (`Bearer `).
    #[serde(default)]
    pub prefix: String,
}

fn authorization() -> String {
    "Authorization".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub method: Method,
    /// The address, `{input}` where a value goes: in its path or query, never in the host.
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// A POST's JSON, `{input}` inside a text where a value goes.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub auth: Option<Auth>,
    #[serde(default = "one")]
    pub batch: usize,
    #[serde(default = "sixty")]
    pub per_minute: u32,
    #[serde(default = "thirty")]
    pub timeout_seconds: u32,
    /// Allows `http://` to another machine, for a service inside the operator's own network.
    #[serde(default)]
    pub plain_http: bool,
}

fn one() -> usize {
    1
}
fn sixty() -> u32 {
    60
}
fn thirty() -> u32 {
    30
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub name: String,
    #[serde(default = "text", rename = "type")]
    pub ty: ColumnType,
}

fn text() -> ColumnType {
    ColumnType::Text
}

/// Where a record is in what the service answers, as JSON pointers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    /// One value per request: the record itself; the whole answer when not given.
    #[serde(default)]
    pub record: Option<String>,
    /// Several values per request: the list of records.
    #[serde(default)]
    pub items: Option<String>,
    /// Inside each of `items`, the value it is about.
    #[serde(default)]
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub name: String,
    #[serde(default = "text", rename = "type")]
    pub ty: ColumnType,
    /// A JSON pointer inside the record.
    pub from: String,
    #[serde(default)]
    pub sensitivity: Option<Sensitivity>,
}

/// A `.cconn`, read and checked: the provider.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Who receives the values.
    pub sends_to: String,
    #[serde(default)]
    pub licence: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// What must be shown beside a value of it.
    #[serde(default)]
    pub attribution: Option<String>,
    pub request: Request,
    pub inputs: Vec<Input>,
    #[serde(default)]
    pub response: Response,
    pub outputs: Vec<Output>,
    /// `web.<name>`.
    #[serde(skip)]
    provider: String,
}

/// The `{name}` places of `text`, in order; braces of anything else are left alone.
fn places(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        rest = &rest[i + 1..];
        let end = rest.find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')).unwrap_or(rest.len());
        if end > 0 && rest[end..].starts_with('}') {
            out.push(&rest[..end]);
        }
    }
    out
}

/// `text` with each `{name}` place written as `value` says, in one pass, so a value that looks like a place stays as
/// it is; a name `value` does not know is left alone.
fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let known = places(rest).first().filter(|n| rest[1..].starts_with(**n)).and_then(|n| value(n).map(|v| (v, n.len() + 2)));
        match known {
            Some((v, len)) => {
                out.push_str(&v);
                rest = &rest[len..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `url`'s scheme and host (with its port), or `None` when it has none.
fn address(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    (!host.is_empty()).then_some((scheme, host))
}

fn is_this_machine(host: &str) -> bool {
    let name = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback())
}

impl Connector {
    /// Reads a `.cconn`: its format, no credential in it, no member it does not know, and what it asks makes sense.
    pub fn from_toml(text: &str) -> Result<Connector, String> {
        let mut c: Connector = crate::model::toml_file::read(text, CONNECTOR_FORMAT).map_err(|e| e.to_string())?;
        c.provider = format!("web.{}", c.name);
        c.check()?;
        Ok(c)
    }

    fn check(&self) -> Result<(), String> {
        if !crate::model::is_logical_name(&self.name) {
            return Err(format!("name: {} must be lower case letters, digits and _, starting with a letter", self.name));
        }
        if self.sends_to.trim().is_empty() {
            return Err("sends_to: say who receives the values".into());
        }
        let r = &self.request;
        let Some((scheme, host)) = address(&r.url) else { return Err("request.url: must be an address such as https://api.example.com/v1/items?id={id}".into()) };
        if host.contains(['{', '@']) {
            return Err("request.url: the host is fixed: it takes no value and holds no user or password".into());
        }
        match scheme {
            "https" => {}
            "http" if r.plain_http || is_this_machine(host) => {}
            "http" => return Err("request.url: http:// sends the values in clear text. Use https://, or say plain_http = true for a service inside your own network".into()),
            _ => return Err(format!("request.url: {scheme}:// is not https://")),
        }
        if self.inputs.is_empty() {
            return Err("inputs: name at least one value to send".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for name in self.inputs.iter().map(|i| &i.name).chain(self.outputs.iter().map(|o| &o.name)) {
            if !crate::model::is_logical_name(name) {
                return Err(format!("{name}: a column's name is lower case letters, digits and _, starting with a letter"));
            }
        }
        for i in &self.inputs {
            if !seen.insert(&i.name) {
                return Err(format!("inputs: {} is named twice", i.name));
            }
        }
        let body = r.body.as_deref().unwrap_or("");
        let used: Vec<&str> = places(&r.url).into_iter().chain(places(body)).collect();
        for u in &used {
            if !self.inputs.iter().any(|i| i.name == *u) {
                return Err(format!("request: {{{u}}} is not one of the inputs"));
            }
        }
        if let Some(i) = self.inputs.iter().find(|i| !used.contains(&i.name.as_str())) {
            return Err(format!("inputs: {} is sent nowhere: put {{{}}} in the request's url or body", i.name, i.name));
        }
        if r.body.is_some() && r.method == Method::Get {
            return Err("request.body: only a POST has one".into());
        }
        if !body.is_empty() && serde_json::from_str::<serde_json::Value>(body).is_err() {
            return Err("request.body: must be JSON, each {input} inside a text".into());
        }
        for (k, v) in &r.headers {
            if v.contains(['\r', '\n']) || k.contains(['\r', '\n', ' ', ':']) || k.is_empty() {
                return Err(format!("request.headers: {k} is not a header"));
            }
        }
        if let Some(a) = &r.auth {
            let good = a.env.starts_with(|c: char| c.is_ascii_uppercase()) && a.env.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if !good {
                return Err(format!("request.auth.env: {} is not the name of an environment variable (capital letters, digits and _)", a.env));
            }
            if a.header.is_empty() || a.header.contains(['\r', '\n', ' ', ':']) || a.prefix.contains(['\r', '\n']) {
                return Err("request.auth.header: not a header".into());
            }
        }
        if !(1..=500).contains(&r.batch) {
            return Err("request.batch: 1 to 500 values in one request".into());
        }
        if !(1..=6000).contains(&r.per_minute) {
            return Err("request.per_minute: 1 to 6000 requests a minute".into());
        }
        if !(1..=300).contains(&r.timeout_seconds) {
            return Err("request.timeout_seconds: 1 to 300".into());
        }
        let s = &self.response;
        if r.batch > 1 {
            if self.inputs.len() != 1 || r.body.is_some() {
                return Err("request.batch: several values in one request need one input, in the url".into());
            }
            if s.items.is_none() || s.about.is_none() || s.record.is_some() {
                return Err("response: with a batch, say where the records are (items) and which value each is about (about)".into());
            }
        } else if s.items.is_some() || s.about.is_some() {
            return Err("response: items and about are for a batch; with one value per request, use record".into());
        }
        let pointers = [("response.record", &s.record), ("response.items", &s.items), ("response.about", &s.about)];
        for (at, p) in pointers.into_iter().filter_map(|(at, p)| p.as_ref().map(|p| (at.to_string(), p))).chain(self.outputs.iter().map(|o| (format!("outputs.{}.from", o.name), &o.from))) {
            if !p.is_empty() && !p.starts_with('/') {
                return Err(format!("{at}: {p} is not a JSON pointer; it starts with /"));
            }
        }
        if self.outputs.is_empty() {
            return Err("outputs: name at least one column".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for o in &self.outputs {
            if !seen.insert(&o.name) {
                return Err(format!("outputs: {} is named twice", o.name));
            }
        }
        Ok(())
    }

    /// The SHA-256 of what decides an answer: the request without its pace, the inputs, the response and the outputs. A
    /// cache of another definition is not this connector's.
    pub fn definition(&self) -> String {
        let r = &self.request;
        let v = serde_json::json!([r.method, r.url, r.headers, r.body, self.inputs, self.response, self.outputs]);
        crate::version::sha256_hex(v.to_string().as_bytes())
    }

    /// The message without the values: who was asked and what was wrong.
    fn says(&self, what: impl std::fmt::Display) -> String {
        format!("{} {what}", self.sends_to)
    }

    /// The request for `batch`, each row its inputs as text.
    fn request_for(&self, batch: &[&Vec<String>], key: Option<&str>) -> Call {
        let r = &self.request;
        let at = |name: &str| self.inputs.iter().position(|i| i.name == name);
        let url = fill(&r.url, |name| at(name).map(|k| batch.iter().map(|row| percent(&row[k])).collect::<Vec<_>>().join(",")));
        let body = r.body.as_deref().map(|b| {
            fill(b, |name| {
                let quoted = serde_json::Value::String(batch.first()?[at(name)?].clone()).to_string();
                Some(quoted[1..quoted.len() - 1].to_string())
            })
        });
        let mut headers: Vec<(String, String)> = r.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        if body.is_some() && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if let (Some(a), Some(key)) = (&r.auth, key) {
            headers.push((a.header.clone(), format!("{}{key}", a.prefix)));
        }
        Call { method: r.method, url, headers, body, timeout: Duration::from_secs(u64::from(r.timeout_seconds)) }
    }

    /// The record's outputs as text, `None` for what it does not give.
    fn read(&self, record: &serde_json::Value) -> Vec<Option<String>> {
        self.outputs.iter().map(|o| record.pointer(&o.from).and_then(plain)).collect()
    }

    fn typed(&self, texts: &[Option<String>]) -> Vec<Value> {
        self.outputs.iter().zip(texts).map(|(o, t)| Value::from_text(t.as_deref().map(str::trim).filter(|t| !t.is_empty()), Type::of_column(o.ty))).collect()
    }
}

/// A JSON value as a column's text: a list's plain values separated by commas; an object, or nothing, is `None`.
fn plain(v: &serde_json::Value) -> Option<String> {
    use serde_json::Value as J;
    match v {
        J::String(s) => Some(s.clone()),
        J::Number(n) => Some(n.to_string()),
        J::Bool(b) => Some(if *b { "TRUE" } else { "FALSE" }.into()),
        J::Array(a) => {
            let all: Vec<String> = a.iter().filter(|x| !x.is_array()).filter_map(plain).collect();
            (!all.is_empty()).then(|| all.join(", "))
        }
        J::Null | J::Object(_) => None,
    }
}

/// `text` as a part of an address: everything but letters, digits and `-._~` written as `%XX`.
fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// One request, ready to send. Its `Debug` hides everything but the method: the address holds the values and a header
/// may hold the key.
#[derive(Clone, PartialEq, Eq)]
pub struct Call {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout: Duration,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Call({} …)", self.method.word())
    }
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    /// `Retry-After` in seconds, when the service gave one.
    pub retry_after: Option<u64>,
    pub body: String,
}

/// The world outside the Backend, given to a refresh (`cobolt_server::outside`) and to nothing else.
pub trait Outside: Send + Sync {
    /// Sends `call`, following no redirect, so the values and the key go to the connector's address only. `Err` when
    /// there was no answer; its text never holds the address.
    fn send(&self, call: &Call) -> Result<Reply, String>;
    /// The environment variable `name` of the Backend.
    fn key(&self, name: &str) -> Option<String>;
    /// Waits, or says why the refresh stops.
    fn wait(&self, time: Duration) -> Result<(), String>;
    /// Now, in seconds since 1970.
    fn now(&self) -> i64;
}

impl Provider for Connector {
    fn name(&self) -> &str {
        &self.provider
    }
    fn tier(&self) -> Tier {
        Tier::Vendor
    }
    fn about(&self) -> String {
        self.label.clone().unwrap_or_else(|| format!("Asks {}.", self.sends_to))
    }
    fn sends_to(&self) -> Option<&str> {
        Some(&self.sends_to)
    }
    fn connector(&self) -> Option<&Connector> {
        Some(self)
    }
    fn sources(&self) -> Vec<Provenance> {
        vec![Provenance {
            name: self.sends_to.clone(),
            release: String::new(),
            licence: self.licence.clone().unwrap_or_default(),
            url: self.url.clone().unwrap_or_default(),
            attribution: self.attribution.clone(),
        }]
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        self.inputs.iter().map(|i| (i.name.clone(), i.ty)).collect()
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        self.outputs
            .iter()
            .map(|o| ProviderColumn {
                name: o.name.clone(),
                ty: o.ty,
                sensitivity: o.sensitivity.or_else(|| crate::classify::by_name(&o.name).map(|f| f.sensitivity)).unwrap_or_default(),
            })
            .collect()
    }
    /// Outside a refresh nothing is sent.
    fn lookup(&self, _: &[Value]) -> Result<Vec<Value>, String> {
        Err(format!("this step sends values to {}, so it runs only when the query is refreshed, in the Backend. The steps before it can be previewed.", self.sends_to))
    }
}

/// One kept answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// When it was asked, in seconds since 1970.
    at: i64,
    /// Until when the step that asked keeps it.
    until: i64,
    values: Vec<Option<String>>,
}

/// A connector's kept answers: `data/insights/enrichment/web.<name>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Cache {
    #[serde(default)]
    definition: String,
    #[serde(default)]
    entries: BTreeMap<String, Kept>,
}

impl Cache {
    pub fn path(root: &Path, provider: &str) -> PathBuf {
        root.join(CACHE_DIR).join(format!("{provider}.json"))
    }

    /// The answers kept for `c`; none when there is no file, or it is another definition's or damaged.
    fn load(root: &Path, c: &Connector) -> Cache {
        let definition = c.definition();
        std::fs::read_to_string(Cache::path(root, &c.provider))
            .ok()
            .and_then(|t| serde_json::from_str::<Cache>(&t).ok())
            .filter(|k| k.definition == definition)
            .unwrap_or(Cache { definition, entries: BTreeMap::new() })
    }

    /// Writes it by a temporary file and a rename, without what has expired, together with what another refresh wrote
    /// meanwhile.
    fn save(&mut self, root: &Path, c: &Connector, now: i64) -> Result<(), String> {
        for (k, other) in Cache::load(root, c).entries {
            match self.entries.get(&k) {
                Some(mine) if mine.at >= other.at => {}
                _ => {
                    self.entries.insert(k, other);
                }
            }
        }
        self.entries.retain(|_, k| k.until > now);
        let path = Cache::path(root, &c.provider);
        let fail = |e: std::io::Error| format!("The answers of {} could not be kept in {}: {e}", c.sends_to, path.display());
        std::fs::create_dir_all(path.parent().expect("a cache's folder")).map_err(fail)?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(self).expect("a cache is JSON")).map_err(fail)?;
        std::fs::rename(&tmp, &path).map_err(fail)
    }

    /// The key of `inputs`: their SHA-256, so the file does not list what was sent.
    fn key(inputs: &[String]) -> String {
        crate::version::sha256_hex(serde_json::json!(inputs).to_string().as_bytes())
    }
}

/// Removes the answers kept for `provider` (`web.<name>` or `<name>`), or every connector's when `None`. Answers the
/// providers whose answers were removed.
pub fn clear(root: &Path, provider: Option<&str>) -> Result<Vec<String>, String> {
    let wanted = provider.map(|p| if p.starts_with("web.") { p.to_string() } else { format!("web.{p}") });
    let Ok(entries) = std::fs::read_dir(root.join(CACHE_DIR)) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(p) = name.strip_suffix(".json").filter(|p| p.starts_with("web.")) else { continue };
        if wanted.as_deref().is_none_or(|w| w == p) {
            std::fs::remove_file(e.path()).map_err(|x| format!("{}: {x}", e.path().display()))?;
            out.push(p.to_string());
        }
    }
    out.sort();
    Ok(out)
}

/// A connector during a refresh: it answers from what was kept, and asks the service for the rest.
pub struct Live {
    pub connector: Connector,
    pub outside: Arc<dyn Outside>,
    /// The Backend's folder.
    pub root: PathBuf,
}

impl Live {
    fn ask(&self, call: &Call, first: &mut bool) -> Result<Option<serde_json::Value>, String> {
        let c = &self.connector;
        let gap = Duration::from_secs_f64(60.0 / f64::from(c.request.per_minute));
        let mut tries = 0;
        loop {
            if !std::mem::take(first) {
                self.outside.wait(gap)?;
            }
            let (why, after) = match self.outside.send(call) {
                Ok(r) if (200..300).contains(&r.status) => {
                    return serde_json::from_str(&r.body).map(Some).map_err(|_| c.says("answered what is not JSON."));
                }
                // It knows nothing of the value.
                Ok(r) if r.status == 404 => return Ok(None),
                Ok(r) if matches!(r.status, 401 | 403) => {
                    return Err(c.says(match &c.request.auth {
                        Some(a) => format!("refused the key (HTTP {}). Check the environment variable {} of the Backend.", r.status, a.env),
                        None => format!("refused the request (HTTP {}). It may need a key: see [request] auth in the connector.", r.status),
                    }))
                }
                Ok(r) if matches!(r.status, 429 | 500 | 502 | 503 | 504) => (format!("is not answering now (HTTP {}).", r.status), r.retry_after),
                Ok(r) => return Err(c.says(format!("answered HTTP {}.", r.status))),
                Err(e) => (format!("could not be reached: {e}"), None),
            };
            tries += 1;
            if tries > RETRIES {
                return Err(c.says(format!("{why} What it had answered is kept; the next refresh goes on from there.")));
            }
            self.outside.wait(Duration::from_secs(after.unwrap_or(1 << tries).min(LONGEST_WAIT)))?;
        }
    }

    /// The answers for `asked`, each its inputs as text; they are put in `cache` as they come.
    fn fetch(&self, asked: &[Vec<String>], days: u32, cache: &mut Cache) -> Result<(), String> {
        let c = &self.connector;
        let key = match &c.request.auth {
            None => None,
            Some(a) => Some(
                self.outside
                    .key(&a.env)
                    .map(|k| k.trim().to_string())
                    .filter(|k| !k.is_empty() && !k.contains(['\r', '\n']))
                    .ok_or_else(|| format!("{} needs a key: set the environment variable {} of the Backend.", c.sends_to, a.env))?,
            ),
        };
        // A value that holds the separator of a batch goes alone.
        let (alone, together): (Vec<&Vec<String>>, Vec<&Vec<String>>) = asked.iter().partition(|r| c.request.batch == 1 || r[0].contains(','));
        let batches = alone.chunks(1).chain(together.chunks(c.request.batch));
        let (mut first, mut unsaved) = (true, 0);
        for batch in batches {
            let answer = match self.ask(&c.request_for(batch, key.as_deref()), &mut first) {
                Ok(a) => a,
                Err(e) => {
                    let kept = cache.save(&self.root, c, self.outside.now());
                    return Err(kept.err().unwrap_or(e));
                }
            };
            let now = self.outside.now();
            let nothing = vec![None; c.outputs.len()];
            for row in batch {
                let record = answer.as_ref().and_then(|a| match (&c.response.items, &c.response.about) {
                    (Some(items), Some(about)) => a.pointer(items)?.as_array()?.iter().find(|i| i.pointer(about).and_then(plain).is_some_and(|v| v.trim().eq_ignore_ascii_case(row[0].trim()))),
                    _ => a.pointer(c.response.record.as_deref().unwrap_or("")),
                });
                let values = record.map_or_else(|| nothing.clone(), |r| c.read(r));
                cache.entries.insert(Cache::key(row), Kept { at: now, until: now + i64::from(days) * 86_400, values });
            }
            unsaved += 1;
            if unsaved >= SAVE_EVERY {
                cache.save(&self.root, c, now)?;
                unsaved = 0;
            }
        }
        cache.save(&self.root, c, self.outside.now())
    }
}

impl Provider for Live {
    fn name(&self) -> &str {
        &self.connector.provider
    }
    fn tier(&self) -> Tier {
        Tier::Vendor
    }
    fn sends_to(&self) -> Option<&str> {
        Some(&self.connector.sends_to)
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        self.connector.inputs()
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        self.connector.outputs()
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        Ok(self.lookup_all(std::slice::from_ref(&inputs.to_vec()), &Step::default())?.remove(0))
    }
    fn lookup_all(&self, rows: &[Vec<Value>], step: &Step) -> Result<Vec<Vec<Value>>, String> {
        let c = &self.connector;
        let days = step.expiry_days.unwrap_or(DEFAULT_EXPIRY_DAYS);
        // A row with an empty input asks nothing.
        let texts: Vec<Option<Vec<String>>> =
            rows.iter().map(|r| r.iter().map(|v| v.to_text().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())).collect::<Option<Vec<String>>>()).collect();
        let mut cache = Cache::load(&self.root, c);
        let now = self.outside.now();
        let mut asked: Vec<Vec<String>> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for t in texts.iter().flatten() {
            let good = cache.entries.get(&Cache::key(t)).is_some_and(|k| k.until > now && k.at + i64::from(days) * 86_400 > now);
            if !good && seen.insert(t.clone()) {
                asked.push(t.clone());
            }
        }
        if !asked.is_empty() {
            self.fetch(&asked, days, &mut cache)?;
        }
        Ok(texts
            .iter()
            .map(|t| t.as_ref().and_then(|t| cache.entries.get(&Cache::key(t))).map_or_else(|| vec![Value::Null; c.outputs.len()], |k| c.typed(&k.values)))
            .collect())
    }
}
