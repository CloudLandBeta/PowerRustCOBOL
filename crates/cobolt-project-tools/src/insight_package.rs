// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A published version of an insight as one file**, `<insight>-v3.cinsx` (spec 117 §9.4, M15).
//!
//! Export Version writes the version folder, byte for byte, into a zip and signs it. Import Insight installs one as a
//! new insight of another project: the version keeps its number and stays read-only, its definition becomes the draft,
//! and the queries, data sources, model and reference tables the insight reads join the project when it does not have
//! them.
//!
//! ```text
//! package.toml        format, insight, name, version, signer (the public key)
//! SIGNATURE           Ed25519 over package.toml and the version's SHA256SUMS, in hexadecimal
//! version/…           the version folder, with its SHA256SUMS
//! ```
//!
//! The signature proves that the file is what the holder of the key wrote. Who that is, the file cannot prove: the
//! importer sees the key's fingerprint and compares it with the one the sender reads from their own IDE.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use cobolt_insight::enrich::connector::Connector;
use cobolt_insight::enrich::table::RefTable;
use cobolt_insight::flow::{Flow, Node};
use cobolt_insight::model::{DataSource, Insight, SemanticModel, SourceKind};
use cobolt_insight::state::{is_insight_id, Actor, StateFile};
use cobolt_insight::version::{self, VersionInfo, SUMS};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::host::{FileList, ProjectHost};
use crate::insight::{self, failed, InsightError, Outcome, Step};
use crate::ProjectRoot;

/// The extension of a package.
pub const EXTENSION: &str = "cinsx";
/// The one format this version writes and reads.
pub const FORMAT: u32 = 1;

const MANIFEST: &str = "package.toml";
const SIGNATURE: &str = "SIGNATURE";
const FOLDER: &str = "version/";
/// What is signed starts with this, so the signature can never be taken for one over something else.
const SIGNED: &[u8] = b"PowerRustCOBOL insight package 1\n";
/// A package larger than this, unpacked, is refused before it fills the memory.
const MOST_BYTES: u64 = 512 * 1024 * 1024;
const MOST_FILES: usize = 20_000;

/// `package.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    insight: String,
    name: String,
    version: u32,
    /// The Ed25519 public key, in hexadecimal.
    signer: String,
}

/// A package read and checked: its signature, its hashes, and that it holds one version of one insight.
#[derive(Debug, Clone)]
pub struct Package {
    pub insight: String,
    /// The insight's display name in that version.
    pub name: String,
    pub info: VersionInfo,
    /// The fingerprint of the key that signed it ([`fingerprint`]).
    pub signer: String,
    /// The version folder, by path, `SHA256SUMS` included.
    files: BTreeMap<String, Vec<u8>>,
    definition: Insight,
}

/// The rest is read from the files.
impl PartialEq for Package {
    fn eq(&self, other: &Package) -> bool {
        self.signer == other.signer && self.files == other.files
    }
}

impl Eq for Package {}

/// A key's fingerprint, as two people read it to each other: the first 20 hexadecimal digits of the SHA-256 of the
/// public key, in groups of four.
pub fn fingerprint(public: &[u8; 32]) -> String {
    let digits = version::sha256_hex(public).to_ascii_uppercase();
    digits.as_bytes()[..20].chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

/// The fingerprint of the key made from `seed`: what the owner of the key tells the people they send packages to.
pub fn fingerprint_of(seed: &[u8; 32]) -> String {
    fingerprint(&SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

/// A new key's 32 secret bytes.
fn new_key() -> Result<[u8; 32], InsightError> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| failed(format!("A signing key could not be made: {e}")))?;
    Ok(seed)
}

/// The file of the signing key, in the folder where the IDE keeps this person's settings.
const KEY_FILE: &str = "insight-signing.key";

/// This person's signing key, made the first time it is asked for. `folder` is where the IDE keeps their settings,
/// outside every project; only they can read the file. A key that cannot be read is an error and is never replaced: the
/// people who know its fingerprint would take the next package for somebody else's.
pub fn signing_key(folder: &Path) -> Result<[u8; 32], InsightError> {
    let path = folder.join(KEY_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => return unhex(&text).ok_or_else(|| failed(format!("{} does not hold a signing key. Restore it from a backup, or delete it to sign with a new key.", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(failed(format!("{}: {e}", path.display()))),
    }
    let seed = new_key()?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::fs::create_dir_all(folder)
        .and_then(|()| options.open(&path))
        .and_then(|mut f| writeln!(f, "{}", hex(&seed)))
        .map_err(|e| failed(format!("{}: {e}", path.display())))?;
    Ok(seed)
}

/// The file name Export Version proposes.
pub fn file_name(id: &str, number: u32) -> String {
    format!("{id}-v{number}.{EXTENSION}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn signed_bytes(manifest: &[u8], sums: &[u8]) -> Vec<u8> {
    [SIGNED, manifest, b"\n", sums].concat()
}

// ---------------------------------------------------------------------------------------------
// Export

/// Version `number` of the insight `id`, checked against its hashes and signed with the key made from `seed`.
pub fn export(root: &ProjectRoot, id: &str, number: u32, seed: &[u8; 32]) -> Result<Vec<u8>, InsightError> {
    let dir = insight::verified(root, id, number)?;
    let sums = std::fs::read(dir.join(SUMS)).map_err(|e| failed(format!("{SUMS}: {e}")))?;
    let mut files = vec![(SUMS.to_string(), sums.clone())];
    // `verified` found every file listed and no other.
    for line in String::from_utf8_lossy(&sums).lines() {
        let path = line.split_once("  ").map_or("", |(_, p)| p);
        files.push((path.to_string(), std::fs::read(dir.join(path)).map_err(|e| failed(format!("{path}: {e}")))?));
    }
    let definition = files.iter().find(|(p, _)| p == insight::DRAFT).map(|(_, b)| b.as_slice()).unwrap_or_default();
    let name = Insight::from_json(&String::from_utf8_lossy(definition)).map_err(|e| failed(format!("Version {number} of {id}: {e}")))?.name;
    let key = SigningKey::from_bytes(seed);
    let manifest = Manifest { format: FORMAT, insight: id.to_string(), name, version: number, signer: hex(&key.verifying_key().to_bytes()) };
    let manifest = toml::to_string(&manifest).map_err(failed)?.into_bytes();
    let signature = hex(&key.sign(&signed_bytes(&manifest, &sums)).to_bytes());

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), InsightError> {
        zip.start_file(name, options).map_err(failed)?;
        zip.write_all(bytes).map_err(failed)
    };
    add(MANIFEST, &manifest)?;
    add(SIGNATURE, format!("{signature}\n").as_bytes())?;
    for (path, bytes) in &files {
        add(&format!("{FOLDER}{path}"), bytes)?;
    }
    Ok(zip.finish().map_err(failed)?.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Reading a package

/// Reads a package and checks all of it. Nothing is written.
pub fn read(bytes: &[u8]) -> Result<Package, InsightError> {
    let not = |why: &str| failed(format!("This is not an insight package: {why}."));
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| not("it is not a .cinsx file, or it is damaged"))?;
    if zip.len() > MOST_FILES {
        return Err(not("it holds too many files"));
    }
    let mut all: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut left = MOST_BYTES;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| not(&format!("one of its files cannot be read ({e})")))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(|e| not(&format!("one of its files has no name ({e})")))?.to_string();
        let mut content = Vec::new();
        // What the entry says of its size is the sender's word; what is read is counted.
        entry.take(left + 1).read_to_end(&mut content).map_err(|e| not(&format!("{name} cannot be read ({e})")))?;
        left = left.checked_sub(content.len() as u64).ok_or_else(|| not("it is too large"))?;
        if all.insert(name.clone(), content).is_some() {
            return Err(not(&format!("{name} is in it twice")));
        }
    }
    let manifest_bytes = all.remove(MANIFEST).ok_or_else(|| not("it has no package.toml"))?;
    let signature = all.remove(SIGNATURE).ok_or_else(|| not("it is not signed"))?;
    let manifest_text = String::from_utf8_lossy(&manifest_bytes).into_owned();
    match manifest_text.parse::<toml::Table>().ok().and_then(|t| t.get("format")?.as_integer()) {
        Some(n) if n == i64::from(FORMAT) => {}
        Some(n) => return Err(failed(format!("The package is of format {n}, and this version of PowerRustCOBOL AI reads format {FORMAT}. Update PowerRustCOBOL AI to import it."))),
        None => return Err(not("its package.toml cannot be read")),
    }
    let manifest: Manifest = toml::from_str(&manifest_text).map_err(|e| not(&format!("its package.toml cannot be read ({e})")))?;
    let mut files = BTreeMap::new();
    for (name, content) in all {
        let path = name.strip_prefix(FOLDER).ok_or_else(|| not(&format!("{name} does not belong in one")))?;
        files.insert(path.to_string(), content);
    }

    // The signature, over the manifest and the hashes; then the hashes, over every file.
    let sums = files.get(SUMS).ok_or_else(|| not(&format!("it has no {SUMS}")))?;
    let public: [u8; 32] = unhex(&manifest.signer).ok_or_else(|| not("it names no signer"))?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| not("it names no signer"))?;
    let signature: [u8; 64] = unhex(&String::from_utf8_lossy(&signature)).ok_or_else(|| not("its signature cannot be read"))?;
    key.verify_strict(&signed_bytes(&manifest_bytes, sums), &Signature::from_bytes(&signature))
        .map_err(|_| failed("The package was changed after it was signed. Ask the sender for it again."))?;
    let info = version::verify_files(&files).map_err(|e| failed(format!("The package is damaged: {e}")))?;

    if !is_insight_id(&manifest.insight) || info.insight != manifest.insight || info.number != manifest.version || info.number == 0 {
        return Err(not("its version is not the one it says"));
    }
    let definition = files.get(insight::DRAFT).ok_or_else(|| not("its version has no definition"))?;
    let definition = Insight::from_json(&String::from_utf8_lossy(definition)).map_err(|e| failed(format!("The insight in the package cannot be read: {e}")))?;
    if definition.id != manifest.insight {
        return Err(not("its version is not the one it says"));
    }
    Ok(Package { insight: manifest.insight, name: definition.name.clone(), info, signer: fingerprint(&public), files, definition })
}

/// A file of the project a package brings: its place in the version, its place in the project, and its list.
struct Brought {
    from: String,
    to: String,
    list: FileList,
}

impl Package {
    fn text(&self, path: &str) -> String {
        self.files.get(path).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    }

    /// Each file under `folder/` with the extension `ext`, read by `read`.
    fn each<T>(&self, folder: &str, ext: &str, read: impl Fn(&str) -> Result<T, String>) -> Result<Vec<(String, T)>, InsightError> {
        self.files
            .keys()
            .filter(|p| p.strip_prefix(folder).is_some_and(|n| !n.contains('/') && n.ends_with(ext)))
            .map(|p| read(&self.text(p)).map(|t| (p.clone(), t)).map_err(|e| failed(format!("{p}: {e}"))))
            .collect()
    }

    /// What the insight reads, and only that: a version freezes every data source and query of the project it came
    /// from. Its queries, the data sources they read, the tables and connectors their Enrich steps use, and for an
    /// insight on a model, the model and the sources of its tables.
    fn brings(&self) -> Result<(Vec<Brought>, Vec<DataSource>), InsightError> {
        let flows = self.each("flows/", ".cflow", |t| Flow::from_json(t).map_err(|e| e.to_string()))?;
        let sources = self.each("datasources/", ".cdsrc", |t| DataSource::from_toml(t).map_err(|e| e.to_string()))?;
        let tables = self.each("reference/", ".cref", RefTable::from_toml)?;
        let connectors = self.each("reference/", ".cconn", Connector::from_toml)?;

        // The tables the insight's queries name, and the model's.
        let mut names: BTreeSet<String> = BTreeSet::new();
        for q in &self.definition.queries {
            let parsed = q.parsed().map_err(|e| failed(format!("The query {}: {e}", q.name)))?;
            names.extend(std::iter::once(&parsed.from).chain(parsed.joins.iter().map(|j| &j.table)).map(|t| t.table.to_ascii_lowercase()));
        }
        let mut out = Vec::new();
        if let Some(to) = &self.definition.model {
            let model = SemanticModel::from_toml(&self.text("model.csem")).map_err(|e| failed(format!("model.csem: {e}")))?;
            names.extend(model.tables().into_iter().map(str::to_ascii_lowercase));
            if !to.strip_prefix("insights/models/").is_some_and(|n| plain(n) && n.ends_with(".csem")) {
                return Err(failed(format!("The insight names the model “{to}”, which is not under insights/models/.")));
            }
            out.push(Brought { from: "model.csem".into(), to: to.clone(), list: FileList::Models });
        }
        let mut bring = |from: &str, folder: &str, list: FileList| -> Result<(), InsightError> {
            let name = from.rsplit('/').next().unwrap_or(from);
            if !plain(name) {
                return Err(failed(format!("{from} is not a file name this project can hold.")));
            }
            out.push(Brought { from: from.to_string(), to: format!("insights/{folder}/{name}"), list });
            Ok(())
        };
        let mut read: BTreeSet<&str> = BTreeSet::new();
        let mut providers: BTreeSet<&str> = BTreeSet::new();
        for (path, flow) in flows.iter().filter(|(_, f)| names.contains(&f.name.to_ascii_lowercase())) {
            for node in &flow.nodes {
                match node {
                    Node::Source { source, .. } => read.insert(source),
                    Node::Enrich { provider, .. } => providers.insert(provider),
                    _ => false,
                };
            }
            bring(path, "flows", FileList::Flows)?;
        }
        let mut needed = Vec::new();
        for (path, source) in &sources {
            if read.contains(source.name.as_str()) || names.contains(&source.table.name.to_ascii_lowercase()) {
                bring(path, "datasources", FileList::Datasources)?;
                needed.push(source.clone());
            }
        }
        for (path, table) in tables.iter().filter(|(_, t)| providers.contains(t.name.as_str())) {
            bring(path, "reference", FileList::References)?;
            bring(&format!("reference/{}", table.file), "reference", FileList::References)?;
        }
        for (path, _) in connectors.iter().filter(|(_, c)| providers.contains(c.name.as_str())) {
            bring(path, "reference", FileList::References)?;
        }
        Ok((out, needed))
    }
}

/// A file name with nothing that leaves its folder or that a file system reads otherwise.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
}

// ---------------------------------------------------------------------------------------------
// Import

/// What an import did.
#[derive(Debug, Clone)]
pub struct Imported {
    pub outcome: Outcome,
    /// What the developer should know or do before the insight shows data here.
    pub notes: Vec<String>,
}

/// Installs `package` as a new insight: Published, its version live on Development, owned by `actor`. Refused when the
/// project has an insight of that id, removed ones included. A file the project already has is kept as it is, and a note
/// says so when the package's differs.
pub fn import<H: ProjectHost>(host: &mut H, root: &ProjectRoot, package: &Package, actor: &Actor) -> Result<Imported, InsightError> {
    let t = Instant::now();
    let id = package.insight.as_str();
    let number = package.info.number;
    let folder = insight::folder(root, id)?;
    if folder.exists() {
        return Err(failed(format!("This project already has the insight {id}. A package is imported as a new insight: import it into another project, or delete that one permanently first.")));
    }
    let (brought, sources) = package.brings()?;
    // Everything is read and decided before anything is written.
    let mut notes = Vec::new();
    let mut to_write: Vec<(PathBuf, &[u8])> = Vec::new();
    for b in &brought {
        let bytes = package.files.get(&b.from).ok_or_else(|| failed(format!("The package names {} and does not hold it.", b.from)))?;
        let to = root.resolve(&b.to).map_err(failed)?;
        match std::fs::read(&to) {
            Ok(mine) if mine == *bytes => {}
            Ok(_) => notes.push(format!("{} is already in the project and differs from the package's. The project's is kept: check that the insight reads what it should.", b.to)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => to_write.push((to, bytes)),
            Err(e) => return Err(failed(format!("{}: {e}", b.to))),
        }
    }
    let reason = format!("Imported from a package signed by {}", package.signer);
    let state = StateFile::import(id, number, actor, &reason);

    let mut written = Vec::new();
    let installed = (|| -> Result<(), InsightError> {
        for (path, bytes) in &to_write {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| failed(format!("{}: {e}", parent.display())))?;
            }
            insight::write_atomically(path, bytes).map_err(|e| failed(format!("{}: {e}", path.display())))?;
            written.push(path.clone());
        }
        version::install_snapshot(&folder.join(insight::VERSIONS), &package.files).map_err(failed)?;
        let draft = folder.join(insight::DRAFT);
        insight::write_atomically(&draft, &package.files[insight::DRAFT]).map_err(|e| failed(format!("{}: {e}", draft.display())))?;
        insight::write_state(root, id, &state)?;
        written.push(draft);
        Ok(())
    })();
    if let Err(e) = installed {
        // Only what this import made: the folder did not exist, nor did these files.
        version::make_writable(&folder);
        let _ = std::fs::remove_dir_all(&folder);
        for (path, _) in &to_write {
            let _ = std::fs::remove_file(path);
        }
        return Err(e);
    }
    for b in &brought {
        host.record(&b.to, b.list).map_err(failed)?;
    }
    host.record(&format!("insights/{id}/{}", insight::DRAFT), FileList::Insights).map_err(failed)?;
    crate::host::gain_backend_for_insight(host, root, FileList::Insights).map_err(failed)?;
    host.written(&written);
    let mut steps = vec![Step { name: "import", ms: t.elapsed().as_millis() }];

    let t = Instant::now();
    let mut lacking = missing(root, &sources);
    let changed = cobolt_compiler::backend_build::regenerate_insights(root.dir());
    match changed {
        Ok(changed) => {
            host.written(&changed);
            written.extend(changed);
        }
        Err(e) if lacking.is_empty() => notes.push(format!("The Backend's insight programs could not be written yet: {e}")),
        Err(_) => lacking.push("The Backend's programs for this insight are written at the next build, once the project has what is listed above.".into()),
    }
    steps.push(Step { name: "regenerate", ms: t.elapsed().as_millis() });
    notes.extend(lacking);
    let mut outcome = insight::outcome(id, state, Some(number), steps);
    outcome.written = written.iter().map(|p| insight::rel(root, p)).collect();
    Ok(Imported { outcome, notes })
}

/// What the data sources need that the project does not have: a connection, a file, a program.
fn missing(root: &ProjectRoot, sources: &[DataSource]) -> Vec<String> {
    let connections = cobolt_compiler::project_connections(root.manifest());
    let sql: Vec<String> = cobolt_compiler::project_manifest_view(root.manifest()).map(|v| v.sql_connections.into_iter().map(|c| c.name).collect()).unwrap_or_default();
    let has = |list: &[String], name: &str| list.iter().any(|n| n.eq_ignore_ascii_case(name));
    let rest: Vec<String> = connections.rest.iter().map(|c| c.name.clone()).collect();
    let aws: Vec<String> = connections.aws.iter().map(|c| c.name.clone()).collect();
    let mut out = Vec::new();
    for s in sources {
        let (kind, known) = match s.kind {
            SourceKind::Sql => ("SQL", &sql),
            SourceKind::Rest => ("REST", &rest),
            _ => ("AWS", &aws),
        };
        if let Some(c) = s.connection.as_deref().filter(|c| !has(known, c)) {
            out.push(format!("The data source {} reads through the {kind} connection {c}, which this project does not have: add it in the project's connections.", s.name));
        }
        if let Some(cidx) = s.cidx.as_deref().filter(|p| !root.dir().join(p).is_file()) {
            out.push(format!("The data source {} reads the indexed file {cidx}, which is not in this project: add it.", s.name));
        }
        if let Some(path) = s.path.as_deref().filter(|p| s.connection.is_none() && !root.dir().join(p).is_file()) {
            out.push(format!("The data source {} reads the file {path}, which is not in this project: put it there.", s.name));
        }
        if let Some(program) = &s.program {
            out.push(format!("The data source {} gets its rows from the Backend program {program}: the package does not carry it. Add it to this project's Backend if it is not there.", s.name));
        }
    }
    out
}

/// Test support for the IDE's dialog: a package that was read, with nothing in it.
#[doc(hidden)]
pub mod testing {
    use super::*;

    pub fn package(id: &str, number: u32) -> Package {
        let definition = Insight::from_json(&format!(r#"{{"format": 1, "id": "{id}", "name": "X", "pages": [{{"id": "page-1", "name": "Overview", "visuals": []}}]}}"#)).expect("a blank insight");
        let info = VersionInfo {
            format: version::VERSION_FORMAT,
            insight: id.into(),
            number,
            label: format!("v{number}"),
            notes: String::new(),
            author: "ana".into(),
            time: "2026-12-24T10:00:00Z".into(),
            draft_hash: String::new(),
            player: "2.1.0".into(),
            contract: 1,
        };
        Package { insight: id.into(), name: "X".into(), info, signer: fingerprint(&[0; 32]), files: BTreeMap::new(), definition }
    }
}
