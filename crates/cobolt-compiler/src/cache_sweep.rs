// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the compiled-crate cache keeps, and what it lets go (spec 101 follow-up, 2026-12-11).
//!
//! Cargo never removes a unit from a target folder. In the shared cache every program adds its own
//! variant of each crate it uses: the same platform crate is compiled again for a program whose graph
//! differs (its `Cargo.lock`, the features it turns on, the profile), and the variant stays when the
//! program changes or goes away. On one developer's machine the cache reached 31 GB, 4,145 files of
//! `cobolt_runtime` alone, and filled the disk.
//!
//! So the cache keeps a **record of use**: after each Build that reaches cargo, the units cargo named
//! for that program (every `-<16 hex digits>` unit in its `--message-format=json` stream, fresh ones
//! included) are written to `used/<program>-<profile>.toml`. The platform's warm-up records each
//! variant it compiles the same way. Once a day, after a Build and only when cargo's own lock on the
//! cache is free, [`sweep`] removes:
//! - every unit (`deps/`, `.fingerprint/`, `build/`) that no live record names and that nothing has
//!   written for [`Policy::grace`]: a unit compiled by a tool that keeps no record is safe that long;
//! - incremental state not written for the grace period (it only speeds up a recompile);
//! - a program's executable at the profile's root that no live record names, after the same grace;
//! - a program's staging folder (`cobolt-build-<name>`) that nothing has written for
//!   [`Policy::program_age`], with no live record. Test projects in temporary folders end there.
//!
//! A record lives while its program's staging folder exists and it is younger than
//! [`Policy::program_age`]; a warm-up record lives until the next warm-up replaces it.
//!
//! What is removed is only ever a cache: cargo compiles a missing unit again (a missing output makes a
//! unit dirty), so a sweep can cost a recompile and never a wrong build.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// The records' folder inside the cache.
pub(crate) const USED_DIR: &str = "used";
/// Its mtime is the last sweep's time.
const SWEPT_STAMP: &str = ".swept";
/// The profiles cargo writes under the cache.
const PROFILES: [&str; 2] = ["debug", "release"];
/// The folders of a profile whose entries are units, named `<name>-<16 hex digits>[.<ext>]`.
const UNIT_FOLDERS: [&str; 3] = ["deps", ".fingerprint", "build"];

/// How long things are kept.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Policy {
    /// A unit no record names is kept until nothing has written it for this long.
    pub grace: Duration,
    /// A program's record, and its staging folder, go after this long without a Build.
    pub program_age: Duration,
    /// A sweep runs at most this often.
    pub every: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        const DAY: u64 = 24 * 60 * 60;
        Policy { grace: Duration::from_secs(7 * DAY), program_age: Duration::from_secs(30 * DAY), every: Duration::from_secs(DAY) }
    }
}

/// Who a record is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    /// A program's Build: lives while its staging folder does, and for [`Policy::program_age`].
    Program,
    /// The platform's warm-up: lives until the next warm-up of the same variant.
    Warmup,
}

/// The units one program's last Build used, in one profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Use {
    pub kind: Kind,
    /// The program (`bin_name`), or the warm-up's variant.
    pub name: String,
    /// `debug` or `release`.
    pub profile: String,
    /// The program's staging folder (`cobolt-build-<name>`), for a Program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<PathBuf>,
    /// The executable cargo writes at the profile's root, for a Program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// The units' hashes (16 hex digits).
    pub units: BTreeSet<String>,
}

/// What a sweep removed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Swept {
    pub units: usize,
    pub entries: usize,
    pub incremental: usize,
    pub executables: usize,
    pub records: usize,
    pub programs: Vec<String>,
    pub bytes: u64,
}

impl Swept {
    pub fn is_empty(&self) -> bool {
        self.entries == 0 && self.incremental == 0 && self.executables == 0 && self.records == 0 && self.programs.is_empty()
    }
}

// ── The record ───────────────────────────────────────────────────────────────

/// The unit hash in one path component: `name-<16 hex>` at its end or before a `.`.
fn unit_hash(component: &str) -> Option<&str> {
    let bytes = component.as_bytes();
    let mut i = 0;
    while let Some(dash) = component[i..].find('-').map(|d| d + i) {
        let start = dash + 1;
        let end = start + 16;
        if end <= bytes.len()
            && bytes[start..end].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
            && (end == bytes.len() || bytes[end] == b'.')
        {
            return Some(&component[start..end]);
        }
        i = start;
    }
    None
}

/// Every unit hash in the paths of cargo's `--message-format=json` stream that lie under `cache`:
/// the files of each `compiler-artifact` (fresh units included) and the `out_dir` of each
/// `build-script-executed`.
pub(crate) fn units_in_cargo_json(json: &str, cache: &Path) -> BTreeSet<String> {
    let mut units = BTreeSet::new();
    let mut take = |path: &str| {
        let p = Path::new(path);
        let Ok(rest) = p.strip_prefix(cache) else { return };
        for c in rest.components() {
            if let Some(h) = unit_hash(&c.as_os_str().to_string_lossy()) {
                units.insert(h.to_owned());
            }
        }
    };
    for line in json.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        match v.get("reason").and_then(|r| r.as_str()) {
            Some("compiler-artifact") => {
                for f in v.get("filenames").and_then(|f| f.as_array()).into_iter().flatten() {
                    if let Some(s) = f.as_str() {
                        take(s);
                    }
                }
                if let Some(s) = v.get("executable").and_then(|e| e.as_str()) {
                    take(s);
                }
            }
            Some("build-script-executed") => {
                if let Some(s) = v.get("out_dir").and_then(|o| o.as_str()) {
                    take(s);
                }
            }
            _ => {}
        }
    }
    units
}

fn record_path(cache: &Path, kind: Kind, name: &str, profile: &str) -> PathBuf {
    let prefix = match kind {
        Kind::Program => "program",
        Kind::Warmup => "warmup",
    };
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    cache.join(USED_DIR).join(format!("{prefix}-{safe}-{profile}.toml"))
}

/// Write `used` as its program's record, replacing the last one. Written aside and renamed, so a
/// sweep never reads half a record.
pub(crate) fn record(cache: &Path, used: &Use) -> std::io::Result<()> {
    let path = record_path(cache, used.kind, &used.name, &used.profile);
    std::fs::create_dir_all(path.parent().unwrap_or(cache))?;
    let text = toml::to_string(used).map_err(|e| std::io::Error::other(e.to_string()))?;
    let aside = path.with_extension(format!("toml.{}", std::process::id()));
    std::fs::write(&aside, text)?;
    std::fs::rename(&aside, &path)
}

/// Every record in the cache, with its file and when it was written.
fn records(cache: &Path) -> Vec<(PathBuf, SystemTime, Option<Use>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(cache.join(USED_DIR)).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("toml") {
            continue;
        }
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let used = std::fs::read_to_string(&p).ok().and_then(|t| toml::from_str::<Use>(&t).ok());
        out.push((p, when, used));
    }
    out
}

/// Whether a record still speaks for a program.
fn alive(used: &Use, written: SystemTime, now: SystemTime, policy: &Policy) -> bool {
    match used.kind {
        Kind::Warmup => true,
        Kind::Program => {
            let young = now.duration_since(written).map(|age| age < policy.program_age).unwrap_or(true);
            young && used.staging.as_ref().is_none_or(|s| s.is_dir())
        }
    }
}

// ── The lock ─────────────────────────────────────────────────────────────────

/// Cargo's own locks on the cache, one per profile (`<cache>/<profile>/.cargo-lock`, held by cargo
/// for a whole build), taken without waiting. `None` while any build is running.
struct CargoLocks(#[allow(dead_code)] Vec<std::fs::File>);

fn try_cargo_locks(cache: &Path) -> Option<CargoLocks> {
    let mut held = Vec::new();
    for profile in PROFILES {
        let dir = cache.join(profile);
        if !dir.is_dir() {
            continue;
        }
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join(".cargo-lock")).ok()?;
        file.try_lock().ok()?;
        held.push(file);
    }
    Some(CargoLocks(held))
}

// ── The sweep ────────────────────────────────────────────────────────────────

/// The newest write in `path`: its own time, and for a folder that of everything in it
/// (`.DS_Store` aside: Finder writes it when a folder is merely looked at). Stops early at the first
/// time newer than `newer_than`.
fn newest(path: &Path, newer_than: SystemTime) -> SystemTime {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return SystemTime::UNIX_EPOCH };
    let mut best = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if best > newer_than || !meta.is_dir() {
        return best;
    }
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        if e.file_name() == ".DS_Store" {
            continue;
        }
        let t = newest(&e.path(), newer_than);
        if t > best {
            best = t;
            if best > newer_than {
                break;
            }
        }
    }
    best
}

fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| size(&e.path())).sum()
}

fn remove(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Whether the unit entry `name` (with `hash`) is a recorded program's own binary. Cargo names only
/// the copy at the profile's root in its messages (`debug/beta`, no hash), so the unit behind it
/// (`deps/beta-<hash>`, `.fingerprint/beta-<hash>`; `my_app-<hash>` in `deps` for `my-app`) is kept by
/// its name.
fn own_unit(name: &str, hash: &str, profile: &str, kept_exes: &BTreeSet<(String, String)>) -> bool {
    let Some(stem) = name.find(&format!("-{hash}")).map(|i| &name[..i]) else { return false };
    kept_exes.iter().any(|(p, exe)| {
        let exe = exe.strip_suffix(".exe").unwrap_or(exe);
        p == profile && (stem == exe || stem == exe.replace('-', "_"))
    })
}

/// Sweep `cache` (the `shared-target` in `build_root`) by `policy` at `now`: see the module's
/// documentation. Takes cargo's locks first; `Ok(None)` when a build holds one.
pub(crate) fn sweep(cache: &Path, build_root: &Path, now: SystemTime, policy: &Policy) -> std::io::Result<Option<Swept>> {
    let Some(_locks) = try_cargo_locks(cache) else { return Ok(None) };
    let mut swept = Swept::default();
    let cutoff = now.checked_sub(policy.grace).unwrap_or(SystemTime::UNIX_EPOCH);

    // The live records; the rest go.
    let mut kept_units: BTreeSet<String> = BTreeSet::new();
    let mut kept_exes: BTreeSet<(String, String)> = BTreeSet::new();
    let mut kept_staging: BTreeSet<PathBuf> = BTreeSet::new();
    for (path, written, used) in records(cache) {
        match used {
            Some(u) if alive(&u, written, now, policy) => {
                if let Some(exe) = &u.exe {
                    kept_exes.insert((u.profile.clone(), exe.clone()));
                }
                if let Some(s) = &u.staging {
                    kept_staging.insert(s.clone());
                }
                kept_units.extend(u.units);
            }
            _ => {
                if std::fs::remove_file(&path).is_ok() {
                    swept.records += 1;
                }
            }
        }
    }

    for profile in PROFILES {
        let root = cache.join(profile);
        if !root.is_dir() {
            continue;
        }
        let mut gone_units: BTreeSet<String> = BTreeSet::new();
        for folder in UNIT_FOLDERS {
            for e in std::fs::read_dir(root.join(folder)).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(hash) = unit_hash(&name) else { continue };
                if kept_units.contains(hash) || own_unit(&name, hash, profile, &kept_exes) || newest(&e.path(), cutoff) > cutoff {
                    continue;
                }
                let bytes = size(&e.path());
                if remove(&e.path()).is_ok() {
                    swept.entries += 1;
                    swept.bytes += bytes;
                    gone_units.insert(hash.to_owned());
                }
            }
        }
        swept.units += gone_units.len();
        for e in std::fs::read_dir(root.join("incremental")).into_iter().flatten().flatten() {
            if newest(&e.path(), cutoff) > cutoff {
                continue;
            }
            let bytes = size(&e.path());
            if remove(&e.path()).is_ok() {
                swept.incremental += 1;
                swept.bytes += bytes;
            }
        }
        // A program's executable and its `.d`, at the profile's root.
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || e.file_type().map(|t| t.is_dir()).unwrap_or(true) {
                continue;
            }
            let stem = name.strip_suffix(".d").unwrap_or(&name);
            let stem = stem.strip_suffix(".exe").unwrap_or(stem);
            if kept_exes.iter().any(|(p, exe)| p == profile && exe.strip_suffix(".exe").unwrap_or(exe) == stem) {
                continue;
            }
            if newest(&e.path(), cutoff) > cutoff {
                continue;
            }
            let bytes = size(&e.path());
            if remove(&e.path()).is_ok() {
                swept.executables += 1;
                swept.bytes += bytes;
            }
        }
    }

    // Staging folders nobody has built in for a long time.
    let old = now.checked_sub(policy.program_age).unwrap_or(SystemTime::UNIX_EPOCH);
    for e in std::fs::read_dir(build_root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if !name.starts_with("cobolt-build-") || !path.is_dir() || kept_staging.contains(&path) {
            continue;
        }
        if newest(&path, old) > old {
            continue;
        }
        let bytes = size(&path);
        if std::fs::remove_dir_all(&path).is_ok() {
            swept.programs.push(name);
            swept.bytes += bytes;
        }
    }

    let stamp = cache.join(USED_DIR).join(SWEPT_STAMP);
    std::fs::create_dir_all(cache.join(USED_DIR))?;
    std::fs::write(&stamp, b"")?;
    Ok(Some(swept))
}

/// Whether a sweep is due: none in the last [`Policy::every`].
pub(crate) fn due(cache: &Path, now: SystemTime, policy: &Policy) -> bool {
    std::fs::metadata(cache.join(USED_DIR).join(SWEPT_STAMP))
        .and_then(|m| m.modified())
        .map(|t| now.duration_since(t).map(|age| age >= policy.every).unwrap_or(false))
        .unwrap_or(true)
}

/// After a Build: sweep when one is due, with the default policy, and say what went. Never fails the
/// Build; a sweep that cannot run now runs after a later one.
pub(crate) fn sweep_if_due(cache: &Path, build_root: &Path, log: &dyn Fn(&str)) {
    let (now, policy) = (SystemTime::now(), Policy::default());
    if !due(cache, now, &policy) {
        return;
    }
    match sweep(cache, build_root, now, &policy) {
        Ok(Some(s)) if !s.is_empty() => log(&format!(
            "🧹 Compiled-crate cache: removed {} compiled units no program uses any more, {} incremental folders, {} old programs ({})",
            s.units,
            s.incremental,
            s.programs.len(),
            crate::build_cache::human_size(s.bytes)
        )),
        Ok(_) => {}
        Err(e) => log(&format!("⚠️  The compiled-crate cache could not be tidied: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "0123456789abcdef";
    const H2: &str = "fedcba9876543210";

    fn ago(days: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(days * 24 * 3600)
    }

    fn touch(path: &Path, when: SystemTime) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if !path.exists() {
            std::fs::write(path, b"x").unwrap();
        }
        std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
    }

    /// Give every folder under `dir` the time of its newest content, as a disk would have it (the test
    /// makes them all now).
    fn settle(dir: &Path) -> SystemTime {
        let mut best = SystemTime::UNIX_EPOCH;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let t = if e.file_type().unwrap().is_dir() { settle(&e.path()) } else { e.metadata().unwrap().modified().unwrap() };
            if e.file_name() != ".DS_Store" {
                best = best.max(t);
            }
        }
        std::fs::File::open(dir).unwrap().set_modified(best).unwrap();
        best
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prc-cache-sweep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_unit_hash_is_sixteen_hex_digits_after_a_dash() {
        assert_eq!(unit_hash(&format!("libcobolt_runtime-{H1}.rlib")), Some(H1));
        assert_eq!(unit_hash(&format!("cobolt-forms-{H1}")), Some(H1));
        assert_eq!(unit_hash(&format!("cobolt_runtime-{H1}.cgu.rcgu.o")), Some(H1));
        assert_eq!(unit_hash("cobolt-forms"), None);
        assert_eq!(unit_hash("aliasdemo-07ss4ix4d0j9e"), None);
        assert_eq!(unit_hash(&format!("x-{H1}0")), None, "seventeen digits are not a unit hash");
        assert_eq!(unit_hash("x-0123456789ABCDEF"), None, "cargo writes lower case");
    }

    #[test]
    fn the_units_of_a_build_are_read_from_cargos_messages() {
        let cache = Path::new("/c/shared-target");
        let json = format!(
            "{{\"reason\":\"compiler-artifact\",\"fresh\":true,\"filenames\":[\"/c/shared-target/debug/deps/libserde-{H1}.rlib\",\"/c/shared-target/debug/deps/libserde-{H1}.rmeta\"],\"executable\":null}}\n\
             {{\"reason\":\"build-script-executed\",\"out_dir\":\"/c/shared-target/debug/build/ring-{H2}/out\"}}\n\
             {{\"reason\":\"compiler-artifact\",\"filenames\":[\"/elsewhere/deps/libx-aaaaaaaaaaaaaaaa.rlib\"]}}\n\
             {{\"reason\":\"compiler-message\",\"message\":{{}}}}\nnot json\n"
        );
        let units = units_in_cargo_json(&json, cache);
        assert_eq!(units.into_iter().collect::<Vec<_>>(), vec![H1.to_string(), H2.to_string()]);
    }

    #[test]
    fn what_no_live_record_names_goes_after_the_grace_and_the_rest_stays() {
        let root = scratch("policy");
        let cache = root.join("shared-target");
        let staging = root.join("cobolt-build-app");
        std::fs::create_dir_all(&staging).unwrap();
        // Units: H1 used by the app; H2 used by nobody, old; a third used by nobody, recent.
        let recent = "1111111111111111";
        for (h, when) in [(H1, ago(60)), (H2, ago(60)), (recent, ago(1))] {
            touch(&cache.join(format!("debug/deps/libk-{h}.rlib")), when);
            touch(&cache.join(format!("debug/.fingerprint/k-{h}/lib-k")), when);
            touch(&cache.join(format!("debug/build/k-{h}/out/x")), when);
        }
        touch(&cache.join("debug/incremental/k-abc/s-1/x"), ago(60));
        touch(&cache.join("debug/incremental/k-def/s-1/x"), ago(1));
        touch(&cache.join("debug/app"), ago(60));
        touch(&cache.join("debug/gone"), ago(60));
        touch(&cache.join("debug/gone.d"), ago(60));
        let used = Use { kind: Kind::Program, name: "app".into(), profile: "debug".into(), staging: Some(staging.clone()), exe: Some("app".into()), units: [H1.to_string()].into() };
        record(&cache, &used).unwrap();
        // A record whose program's staging folder is gone, and an old program folder with no record.
        let dead = Use { name: "dead".into(), staging: Some(root.join("cobolt-build-dead")), ..used.clone() };
        record(&cache, &dead).unwrap();
        touch(&root.join("cobolt-build-old/Cargo.toml"), ago(45));
        touch(&root.join("cobolt-build-old/.DS_Store"), ago(0));
        settle(&cache);
        settle(&root.join("cobolt-build-old"));

        let s = sweep(&cache, &root, SystemTime::now(), &Policy::default()).unwrap().expect("no build holds the lock");
        let exists = |p: &str| cache.join(p).exists();
        assert!(exists(&format!("debug/deps/libk-{H1}.rlib")) && exists(&format!("debug/.fingerprint/k-{H1}")) && exists(&format!("debug/build/k-{H1}")), "a recorded unit stays");
        assert!(!exists(&format!("debug/deps/libk-{H2}.rlib")) && !exists(&format!("debug/.fingerprint/k-{H2}")) && !exists(&format!("debug/build/k-{H2}")), "an old unit nobody records goes");
        assert!(exists(&format!("debug/deps/libk-{recent}.rlib")), "a recent unit stays, recorded or not");
        assert!(!exists("debug/incremental/k-abc") && exists("debug/incremental/k-def"));
        assert!(exists("debug/app") && !exists("debug/gone") && !exists("debug/gone.d"));
        assert!(!root.join("cobolt-build-old").exists(), "an old staging folder goes, .DS_Store or not");
        assert!(staging.exists());
        assert_eq!((s.units, s.entries, s.incremental, s.executables, s.records, s.programs.clone()), (1, 3, 1, 2, 1, vec!["cobolt-build-old".to_string()]));
        assert!(!due(&cache, SystemTime::now(), &Policy::default()) && due(&cache, SystemTime::now() + Duration::from_secs(25 * 3600), &Policy::default()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// **The record covers every unit a program needs**, with real cargo: two programs build one path
    /// crate (with a build script) in two variants into one cache; only the second is recorded. A sweep
    /// with no grace removes the first's variant and keeps the second's: the second then rebuilds with
    /// every unit fresh, and the first still builds (it compiles again).
    #[test]
    fn a_sweep_keeps_exactly_what_a_recorded_program_needs() {
        let root = scratch("cargo");
        let cache = root.join("shared-target");
        let dep = root.join("dep");
        std::fs::create_dir_all(dep.join("src")).unwrap();
        std::fs::write(dep.join("Cargo.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[features]\nextra = []\n").unwrap();
        std::fs::write(dep.join("build.rs"), "fn main() { println!(\"cargo:rerun-if-changed=build.rs\"); }\n").unwrap();
        std::fs::write(dep.join("src/lib.rs"), "pub fn f() -> u32 { if cfg!(feature = \"extra\") { 2 } else { 1 } }\n").unwrap();
        let program = |name: &str, features: &str| {
            let dir = root.join(format!("cobolt-build-{name}"));
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(
                dir.join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ndep = {{ path = \"../dep\", features = [{features}] }}\n[workspace]\n"),
            )
            .unwrap();
            std::fs::write(dir.join("src/main.rs"), "fn main() { println!(\"{}\", dep::f()); }\n").unwrap();
            dir
        };
        let build = |dir: &Path| -> String {
            let out = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .args(["build", "--offline", "--message-format=json"])
                .current_dir(dir)
                .env("CARGO_TARGET_DIR", &cache)
                .env_remove("RUSTFLAGS")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let units_on_disk = || -> BTreeSet<String> {
            UNIT_FOLDERS
                .iter()
                .flat_map(|f| std::fs::read_dir(cache.join("debug").join(f)).into_iter().flatten().flatten())
                .filter_map(|e| unit_hash(&e.file_name().to_string_lossy()).map(str::to_owned))
                .collect()
        };
        let (a, b) = (program("alpha", ""), program("beta", "\"extra\""));
        let a_units = units_in_cargo_json(&build(&a), &cache);
        let b_units = units_in_cargo_json(&build(&b), &cache);
        let only_a: BTreeSet<String> = a_units.difference(&b_units).cloned().collect();
        assert!(!only_a.is_empty() && b_units.len() >= 3, "two variants were compiled: alpha {a_units:?}, beta {b_units:?}");
        record(&cache, &Use { kind: Kind::Program, name: "beta".into(), profile: "debug".into(), staging: Some(b.clone()), exe: Some("beta".into()), units: b_units.clone() }).unwrap();

        let now = SystemTime::now() + Duration::from_secs(1);
        let policy = Policy { grace: Duration::ZERO, ..Policy::default() };
        let s = sweep(&cache, &root, now, &policy).unwrap().expect("no build holds the lock");
        let left = units_on_disk();
        println!("swept {s:?}; alpha alone had {only_a:?}; left {left:?}");
        assert!(only_a.iter().all(|h| !left.contains(h)), "alpha's own units are gone");
        assert!(b_units.iter().all(|h| left.contains(h)), "beta's units stay");
        assert!(cache.join("debug/beta").exists() && !cache.join("debug/alpha").exists());

        let again = build(&b);
        let compiled: Vec<String> = again
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v["reason"] == "compiler-artifact" && v["fresh"] == false)
            .map(|v| v["target"]["name"].to_string())
            .collect();
        assert!(compiled.is_empty(), "beta rebuilt with every unit fresh; compiled again: {compiled:?}");
        assert_eq!(units_in_cargo_json(&again, &cache), b_units);
        build(&a);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_is_swept_while_cargo_builds() {
        let root = scratch("lock");
        let cache = root.join("shared-target");
        touch(&cache.join(format!("debug/deps/libk-{H2}.rlib")), ago(60));
        settle(&cache);
        let held = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(cache.join("debug/.cargo-lock")).unwrap();
        held.lock().unwrap();
        assert_eq!(sweep(&cache, &root, SystemTime::now(), &Policy::default()).unwrap(), None);
        assert!(cache.join(format!("debug/deps/libk-{H2}.rlib")).exists());
        held.unlock().unwrap();
        assert!(sweep(&cache, &root, SystemTime::now(), &Policy::default()).unwrap().is_some());
        assert!(!cache.join(format!("debug/deps/libk-{H2}.rlib")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
