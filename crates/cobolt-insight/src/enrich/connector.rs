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
//!
//! With `[model]` in place of `[request]`, the values go to a language model: see [`super::model`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::model::{Model, Texts};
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
    /// A JSON pointer inside the service's record. A model has none.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub sensitivity: Option<Sensitivity>,
    /// For a model: what the column says.
    #[serde(default)]
    pub about: Option<String>,
    /// For a model: the only values a text column takes.
    #[serde(default)]
    pub values: Vec<String>,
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
    /// How a service is asked; this or `model`.
    #[serde(default)]
    pub request: Option<Request>,
    /// The model that is asked.
    #[serde(default)]
    pub model: Option<Model>,
    pub inputs: Vec<Input>,
    #[serde(default)]
    pub response: Response,
    pub outputs: Vec<Output>,
    /// `web.<name>`, or `ai.<name>` for a model.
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

/// `at`'s address: `https://`, or `http://` where it stays on this machine or the file says so; no value, user or
/// password in its host.
fn reachable(at: &str, url: &str, plain_http: bool) -> Result<(), String> {
    let Some((scheme, host)) = address(url) else { return Err(format!("{at}: must be an address such as https://api.example.com/v1")) };
    if host.contains(['{', '@']) {
        return Err(format!("{at}: the host is fixed: it takes no value and holds no user or password"));
    }
    match scheme {
        "https" => Ok(()),
        "http" if plain_http || is_this_machine(host) => Ok(()),
        "http" => Err(format!("{at}: http:// sends the values in clear text. Use https://, or say plain_http = true for a service inside your own network")),
        _ => Err(format!("{at}: {scheme}:// is not https://")),
    }
}

impl Auth {
    fn check(&self, at: &str) -> Result<(), String> {
        let good = self.env.starts_with(|c: char| c.is_ascii_uppercase()) && self.env.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !good {
            return Err(format!("{at}.env: {} is not the name of an environment variable (capital letters, digits and _)", self.env));
        }
        if self.header.is_empty() || self.header.contains(['\r', '\n', ' ', ':']) || self.prefix.contains(['\r', '\n']) {
            return Err(format!("{at}.header: not a header"));
        }
        Ok(())
    }
}

fn is_this_machine(host: &str) -> bool {
    let name = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback())
}

impl Connector {
    /// Reads a `.cconn`: its format, no credential in it, no member it does not know, and what it asks makes sense.
    pub fn from_toml(text: &str) -> Result<Connector, String> {
        let mut c: Connector = crate::model::toml_file::read(text, CONNECTOR_FORMAT).map_err(|e| e.to_string())?;
        c.provider = format!("{}.{}", if c.model.is_some() { "ai" } else { "web" }, c.name);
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
        let (at, pace, timeout) = match (&self.request, &self.model) {
            (Some(r), None) => {
                reachable("request.url", &r.url, r.plain_http)?;
                ("request", r.per_minute, r.timeout_seconds)
            }
            (None, Some(m)) => {
                reachable("model.url", &m.url, m.plain_http)?;
                ("model", m.per_minute, m.timeout_seconds)
            }
            (Some(_), Some(_)) => return Err("a connector asks a service ([request]) or a model ([model]), not both".into()),
            (None, None) => return Err("request: say how the service is asked, or with [model] which model is".into()),
        };
        if let Some(a) = self.auth() {
            a.check(&format!("{at}.auth"))?;
        }
        if !(1..=6000).contains(&pace) {
            return Err(format!("{at}.per_minute: 1 to 6000 requests a minute"));
        }
        if !(1..=300).contains(&timeout) {
            return Err(format!("{at}.timeout_seconds: 1 to 300"));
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
        if self.outputs.is_empty() {
            return Err("outputs: name at least one column".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for o in &self.outputs {
            if !seen.insert(&o.name) {
                return Err(format!("outputs: {} is named twice", o.name));
            }
        }
        match (&self.request, &self.model) {
            (Some(r), _) => self.check_request(r),
            (_, Some(m)) if self.response != Response::default() || self.outputs.iter().any(|o| o.from.is_some()) => {
                Err(format!("model: {} answers by its outputs' names: leave out [response] and from", m.id))
            }
            (_, Some(m)) => m.check(self),
            _ => Ok(()),
        }
    }

    fn check_request(&self, r: &Request) -> Result<(), String> {
        for o in &self.outputs {
            if o.from.is_none() {
                return Err(format!("outputs.{}.from: say where the column is in the service's record", o.name));
            }
            if o.about.is_some() || !o.values.is_empty() {
                return Err(format!("outputs.{}: about and values are for a model", o.name));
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
        if !(1..=500).contains(&r.batch) {
            return Err("request.batch: 1 to 500 values in one request".into());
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
        for (at, p) in pointers.into_iter().filter_map(|(at, p)| p.as_ref().map(|p| (at.to_string(), p))).chain(self.outputs.iter().filter_map(|o| Some((format!("outputs.{}.from", o.name), o.from.as_ref()?)))) {
            if !p.is_empty() && !p.starts_with('/') {
                return Err(format!("{at}: {p} is not a JSON pointer; it starts with /"));
            }
        }
        Ok(())
    }

    /// The SHA-256 of what decides an answer: the request without its pace, the inputs, the response and the outputs. A
    /// cache of another definition is not this connector's.
    pub fn definition(&self) -> String {
        let asks = match (&self.request, &self.model) {
            (Some(r), _) => serde_json::json!([r.method, r.url, r.headers, r.body]),
            (_, Some(m)) => serde_json::json!([m.api, m.url, m.id, m.instruction, m.effort]),
            _ => serde_json::Value::Null,
        };
        let v = serde_json::json!([asks, self.inputs, self.response, self.outputs]);
        crate::version::sha256_hex(v.to_string().as_bytes())
    }

    /// Where the key is, if one is needed.
    pub fn auth(&self) -> Option<&Auth> {
        self.request.as_ref().and_then(|r| r.auth.as_ref()).or_else(|| self.model.as_ref().and_then(|m| m.auth.as_ref()))
    }

    fn pace(&self) -> (u32, Duration) {
        let (per_minute, seconds) = match (&self.request, &self.model) {
            (Some(r), _) => (r.per_minute, r.timeout_seconds),
            (_, Some(m)) => (m.per_minute, m.timeout_seconds),
            _ => (sixty(), thirty()),
        };
        (per_minute, Duration::from_secs(u64::from(seconds)))
    }

    /// The header with the key, when the connector has one.
    fn key_header(&self, key: Option<&str>) -> Option<(String, String)> {
        self.auth().zip(key).map(|(a, key)| (a.header.clone(), format!("{}{key}", a.prefix)))
    }

    /// The message without the values: who was asked and what was wrong.
    fn says(&self, what: impl std::fmt::Display) -> String {
        format!("{} {what}", self.sends_to)
    }

    /// The request for `batch`, each row its inputs as text.
    fn request_for(&self, r: &Request, batch: &[&Vec<String>], key: Option<&str>) -> Call {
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
        headers.extend(self.key_header(key));
        Call { method: r.method, url, headers, body, timeout: self.pace().1 }
    }

    /// The request that asks `m` about `batch`.
    fn ask_model(&self, m: &Model, batch: &[Vec<String>], key: Option<&str>) -> Call {
        let mut headers = m.headers();
        headers.extend(self.key_header(key));
        Call { method: Method::Post, url: m.address(), headers, body: Some(m.body(self, batch)), timeout: self.pace().1 }
    }

    /// The record's outputs as text, `None` for what it does not give.
    fn read(&self, record: &serde_json::Value) -> Texts {
        self.outputs.iter().map(|o| record.pointer(o.from.as_deref()?).and_then(plain)).collect()
    }

    fn typed(&self, texts: &[Option<String>]) -> Vec<Value> {
        self.outputs.iter().zip(texts).map(|(o, t)| Value::from_text(t.as_deref().map(str::trim).filter(|t| !t.is_empty()), Type::of_column(o.ty))).collect()
    }
}

/// A JSON value as a column's text: a list's plain values separated by commas; an object, or nothing, is `None`.
pub(super) fn plain(v: &serde_json::Value) -> Option<String> {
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

/// The word an error's body gives its kind (`invalid_request_error`), never its text, which could repeat a value sent.
pub(crate) fn reason(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let word = ["/error/type", "/error/code"].iter().find_map(|p| v.pointer(p)?.as_str())?;
    (word.len() <= 60 && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')).then(|| word.to_string())
}

/// The world outside the Backend (`cobolt_server::outside`), given to a refresh and to the questions of an insight's readers
/// ([`crate::ask`]), and to nothing else.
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
    /// The model that answers questions in words, when the Backend's settings name one ([`crate::ask`]).
    fn asker(&self) -> Option<&crate::ask::Asker> {
        None
    }
}

impl Provider for Connector {
    fn name(&self) -> &str {
        &self.provider
    }
    fn tier(&self) -> Tier {
        if self.model.is_some() { Tier::Model } else { Tier::Vendor }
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

/// Whether `name` is a connector's provider, so its answers are kept.
fn is_provider(name: &str) -> bool {
    name.starts_with("web.") || name.starts_with("ai.")
}

/// Removes the answers kept for `provider` (`web.<name>`, `ai.<name>` or `<name>`), or every connector's when `None`. Answers the
/// providers whose answers were removed.
pub fn clear(root: &Path, provider: Option<&str>) -> Result<Vec<String>, String> {
    let Ok(entries) = std::fs::read_dir(root.join(CACHE_DIR)) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(p) = name.strip_suffix(".json").filter(|p| is_provider(p)) else { continue };
        if provider.is_none_or(|w| w == p || p.split_once('.').is_some_and(|(_, name)| name == w)) {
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
        let gap = Duration::from_secs_f64(60.0 / f64::from(c.pace().0));
        let mut tries = 0;
        loop {
            if !std::mem::take(first) {
                self.outside.wait(gap)?;
            }
            let (why, after) = match self.outside.send(call) {
                Ok(r) if (200..300).contains(&r.status) => {
                    return serde_json::from_str(&r.body).map(Some).map_err(|_| c.says("answered what is not JSON."));
                }
                Ok(r) if r.status == 404 => match &c.model {
                    // It knows nothing of the value.
                    None => return Ok(None),
                    Some(m) => return Err(c.says(format!("has no model {}, or no such address (HTTP 404).", m.id))),
                },
                Ok(r) if matches!(r.status, 401 | 403) => {
                    return Err(c.says(match c.auth() {
                        Some(a) => format!("refused the key (HTTP {}). Check the environment variable {} of the Backend.", r.status, a.env),
                        None => format!("refused the request (HTTP {}). It may need a key: see auth in the connector.", r.status),
                    }))
                }
                Ok(r) if matches!(r.status, 429 | 500 | 502 | 503 | 504 | 529) => (format!("is not answering now (HTTP {}).", r.status), r.retry_after),
                Ok(r) => return Err(c.says(format!("answered HTTP {}{}.", r.status, reason(&r.body).map(|w| format!(" ({w})")).unwrap_or_default()))),
                Err(e) => (format!("could not be reached: {e}"), None),
            };
            tries += 1;
            if tries > RETRIES {
                return Err(c.says(format!("{why} What it had answered is kept; the next refresh goes on from there.")));
            }
            self.outside.wait(Duration::from_secs(after.unwrap_or(1 << tries).min(LONGEST_WAIT)))?;
        }
    }

    /// The answers for `asked`, each its inputs as text; they are put in `cache` as they come, and kept even when the
    /// refresh fails.
    fn fetch(&self, asked: &[Vec<String>], days: u32, cache: &mut Cache) -> Result<(), String> {
        let c = &self.connector;
        let key = match c.auth() {
            None => None,
            Some(a) => Some(
                self.outside
                    .key(&a.env)
                    .map(|k| k.trim().to_string())
                    .filter(|k| !k.is_empty() && !k.contains(['\r', '\n']))
                    .ok_or_else(|| format!("{} needs a key: set the environment variable {} of the Backend.", c.sends_to, a.env))?,
            ),
        };
        let done = match (&c.request, &c.model) {
            (Some(r), _) => self.ask_service(r, asked, key.as_deref(), days, cache),
            (_, Some(m)) => self.infer(m, asked, key.as_deref(), days, cache),
            _ => Ok(()),
        };
        cache.save(&self.root, c, self.outside.now()).and(done)
    }

    fn keep(&self, cache: &mut Cache, row: &[String], values: Texts, days: u32) {
        let now = self.outside.now();
        cache.entries.insert(Cache::key(row), Kept { at: now, until: now + i64::from(days) * 86_400, values });
    }

    fn ask_service(&self, r: &Request, asked: &[Vec<String>], key: Option<&str>, days: u32, cache: &mut Cache) -> Result<(), String> {
        let c = &self.connector;
        // A value that holds the separator of a batch goes alone.
        let (alone, together): (Vec<&Vec<String>>, Vec<&Vec<String>>) = asked.iter().partition(|row| r.batch == 1 || row[0].contains(','));
        let mut first = true;
        for (n, batch) in alone.chunks(1).chain(together.chunks(r.batch)).enumerate() {
            let answer = self.ask(&c.request_for(r, batch, key), &mut first)?;
            for row in batch {
                let record = answer.as_ref().and_then(|a| match (&c.response.items, &c.response.about) {
                    (Some(items), Some(about)) => a.pointer(items)?.as_array()?.iter().find(|i| i.pointer(about).and_then(plain).is_some_and(|v| v.trim().eq_ignore_ascii_case(row[0].trim()))),
                    _ => a.pointer(c.response.record.as_deref().unwrap_or("")),
                });
                self.keep(cache, row, record.map_or_else(|| vec![None; c.outputs.len()], |r| c.read(r)), days);
            }
            if (n + 1) % SAVE_EVERY == 0 {
                cache.save(&self.root, c, self.outside.now())?;
            }
        }
        Ok(())
    }

    /// Asks the model. A row of a batch it gave no usable answer for is asked again alone; without one then, its columns
    /// are empty, and kept so. A batch without a single usable answer is the model's or the instruction's fault, and
    /// stops the refresh.
    fn infer(&self, m: &Model, asked: &[Vec<String>], key: Option<&str>, days: u32, cache: &mut Cache) -> Result<(), String> {
        let c = &self.connector;
        let mut first = true;
        for (n, batch) in m.batches(asked).into_iter().enumerate() {
            let mut ask = |rows: &[Vec<String>]| self.ask(&c.ask_model(m, rows, key), &mut first).map(|a| m.read(c, &a.unwrap_or_default(), rows.len()));
            let mut answers = ask(batch)?;
            if batch.len() > 1 {
                for (row, a) in batch.iter().zip(&mut answers).filter(|(_, a)| a.is_none()) {
                    *a = ask(std::slice::from_ref(row))?.remove(0);
                }
                if answers.iter().all(Option::is_none) {
                    return Err(c.says(format!("gave no answer that can be used for any of {} rows. Check that the model {} can answer by a JSON schema, and the instruction.", batch.len(), m.id)));
                }
            }
            for (row, a) in batch.iter().zip(answers) {
                self.keep(cache, row, a.unwrap_or_else(|| vec![None; c.outputs.len()]), days);
            }
            if (n + 1) % SAVE_EVERY == 0 {
                cache.save(&self.root, c, self.outside.now())?;
            }
        }
        Ok(())
    }
}

impl Provider for Live {
    fn name(&self) -> &str {
        &self.connector.provider
    }
    fn tier(&self) -> Tier {
        self.connector.tier()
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
        // A row with an empty input asks nothing of a service. A model reads what the others say.
        let texts: Vec<Option<Vec<String>>> = rows
            .iter()
            .map(|r| r.iter().map(|v| v.to_text().map(|t| t.trim().to_string()).unwrap_or_default()).collect::<Vec<String>>())
            .map(|t| if c.model.is_some() { t.iter().any(|v| !v.is_empty()) } else { t.iter().all(|v| !v.is_empty()) }.then_some(t))
            .collect();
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
