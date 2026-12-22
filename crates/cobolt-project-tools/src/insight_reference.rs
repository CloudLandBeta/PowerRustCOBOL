// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The project's reference tables** (spec 118 T11): CSV files an Enrich step looks rows up in — postal codes to
//! regions, tax jurisdictions, supplier ratings, IP ranges to countries. Each is two files in `insights/reference/`,
//! a descriptor `<name>.cref` ([`cobolt_insight::enrich::table::RefTable`]) and the CSV it names, both listed under
//! `[files] references`. A table is the provider `ref.<name>`, tier 1: its lookups run in the Backend.
//!
//! - [`load`] the manifest's tables, each loaded or with the reason it cannot be; [`providers`] with the product's.
//! - [`add`] a table from a CSV: the file is copied in, its descriptor written with the CSV's SHA-256 (so a file
//!   changed since is refused rather than read), and both are listed.
//!
//! - [`connectors`] the manifest's connectors (spec 118 T22): outside services, each a `<name>.cconn`
//!   ([`cobolt_insight::enrich::connector::Connector`]) in the same folder and list, the provider `web.<name>`, tier 3.
//!   [`add_connector`] writes one.
//!
//! Publish freezes both files of every table, and every connector, in the version (spec 118 R15), and the Backend reads a version's tables
//! from there, so a published version keeps answering from the data it was published with.

use std::path::Path;
use std::sync::Arc;

use cobolt_insight::enrich::connector::Connector;
use cobolt_insight::enrich::table::{Match, RefTable, Table, REF_FORMAT};
use cobolt_insight::enrich::Providers;
use serde_json::{json, Value};

use crate::host::{FileList, ProjectHost, REFERENCE_DIR};
use crate::insight::{failed, rel, write_atomically, InsightError};
use crate::root::ProjectRoot;

/// A table of the manifest, loaded.
pub struct Loaded {
    /// The descriptor's project-relative path.
    pub rel: String,
    pub table: Arc<Table>,
    /// The two files as they were read, for a version to freeze: `(file name, bytes)`.
    pub files: [(String, Vec<u8>); 2],
}

/// The manifest's reference tables: each loaded, and the problems of those that cannot be, each under its file.
pub fn load(root: &ProjectRoot) -> Result<(Vec<Loaded>, Vec<String>), InsightError> {
    let (mut out, mut problems) = (Vec::new(), Vec::new());
    for (r, loaded) in each(root)? {
        match loaded {
            Ok(l) => out.push(l),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    Ok((out, problems))
}

/// Each descriptor the manifest lists, loaded or with the reason it cannot be.
fn each(root: &ProjectRoot) -> Result<Vec<(String, Result<Loaded, String>)>, InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(each_of(root, &view.references))
}

/// Each descriptor of `listed` (a `references` list), loaded or with the reason it cannot be.
fn each_of(root: &ProjectRoot, listed: &[String]) -> Vec<(String, Result<Loaded, String>)> {
    listed.iter().filter(|r| r.to_ascii_lowercase().ends_with(".cref")).map(|r| (r.clone(), load_one(root, r))).collect()
}

/// [`load`] for the tables of `listed`, a `references` list as the IDE holds it.
pub fn load_listed(root: &ProjectRoot, listed: &[String]) -> (Vec<Loaded>, Vec<String>) {
    let (mut out, mut problems) = (Vec::new(), Vec::new());
    for (r, loaded) in each_of(root, listed) {
        match loaded {
            Ok(l) => out.push(l),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    (out, problems)
}

fn load_one(root: &ProjectRoot, r: &str) -> Result<Loaded, String> {
    let p = root.resolve(r)?;
    let cref = std::fs::read(&p).map_err(|e| format!("cannot be read: {e}"))?;
    let def = RefTable::from_toml(&String::from_utf8_lossy(&cref))?;
    let csv_path = p.parent().unwrap_or(Path::new(".")).join(&def.file);
    let csv = std::fs::read(&csv_path).map_err(|e| format!("{} cannot be read: {e}", def.file))?;
    let files = [(p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(), cref), (def.file.clone(), csv)];
    let table = kept(&p, &files, || Table::new(def, &files[1].1))?;
    Ok(Loaded { rel: r.to_string(), table, files })
}

/// A table is kept between readings while its two files say the same, byte for byte: the tree and the Studio read the
/// tables again at every change of a query, and a sanctions list takes a quarter of a second to make ready.
fn kept(path: &Path, files: &[(String, Vec<u8>); 2], make: impl FnOnce() -> Result<Table, String>) -> Result<Arc<Table>, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Kept = HashMap<std::path::PathBuf, ([String; 2], Arc<Table>)>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let said = [cobolt_insight::version::sha256_hex(&files[0].1), cobolt_insight::version::sha256_hex(&files[1].1)];
    let all = KEPT.get_or_init(Default::default);
    if let Some((was, t)) = all.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
        if *was == said {
            return Ok(t.clone());
        }
    }
    let t = Arc::new(make()?);
    all.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf(), (said, t.clone()));
    Ok(t)
}

/// A connector of the manifest, read.
pub struct Connected {
    /// The file's project-relative path.
    pub rel: String,
    pub connector: Arc<Connector>,
    /// The file as it was read, for a version to freeze: `(file name, bytes)`.
    pub file: (String, Vec<u8>),
}

/// The connectors of the manifest, and the problems of those that cannot be read, each under its file.
pub fn connectors(root: &ProjectRoot) -> Result<(Vec<Connected>, Vec<String>), InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(connectors_listed(root, &view.references))
}

/// [`connectors`] of `listed`, a `references` list as the IDE holds it.
pub fn connectors_listed(root: &ProjectRoot, listed: &[String]) -> (Vec<Connected>, Vec<String>) {
    let (mut out, mut problems) = (Vec::new(), Vec::new());
    for r in listed.iter().filter(|r| is_connector(r)) {
        match connect_one(root, r) {
            Ok(c) => out.push(c),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    (out, problems)
}

fn is_connector(rel: &str) -> bool {
    rel.to_ascii_lowercase().ends_with(".cconn")
}

fn connect_one(root: &ProjectRoot, r: &str) -> Result<Connected, String> {
    let p = root.resolve(r)?;
    let bytes = std::fs::read(&p).map_err(|e| format!("cannot be read: {e}"))?;
    let connector = Arc::new(Connector::from_toml(&String::from_utf8_lossy(&bytes))?);
    Ok(Connected { rel: r.to_string(), connector, file: (p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(), bytes) })
}

/// The environment variables of the listed models' keys that `key` has for the model's address: what the IDE hands a
/// development Backend from the model providers it holds. A variable that is already set is the developer's and is
/// left alone.
pub fn model_keys(root: &ProjectRoot, listed: &[String], key: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for c in connectors_listed(root, listed).0 {
        let (Some(m), Some(a)) = (&c.connector.model, c.connector.auth()) else { continue };
        if std::env::var_os(&a.env).is_some_and(|v| !v.is_empty()) || out.iter().any(|(e, _)| *e == a.env) {
            continue;
        }
        if let Some(k) = key(&m.url).filter(|k| !k.trim().is_empty()) {
            out.push((a.env.clone(), k));
        }
    }
    out
}

/// A connector as the IDE's tree lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorRow {
    pub rel: String,
    /// Its name (its provider is `web.<name>`, or `ai.<name>` for a model), or the file's when it cannot be read.
    pub name: String,
    pub label: Option<String>,
    /// Who receives the values.
    pub sends_to: String,
    /// The Backend's environment variable its key is read from.
    pub key_env: Option<String>,
    pub problem: Option<String>,
}

/// The connectors of `listed`, a `references` list as the IDE holds it. Never fails for one connector.
pub fn connector_rows_listed(root: &ProjectRoot, listed: &[String]) -> Vec<ConnectorRow> {
    listed
        .iter()
        .filter(|r| is_connector(r))
        .map(|r| match connect_one(root, r) {
            Ok(c) => {
                let c = &c.connector;
                ConnectorRow { rel: r.clone(), name: c.name.clone(), label: c.label.clone(), sends_to: c.sends_to.clone(), key_env: c.auth().map(|a| a.env.clone()), problem: None }
            }
            Err(e) => {
                let name = Path::new(r).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                ConnectorRow { rel: r.clone(), name, label: None, sends_to: String::new(), key_env: None, problem: Some(format!("{r}: {e}")) }
            }
        })
        .collect()
}

/// Adds the connector `text` describes: `insights/reference/<name>.cconn`, listed. It is read first, so one that
/// holds a credential, or asks what makes no sense, is refused and nothing is written. Nothing is sent: a connector
/// is asked only when the Backend refreshes a query that uses it.
pub fn add_connector<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, text: &str) -> Result<Value, InsightError> {
    use cobolt_insight::flow::Provider;
    let c = Connector::from_toml(text).map_err(|e| InsightError::Invalid(vec![e]))?;
    let dir = root.dir().join(REFERENCE_DIR);
    let path = dir.join(format!("{}.cconn", c.name));
    if path.exists() {
        return Err(failed(format!("{} exists: the project has a connector {} already. To change it, change its file.", rel(root, &path), c.name)));
    }
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("{REFERENCE_DIR}: {e}")))?;
    write_atomically(&path, text.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    host.record(&rel(root, &path), FileList::References).map_err(failed)?;
    host.written(&[path.clone()]);
    Ok(json!({
        "rel": rel(root, &path),
        "provider": c.name(),
        "sendsTo": c.sends_to,
        "keyEnvironmentVariable": c.auth().map(|a| a.env.clone()),
        "catalogue": cobolt_insight::enrich::catalogue(&[&c as &dyn Provider])[0],
    }))
}

/// A reference table as the IDE's tree lists it (spec 118 R11, T18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceRow {
    /// The `.cref`, project-relative.
    pub rel: String,
    /// The table's name (its provider is `ref.<name>`), or the file's when it cannot be read.
    pub name: String,
    pub label: Option<String>,
    pub rows: usize,
    pub key: Vec<String>,
    /// Where its data comes from, and on what terms.
    pub source: Option<String>,
    pub licence: Option<String>,
    /// The data's release or date: a sanctions list's is the day its publisher gives it.
    pub release: Option<String>,
    /// Why it cannot be loaded: an Enrich step cannot use it then.
    pub problem: Option<String>,
}

/// Every reference table of the manifest, as the tree lists it. Never fails for one table.
pub fn rows(root: &ProjectRoot) -> Result<Vec<ReferenceRow>, InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(rows_listed(root, &view.references))
}

/// [`rows`] for `listed`, a `references` list as the IDE holds it.
pub fn rows_listed(root: &ProjectRoot, listed: &[String]) -> Vec<ReferenceRow> {
    each_of(root, listed)
        .into_iter()
        .map(|(r, loaded)| match loaded {
            Ok(l) => {
                let d = &l.table.def;
                ReferenceRow { rel: r, name: d.name.clone(), label: d.label.clone(), rows: l.table.len(), key: d.key.clone(), source: d.source.clone(), licence: d.licence.clone(), release: d.release.clone(), problem: None }
            }
            Err(e) => {
                let name = Path::new(&r).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                ReferenceRow { rel: r.clone(), name, label: None, rows: 0, key: Vec::new(), source: None, licence: None, release: None, problem: Some(format!("{r}: {e}")) }
            }
        })
        .collect()
}

/// The providers the project's flows may use: the product's, then the project's tables that load and the connectors
/// that can be read. The problems of the others are answered beside.
pub fn providers(root: &ProjectRoot) -> Result<(Providers, Vec<String>), InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(providers_listed(root, &view.references))
}

/// [`providers`] of `listed`, a `references` list as the IDE holds it.
pub fn providers_listed(root: &ProjectRoot, listed: &[String]) -> (Providers, Vec<String>) {
    let (tables, mut problems) = load_listed(root, listed);
    let (connectors, more) = connectors_listed(root, listed);
    problems.extend(more);
    (Providers::with(tables.into_iter().map(|l| l.table).collect(), connectors.into_iter().map(|c| c.connector).collect()), problems)
}

fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// What [`add`] is given: the table's name and CSV, and what the descriptor says of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTable {
    pub name: String,
    pub label: Option<String>,
    /// The CSV's bytes.
    pub csv: Vec<u8>,
    pub key: Vec<String>,
    pub matching: Option<Match>,
    /// For [`Match::Screening`]: the score from which a name is listed.
    pub threshold: Option<u8>,
    pub source: Option<String>,
    pub licence: Option<String>,
    pub release: Option<String>,
    pub url: Option<String>,
    pub attribution: Option<String>,
    /// `(column, type, sensitivity)`, each optional but the name.
    pub columns: Vec<(String, Option<String>, Option<String>)>,
}

/// Writes the descriptor of `t`, its CSV's SHA-256 in it.
fn descriptor(t: &NewTable) -> String {
    let mut s = format!("# SPDX-License-Identifier: Apache-2.0\n# A reference table (spec 118 T11). Its CSV is checked against sha256 when it is read.\nformat = {REF_FORMAT}\nname = {}\n", toml_string(&t.name));
    let opt = |s: &mut String, k: &str, v: &Option<String>| {
        if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            s.push_str(&format!("{k} = {}\n", toml_string(v)));
        }
    };
    opt(&mut s, "label", &t.label);
    s.push_str(&format!("file = {}\n", toml_string(&format!("{}.csv", t.name))));
    s.push_str(&format!("key = [{}]\n", t.key.iter().map(|k| toml_string(k)).collect::<Vec<_>>().join(", ")));
    match t.matching.unwrap_or_default() {
        Match::Exact => {}
        Match::Folded => s.push_str("match = \"folded\"\n"),
        Match::IpRange => s.push_str("match = \"ip_range\"\n"),
        Match::Screening => s.push_str("match = \"screening\"\n"),
    }
    if let Some(n) = t.threshold {
        s.push_str(&format!("threshold = {n}\n"));
    }
    opt(&mut s, "source", &t.source);
    opt(&mut s, "licence", &t.licence);
    opt(&mut s, "release", &t.release);
    opt(&mut s, "url", &t.url);
    opt(&mut s, "attribution", &t.attribution);
    s.push_str(&format!("sha256 = \"{}\"\n", cobolt_insight::version::sha256_hex(&t.csv)));
    for (name, ty, sensitivity) in &t.columns {
        s.push_str(&format!("\n[[columns]]\nname = {}\n", toml_string(name)));
        opt(&mut s, "type", ty);
        opt(&mut s, "sensitivity", sensitivity);
    }
    s
}

/// Adds a reference table: `insights/reference/<name>.csv` and `<name>.cref`, both listed. The table is loaded
/// first, so a CSV with two rows for a key (or a key column it does not have) is refused before anything is written.
/// A name the project has already is refused: to change a table, change its files.
///
/// Each column it adds whose sensitivity `t` does not give is classified from its name and first rows, as a data
/// source's is (spec 118 T12), and declared in the descriptor when that says more than *none*; the answer's
/// `proposed` says which, and why. A level given stands, even `none`.
pub fn add<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, t: &NewTable) -> Result<Value, InsightError> {
    let def = RefTable::from_toml(&descriptor(t)).map_err(|e| InsightError::Invalid(vec![e]))?;
    let proposed = Table::new(def, &t.csv).map_err(|e| InsightError::Invalid(vec![e]))?.proposed();
    let mut t = t.clone();
    for (name, f) in &proposed {
        let level = Some(f.sensitivity.word().to_string());
        match t.columns.iter_mut().find(|c| c.0.eq_ignore_ascii_case(name)) {
            Some(c) => c.2 = level,
            None => t.columns.push((name.clone(), None, level)),
        }
    }
    let mut answer = write_table(host, root, &t, false)?;
    answer["proposed"] = proposed.iter().map(|(name, f)| (name.clone(), json!({"sensitivity": f.sensitivity, "why": f.reason()}))).collect::<serde_json::Map<_, _>>().into();
    Ok(answer)
}

/// Installs, or updates, a sanctions list as the table [`crate::sanctions::table`] made of its file (spec 118 T13).
/// The one there already is replaced, unless it is newer: a list read again from an old download would undo an update.
pub fn install_list<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, t: &NewTable) -> Result<Value, InsightError> {
    let cref = root.dir().join(REFERENCE_DIR).join(format!("{}.cref", t.name));
    // The descriptor a developer changed the threshold of keeps it.
    let was = std::fs::read_to_string(&cref).ok().and_then(|text| RefTable::from_toml(&text).ok());
    if let (Some(there), Some(new)) = (was.as_ref().and_then(|w| w.release.as_deref()), t.release.as_deref()) {
        if there > new {
            return Err(failed(format!("The project's {} is of {there}, and this file is of {new}, which is older. Nothing was written.", t.name)));
        }
    }
    let t = NewTable { threshold: t.threshold.or_else(|| was.and_then(|w| w.threshold)), ..t.clone() };
    let mut answer = write_table(host, root, &t, true)?;
    answer["listDate"] = json!(t.release);
    Ok(answer)
}

/// Writes `t`'s two files, the CSV first and its descriptor last, so a reader between the two sees a CSV whose
/// SHA-256 is not the descriptor's and refuses it rather than reading half of a change. `replace` lets a table that
/// is there already be replaced (an installer's update); otherwise it is refused.
fn write_table<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, t: &NewTable, replace: bool) -> Result<Value, InsightError> {
    let text = descriptor(t);
    let def = RefTable::from_toml(&text).map_err(|e| InsightError::Invalid(vec![e]))?;
    let table = Table::new(def, &t.csv).map_err(|e| InsightError::Invalid(vec![e]))?;
    let dir = root.dir().join(REFERENCE_DIR);
    let (cref, csv) = (dir.join(format!("{}.cref", t.name)), dir.join(format!("{}.csv", t.name)));
    if !replace && (cref.exists() || csv.exists()) {
        return Err(failed(format!("{REFERENCE_DIR}/{} exists: the project has a reference table {} already.", t.name, t.name)));
    }
    for p in [&cref, &csv] {
        if host.unsaved(p) {
            return Err(failed(format!("{} has unsaved changes in the IDE; save or close it, then try again.", rel(root, p))));
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("{REFERENCE_DIR}: {e}")))?;
    write_atomically(&csv, &t.csv).map_err(|e| failed(format!("{}: {e}", rel(root, &csv))))?;
    write_atomically(&cref, text.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &cref))))?;
    for p in [&cref, &csv] {
        host.record(&rel(root, p), FileList::References).map_err(failed)?;
    }
    host.written(&[cref.clone(), csv.clone()]);
    Ok(describe(&rel(root, &cref), &table))
}

/// Where [`install_ip_country`] downloads from: sapics/ip-location-db's GitHub releases (spec 118 Q4).
pub const IP_COUNTRY_BASE: &str = "https://github.com/sapics/ip-location-db/releases/download";
/// The name of the table [`install_ip_country`] writes, so its provider is `ref.ip_country`.
pub const IP_COUNTRY_TABLE: &str = "ip_country";
/// The most a downloaded file may be: today's files are a few MB each.
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// A downloaded file: its bytes and the date its server says it changed (`Last-Modified`), if it said.
struct Fetched {
    bytes: Vec<u8>,
    modified: Option<String>,
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<Fetched, String> {
    use std::io::Read;
    let response = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let modified = response.header("Last-Modified").map(str::to_string);
    let mut bytes = Vec::new();
    response.into_reader().take(MAX_DOWNLOAD_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(format!("{url} is larger than {} MB", MAX_DOWNLOAD_BYTES / 1024 / 1024));
    }
    Ok(Fetched { bytes, modified })
}

/// The SHA-256 a checksum file gives: its first word, 64 hex digits (the file may be the digest alone, or
/// `<digest>  <file name>` as `sha256sum` writes it).
fn checksum_of(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?.to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

/// `Last-Modified` (`Sun, 20 Dec 2026 23:54:09 GMT`) as `2026-12-20`.
fn http_date(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let words: Vec<&str> = text.split_whitespace().collect();
    let (day, month, year) = (words.get(1)?.parse::<u32>().ok()?, words.get(2)?, words.get(3)?.parse::<u32>().ok()?);
    let m = MONTHS.iter().position(|x| x == month)? + 1;
    Some(format!("{year:04}-{m:02}-{day:02}"))
}

/// Installs, or updates, the project's IP-to-country table (spec 118 T10, Q4): downloads `user-country-ipv4.csv` and
/// `user-country-ipv6.csv` from `base` (normally [`IP_COUNTRY_BASE`]), checks each against the SHA-256 the release
/// publishes beside it, and writes them as one table `ref.ip_country` (columns `ip_start`, `ip_end`,
/// `country_code`; `match = "ip_range"`) with its source, licence (PDDL-1.0), release date and address. A file whose
/// digest does not match, a checksum that cannot be read, or rows the table refuses (overlapping ranges) write
/// nothing. It runs only when the developer asks: it goes to the network. `today` (`YYYY-MM-DD`) is the release when
/// the server gives no date.
pub fn install_ip_country<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, base: &str, today: &str) -> Result<Value, InsightError> {
    let mut builder = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(120)).user_agent("PowerRustCOBOL (Insight reference data)");
    if let Ok(connector) = native_tls::TlsConnector::new() {
        builder = builder.tls_connector(Arc::new(connector));
    }
    let agent = builder.build();
    let base = base.trim_end_matches('/');
    let mut csv = String::from("ip_start,ip_end,country_code\n");
    let mut release: Option<String> = None;
    let mut digests = Vec::new();
    for file in ["user-country-ipv4.csv", "user-country-ipv6.csv"] {
        let data = fetch(&agent, &format!("{base}/latest/{file}")).map_err(failed)?;
        let sums = fetch(&agent, &format!("{base}/checksum/{file}.sha256")).map_err(failed)?;
        let want = checksum_of(&String::from_utf8_lossy(&sums.bytes)).ok_or_else(|| failed(format!("{file}.sha256 does not give a SHA-256")))?;
        let got = cobolt_insight::version::sha256_hex(&data.bytes);
        if got != want {
            return Err(failed(format!("{file} is not the file its release describes: its SHA-256 is {got}, the release says {want}. Nothing was written.")));
        }
        let text = String::from_utf8(data.bytes).map_err(|_| failed(format!("{file} is not UTF-8 text")))?;
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            // A first line that names the columns is not a range.
            if line.is_empty() || (i == 0 && line.split(',').next().is_some_and(|a| a.trim().parse::<std::net::IpAddr>().is_err())) {
                continue;
            }
            csv.push_str(line);
            csv.push('\n');
        }
        if let Some(d) = data.modified.as_deref().and_then(http_date) {
            release = Some(release.map_or(d.clone(), |r| r.max(d)));
        }
        digests.push(format!("{file} {want}"));
    }
    let t = NewTable {
        name: IP_COUNTRY_TABLE.into(),
        label: Some("IP address to country (ISO 3166-1 alpha-2)".into()),
        csv: csv.into_bytes(),
        key: vec!["ip_start".into(), "ip_end".into()],
        matching: Some(Match::IpRange),
        threshold: None,
        source: Some(format!("sapics/ip-location-db user-country ({})", digests.join(", "))),
        licence: Some("PDDL-1.0".into()),
        release: Some(release.unwrap_or_else(|| today.to_string())),
        url: Some("https://github.com/sapics/ip-location-db".into()),
        attribution: None,
        columns: vec![("country_code".into(), Some("text".into()), Some("none".into()))],
    };
    write_table(host, root, &t, true)
}

/// A table as the IDE shows it.
pub fn describe(rel: &str, t: &Table) -> Value {
    use cobolt_insight::flow::Provider;
    json!({
        "rel": rel,
        "provider": t.name(),
        "rows": t.len(),
        "catalogue": cobolt_insight::enrich::catalogue(&[t as &dyn Provider])[0],
    })
}
