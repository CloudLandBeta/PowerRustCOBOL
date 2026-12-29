// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 113 on a real Web project (a copy of `examples/PowerOficina`): `package_web` writes **exactly two files**
//! (`<name>.zip` and the install script of this system) and nothing else; a setting the package cannot install is
//! refused at the first step, before the page is built, and leaves the chosen folder as it was.
//!
//! The refusals run in every sweep. The real package builds the page and the Backend, so it is `#[ignore]` like the
//! other real builds: `cargo test -p cobolt-project-tools --test package_web -- --ignored --nocapture`.

use cobolt_project_tools::web::generator::GeneratorBackend;
use cobolt_project_tools::web::package::{package_web, PackageError, PackageOptions, Step};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const ADDRESS: &str = "wss://oficina.example.com/ws";
const AUTH: &str = "\n[auth]\nissuer = [\"https://login.example.com\"]\naudiences = [\"api\"]\n";

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A copy of PowerOficina without its built output, with the address and the sign-in the test gives it.
fn project(tag: &str, backend_url: &str, auth: bool) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("prc-spec113-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerOficina");
    let dir = root.join("PowerOficina");
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), "dist" | "debug" | "temp" | "spec" | "tests") {
            continue;
        }
        let (src, dst) = (entry.path(), dir.join(&name));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(&src, &dst).unwrap();
        }
    }
    let manifest = dir.join("PowerOficina.project.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    // The example's own address is whatever the committed manifest holds (empty at the time of writing; the IDE writes
    // `ws://127.0.0.1:8443` when it saves the project), so the test sets the line instead of matching a value: a test that
    // matched the value passed on a developer's re-saved copy and failed on a clean checkout.
    let mut set = 0;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            if line.starts_with("backend_url = ") {
                set += 1;
                format!("backend_url = \"{backend_url}\"")
            } else {
                line.to_string()
            }
        })
        .collect();
    assert_eq!(set, 1, "the example's manifest must have exactly one `backend_url` line");
    std::fs::write(&manifest, lines.join("\n") + "\n").unwrap();
    if auth {
        let toml = dir.join("backend").join("backend.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap();
        text.push_str(AUTH);
        std::fs::write(&toml, text).unwrap();
    }
    (root, manifest)
}

fn link() {
    cobolt_project_tools::web::link(Arc::new(GeneratorBackend));
}

/// The package of this machine's own system, in English: what `package_web` has always made.
fn en() -> PackageOptions {
    PackageOptions { lang: "en".into(), ..Default::default() }
}

#[test]
fn a_setting_the_package_cannot_install_stops_at_the_first_step_and_writes_nothing() {
    link();
    let started = Instant::now();
    // Spec 119: the project's own address is no longer read by the package (the installer asks the server's), so an
    // address on this computer, or none, is not refused: a Backend that anyone may call still is.
    let cases = [
        ("a Backend that anyone may call", ADDRESS, false, "[auth]"),
        ("a Backend that anyone may call, on this computer's address", "ws://127.0.0.1:8443", false, "[auth]"),
        ("a Backend that anyone may call, with no address", "", false, "[auth]"),
    ];
    for (what, url, auth, expect) in cases {
        let (root, manifest) = project("refuse", url, auth);
        let out = root.join("out");
        let mut steps = Vec::new();
        let e = package_web(&manifest, &out, &en(), &mut |s| steps.push(s)).expect_err(what);
        assert!(matches!(&e, PackageError::Refused(why) if why.contains(expect)), "{what}: {e}");
        assert_eq!(steps, [Step::Check], "{what}: a refusal stops before the page is built");
        assert!(!out.exists(), "{what}: the chosen folder is not even made");
        assert!(!root.join("PowerOficina").join("dist").exists(), "{what}: nothing was built");
        let _ = std::fs::remove_dir_all(&root);
    }
    println!("package_web: {} refusals, each at Check, nothing written; {} ms", cases.len(), started.elapsed().as_millis());
}

#[test]
fn a_folder_that_already_holds_files_is_left_alone_when_the_package_is_refused() {
    link();
    let (root, manifest) = project("keep", ADDRESS, false);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("mine.txt"), "the developer's").unwrap();
    let before: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name()).collect();
    let _ = package_web(&manifest, &out, &en(), &mut |_| {}).expect_err("refused");
    let after: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(before, after);
    assert_eq!(std::fs::read_to_string(out.join("mine.txt")).unwrap(), "the developer's");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "builds the page and the Backend (cargo and the SDK); takes minutes"]
fn a_real_package_is_exactly_two_files() {
    link();
    let (root, manifest) = project("real", ADDRESS, true);
    let out = root.join("out");
    let started = Instant::now();
    let mut steps = Vec::new();
    let mut at: Vec<(Step, f64)> = Vec::new();
    let packaged = package_web(&manifest, &out, &en(), &mut |s| {
        at.push((s, started.elapsed().as_secs_f64()));
        steps.push(s);
    })
    .unwrap_or_else(|e| panic!("the package was not made: {e}"));

    assert_eq!(steps, [Step::Check, Step::Page, Step::Backend, Step::Prove, Step::Zip, Step::Script, Step::Done]);
    let mut names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    // The example's manifest names the project `PowerOficina.project`: the files carry the project's own name.
    let stem = "PowerOficina.project";
    let mut want = [format!("{stem}.zip"), format!("{stem}-install.{}", if cfg!(windows) { "ps1" } else { "sh" })];
    want.sort();
    assert_eq!(names, want, "exactly two files, and no leftovers");
    assert!(packaged.has_backend && packaged.wss);

    let mut z = zip::ZipArchive::new(std::fs::File::open(&packaged.zip).unwrap()).unwrap();
    let listing: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().into_owned()).collect();
    assert!(listing.iter().any(|n| n.starts_with("bin/") && n.contains("backend") && !n.ends_with(".json")), "{listing:?} has the Backend");
    // Spec 114 T32 (R19, AC8): the bill of materials is in the zip whichever way the Backend was made, and when the runner is
    // named (`PRC_BACKEND_RUNNER`) PowerOficina, whose programs the module serves in full, is made as a module.
    let made = packaged.backend.as_ref().expect("a package with a Backend says how the Backend was made");
    if std::env::var_os(cobolt_compiler::backend_module::BACKEND_RUNNER_ENV).is_some() {
        assert_eq!(made.engine, cobolt_compiler::backend_module::BackendEngine::Module, "{:?}", made.reasons);
        assert!(made.reasons.is_empty(), "{:?}", made.reasons);
    }
    assert!(listing.iter().any(|n| n == "bin/sbom.cdx.json"), "the bill of materials is in the zip: {listing:?}");
    for want in ["web/index.html", "backend.toml", "LICENSE", "NOTICE"] {
        assert!(listing.iter().any(|n| n == want), "{want} in {listing:?}");
    }
    // What the zip holds is the page, the Backend, its settings, the seed data and the notices: nothing of the project's source
    // sits at its root (`web/forms/*.json` is the built page's own data, not the project's forms).
    let top: std::collections::BTreeSet<&str> = listing.iter().map(|n| n.split('/').next().unwrap_or("")).collect();
    let allowed = ["web", "bin", "data", "assets", "backend.toml", "sql-connections.toml", "LICENSE", "NOTICE", "NOTICE-RUNTIME.txt"];
    let strangers: Vec<_> = top.iter().filter(|t| !allowed.contains(*t)).collect();
    assert!(strangers.is_empty(), "the zip's root holds only what runs: {strangers:?}");
    for bad in ["hosting", ".wcfrm", ".cfrm", ".cbl", ".map", ".pdb", "agentic_ai", "Knowledge Base"] {
        let found: Vec<_> = listing.iter().filter(|n| n.contains(bad)).take(5).collect();
        assert!(found.is_empty(), "{bad} must not be in the zip: {found:?}");
    }
    let mut toml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("backend.toml").unwrap(), &mut toml).unwrap();
    // Spec 119: the package names no server: the Backend's allowed origin and the page's address carry the stand-in host
    // the installer replaces, never the project's own address.
    let ph = cobolt_web_bundle::install::SERVER_PLACEHOLDER;
    assert!(toml.contains(&format!("https://{ph}")) && !toml.contains("oficina.example.com") && toml.contains("127.0.0.1:8443"), "{toml}");
    let mut config = String::new();
    std::io::Read::read_to_string(&mut z.by_name("web/config.json").unwrap(), &mut config).unwrap();
    // 2.1.96: the page's address keeps `/ws`, the one path nginx hands to the Backend.
    assert!(config.contains(&format!("\"wss://{ph}/ws\"")) && !config.contains("oficina.example.com"), "{config}");

    let text = std::fs::read_to_string(&packaged.script).unwrap();
    assert!(text.contains(&packaged.sha256), "the script checks the zip it was made with");
    assert!(!text.to_lowercase().contains("cobolt"), "no internal name in a script a customer reads");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&packaged.script).unwrap().permissions().mode() & 0o111, 0o111, "the script is executable");
        let ok = std::process::Command::new("bash").arg("-n").arg(&packaged.script).status().unwrap();
        assert!(ok.success(), "bash parses the script");
    }

    println!("package_web (PowerOficina, {ADDRESS}):");
    println!("  files      : {names:?}");
    println!("  zip        : {} bytes, {} entries, sha256 {}...", packaged.zip_bytes, packaged.files_in_zip, &packaged.sha256[..12]);
    println!("  script     : {} bytes; the command: {}", text.len(), packaged.command());
    println!("  secrets    : {:?}", packaged.required_secrets);
    for (step, secs) in &packaged.timings {
        println!("  step {:<8}: {:>7.1} s", step.key(), secs);
    }
    println!("  backend    : {} ({} ms in the Build: {})", made.engine.name(), made.phases.iter().map(|(_, ms)| ms).sum::<u128>(), made.phases.iter().map(|(n, ms)| format!("{n} {ms} ms")).collect::<Vec<_>>().join(", "));
    println!("  total      : {:.1} s", packaged.seconds);
    for n in &packaged.notes {
        println!("  note       : {n}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

// ───────────────────────── spec 115: a package for another system ─────────────────────────

use cobolt_compiler::backend_runners::{Arch, Fetch, Os, RunnerManifest, System};
use cobolt_project_tools::web::package::package_web_with;

const VERSION: &str = "0.0.0-spec115";

/// A system that is not this machine's, so the package for it is made the way a package for another system is made.
fn other_system() -> System {
    let linux_x86 = System { os: Os::Linux, arch: Arch::X86_64 };
    if System::host() == Some(linux_x86) {
        System { os: Os::Linux, arch: Arch::Aarch64 }
    } else {
        linux_x86
    }
}

fn runner_bytes(system: System) -> Vec<u8> {
    let mut bytes = vec![0x7f, b'E', b'L', b'F'];
    bytes.extend(format!("stand-in runner of {system} ").bytes().cycle().take(6000));
    bytes
}

fn sha(bytes: &[u8]) -> String {
    cobolt_web_bundle::hash::sha256_hex(bytes)
}

/// A folder `dir/<system>/` holding a stand-in runner (any bytes that begin with the ELF magic are a format the join accepts)
/// and its bill of materials, and the list that names their SHA-256, as the installer's `runners/manifest.txt` does.
fn stand_in(dir: &Path, system: System) -> RunnerManifest {
    let folder = dir.join(system.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    let runner = runner_bytes(system);
    let sbom = serde_json::to_vec_pretty(&serde_json::json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "components": [
            {"type": "file", "name": "prc-backend-runner", "hashes": [{"alg": "SHA-256", "content": sha(&runner)}]},
            {"type": "library", "name": "wasmtime", "version": "48.0.11", "licenses": [{"license": {"name": "Apache-2.0"}}]},
        ]
    }))
    .unwrap();
    std::fs::write(folder.join(system.runner_name()), &runner).unwrap();
    std::fs::write(folder.join("prc-backend-runner.sbom.json"), &sbom).unwrap();
    RunnerManifest::parse(&format!("{}  {system}/{}\n{}  {system}/prc-backend-runner.sbom.json\n", sha(&runner), system.runner_name(), sha(&sbom)))
}

/// A download that is not allowed to happen, or that fails the way an offline machine does.
struct Offline;

impl Fetch for Offline {
    fn get(&self, url: &str, _to: &Path) -> Result<(), String> {
        Err(format!("curl: could not reach {url} (the test is offline)"))
    }
}

fn options_for(system: System, root: &Path, runner_dir: Option<PathBuf>) -> PackageOptions {
    PackageOptions { lang: "en".into(), system: Some(system), runner_dir, fetch_runner: false, version: VERSION.into(), cache_root: Some(root.join("cache")), to: None }
}

/// What the cache of the runner holds, for the check that a refused runner left nothing in it.
fn cache_files(root: &Path) -> Vec<String> {
    fn walk(at: &Path, out: &mut Vec<String>) {
        if let Ok(read) = std::fs::read_dir(at) {
            for e in read.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("cache"), &mut out);
    out.sort();
    out
}

#[test]
fn a_runner_nobody_verified_is_refused_at_the_first_step_and_nothing_is_written() {
    link();
    let began = Instant::now();
    let system = other_system();
    let mut rows: Vec<(String, f64)> = Vec::new();
    let (root, manifest) = project("target-refuse", ADDRESS, true);
    let out = root.join("out");

    let good_dir = root.join("runners");
    let list = stand_in(&good_dir, system);
    let original = runner_bytes(system);
    let (runner_file, expected) = (good_dir.join(system.to_string()).join(system.runner_name()), sha(&original));

    // A byte of the runner changed after the list was made (AC6): refused, naming the hash expected and the one found.
    let tampered = {
        let mut bytes = original.clone();
        bytes[100] ^= 1;
        bytes
    };
    let tampered_dir = root.join("tampered");
    let _ = stand_in(&tampered_dir, system);
    std::fs::write(tampered_dir.join(system.to_string()).join(system.runner_name()), &tampered).unwrap();
    let empty_dir = root.join("empty");
    std::fs::create_dir_all(&empty_dir).unwrap();

    type Case<'a> = (&'a str, PackageOptions, RunnerManifest, Vec<String>, bool);
    let cases: Vec<Case> = vec![
        ("an installation that carries no list of runners", options_for(system, &root, Some(good_dir.clone())), RunnerManifest::default(), vec!["no runner is offered for".into(), "no list of runners".into()], false),
        ("a list that names no runner for the system", options_for(system, &root, Some(good_dir.clone())), RunnerManifest::parse(&format!("{expected}  macos-x86_64/prc-backend-runner\n")), vec!["does not name one".into()], false),
        ("a runner of which one byte changed", options_for(system, &root, Some(tampered_dir.clone())), list.clone(), vec![format!("expected SHA-256 {expected}"), format!("found {}", sha(&tampered)), "nothing was written".into()], false),
        ("a folder that holds no runner of the system", options_for(system, &root, Some(empty_dir.clone())), list.clone(), vec!["is not on this machine".into(), "--runner-dir".into(), "--fetch-runner".into(), expected.clone()], false),
        ("no folder, no cache, and no permission to download", options_for(system, &root, None), list.clone(), vec!["is not on this machine".into(), "--fetch-runner".into()], false),
        ("a download that fails", PackageOptions { fetch_runner: true, ..options_for(system, &root, None) }, list.clone(), vec!["could not be downloaded from https://github.com/".into(), "--runner-dir".into()], true),
        ("a program that does not know its release", PackageOptions { version: String::new(), ..options_for(system, &root, Some(good_dir.clone())) }, list.clone(), vec!["release this program belongs to is not known".into()], true),
    ];
    for (what, options, runners, expect, is_failure) in &cases {
        let t = Instant::now();
        let mut steps = Vec::new();
        let e = package_web_with(&manifest, &out, options, runners, &Offline, &mut |s| steps.push(s)).expect_err(what);
        let text = e.to_string();
        for want in expect {
            assert!(text.contains(want.as_str()), "{what}: the message names {want:?}: {text}");
        }
        assert_eq!(matches!(e, PackageError::Failed(_)), *is_failure, "{what}: {e:?}");
        assert_eq!(steps, [Step::Check], "{what}: a runner that cannot be trusted stops before the page is built");
        assert!(!out.exists(), "{what}: the chosen folder is not even made");
        assert!(!root.join("PowerOficina").join("dist").exists(), "{what}: nothing was built");
        assert!(!cache_files(&root).iter().any(|f| f.ends_with(".part") || f == &system.runner_name()), "{what}: the cache holds no runner nobody verified: {:?}", cache_files(&root));
        rows.push((what.to_string(), t.elapsed().as_secs_f64() * 1000.0));
    }
    assert_eq!(std::fs::read(&runner_file).unwrap(), original, "the developer's own folder is read, never changed");

    // The settings are refused for another system exactly as for this one (AC7): a Backend that anyone may call.
    let t = Instant::now();
    let (open_root, open_manifest) = project("target-open", ADDRESS, false);
    let e = package_web_with(&open_manifest, &open_root.join("out"), &options_for(system, &open_root, Some(good_dir.clone())), &list, &Offline, &mut |_| {}).expect_err("no [auth]");
    assert!(matches!(&e, PackageError::Refused(why) if why.contains("[auth]")), "{e}");
    rows.push(("a Backend that anyone may call is refused as before".into(), t.elapsed().as_secs_f64() * 1000.0));
    let _ = std::fs::remove_dir_all(&open_root);
    let _ = std::fs::remove_dir_all(&root);

    println!("\n== Spec 115 T9: a package for {system} is refused before anything is built, when it cannot be trusted ==");
    for (what, ms) in &rows {
        println!("  ok   {what:<70} {ms:>8.1} ms");
    }
    println!("  {} cases, {} passed, 0 failed, {:.1} ms", rows.len(), rows.len(), began.elapsed().as_secs_f64() * 1000.0);
}

#[test]
#[ignore = "builds the page and the Backend (cargo and the SDK) and starts this machine's runner (PRC_BACKEND_RUNNER); takes minutes"]
fn a_package_for_another_system_carries_that_systems_backend() {
    link();
    let own = std::env::var_os(cobolt_compiler::backend_module::BACKEND_RUNNER_ENV).expect("PRC_BACKEND_RUNNER names this machine's Backend runner: the twin that Prove starts");
    assert!(Path::new(&own).is_file(), "{own:?} is a file");
    let system = other_system();
    let (root, manifest) = project("target-real", ADDRESS, true);
    let project_dir = root.join("PowerOficina");
    let runners = root.join("runners");
    let list = stand_in(&runners, system);
    let options = options_for(system, &root, Some(runners.clone()));
    let out = root.join("out");
    let bin_before = std::fs::read_dir(project_dir.join("bin")).map(|r| r.count()).unwrap_or(0);
    let started = Instant::now();
    let mut steps = Vec::new();
    let packaged = package_web_with(&manifest, &out, &options, &list, &Offline, &mut |s| steps.push(s)).unwrap_or_else(|e| panic!("the package was not made: {e}"));
    assert_eq!(steps, [Step::Check, Step::Page, Step::Backend, Step::Prove, Step::Zip, Step::Script, Step::Done]);
    assert_eq!(std::fs::read_dir(project_dir.join("bin")).map(|r| r.count()).unwrap_or(0), bin_before, "the Backend of another system is not installed in the project's own bin/ (Run and Preview start that one)");

    // AC1: two files, the Backend of that system, the script of that system.
    let mut names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["PowerOficina.project-install.sh".to_string(), "PowerOficina.project.zip".to_string()], "exactly two files, the script of Linux whatever this machine is");
    assert_eq!(packaged.system, Some(system));
    assert!(!packaged.executable_run, "the executable of another system was not run here");
    let mut z = zip::ZipArchive::new(std::fs::File::open(&packaged.zip).unwrap()).unwrap();
    let listing: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().into_owned()).collect();
    let exe_name = listing.iter().find(|n| n.starts_with("bin/") && n.ends_with("-backend")).unwrap_or_else(|| panic!("{listing:?} holds the Backend")).clone();
    assert!(!exe_name.ends_with(".exe"), "{exe_name}: no .exe for Linux");
    let mut exe = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name(&exe_name).unwrap(), &mut exe).unwrap();
    assert!(exe.starts_with(&runner_bytes(system)), "the file begins with the runner of {system}, whole");
    assert_eq!(z.by_name(&exe_name).unwrap().unix_mode(), Some(0o100755));
    let payload = cobolt_program_package::locate(&exe).expect("the file holds the application's payload");
    assert!(cobolt_program_package::decode(payload).is_ok(), "and the payload decodes");
    let mut sbom = String::new();
    std::io::Read::read_to_string(&mut z.by_name("bin/sbom.cdx.json").unwrap(), &mut sbom).unwrap();
    assert!(sbom.contains("wasmtime"), "the bill of materials lists the libraries of that runner's own list");
    assert!(sbom.contains(&sha(&exe)), "and the hash of the executable shipped");
    let script = std::fs::read_to_string(&packaged.script).unwrap();
    assert!(script.contains("OS=linux") && script.contains("systemd"), "the script is the one of Linux");
    assert!(script.contains(&packaged.sha256), "and checks the zip it was made with");

    // AC2: what runs and nothing of the source.
    for bad in [".cbl", ".cob", ".cfrm", ".wcfrm", ".mcfrm", ".cidx", ".rs"] {
        assert!(!listing.iter().any(|n| n.ends_with(bad)), "{bad} is not in the zip: {listing:?}");
    }
    assert!(!listing.iter().any(|n| n.starts_with("src/") || n.starts_with("COPYBOOKS/")), "{listing:?}");

    // The module is the one this machine's own Build makes.
    let host = cobolt_compiler::backend_build::build_backend(&project_dir, &cobolt_compiler::backend_build::BackendBuildOptions::default()).expect("this machine's own Build");
    let module = host.module_sha256.expect("the module path");
    assert!(sbom.contains(&module), "the module in the package is the module this machine's Build makes");

    // AC7: what was proven and what was not.
    let note = packaged.notes.iter().find(|n| n.contains("Not run on this machine")).unwrap_or_else(|| panic!("{:?}", packaged.notes));
    assert!(note.contains("Proven on this machine") && note.contains(&system.to_string()), "{note}");
    assert!(packaged.notes.iter().any(|n| n.contains("no machine code is made")), "{:?}", packaged.notes);

    println!("\n== Spec 115 T9: PowerOficina packaged for {system} on this machine ==");
    println!("  files      : {names:?}");
    println!("  zip        : {} bytes, {} entries, sha256 {}...", packaged.zip_bytes, packaged.files_in_zip, &packaged.sha256[..12]);
    println!("  backend    : {exe_name}, {} bytes, runner {} bytes + payload {} bytes, mode 0755, module sha256 {}...", exe.len(), runner_bytes(system).len(), payload.len(), &module[..12]);
    for (step, secs) in &packaged.timings {
        println!("  step {:<8}: {:>7.1} s", step.key(), secs);
    }
    println!("  total      : {:.1} s ({:.1} s measured by the test)", packaged.seconds, started.elapsed().as_secs_f64());
    for n in &packaged.notes {
        println!("  note       : {n}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "builds the page and compiles the Backend's module; takes minutes"]
fn a_backend_that_needs_cargo_is_not_packaged_for_another_system() {
    link();
    let system = other_system();
    let (root, manifest) = project("target-cargo", ADDRESS, false);
    let project_dir = root.join("PowerOficina");
    let toml = project_dir.join("backend").join("backend.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[identity]\nname = \"oficina\"\n");
    std::fs::write(&toml, text).unwrap();
    let runners = root.join("runners");
    let list = stand_in(&runners, system);
    let before = std::fs::read_dir(project_dir.join("bin")).map(|r| r.count()).unwrap_or(0);
    let out = root.join("out");
    let mut steps = Vec::new();
    let e = package_web_with(&manifest, &out, &options_for(system, &root, Some(runners)), &list, &Offline, &mut |s| steps.push(s)).expect_err("a Backend that needs Cargo");
    let text = e.to_string();
    assert!(matches!(e, PackageError::Refused(_)), "{text}");
    assert!(text.contains(&system.to_string()) && text.contains("packaged on the system it will run on") && text.contains("identity"), "{text}");
    assert_eq!(steps, [Step::Check, Step::Page, Step::Backend], "refused where the Build says so");
    assert!(!out.exists(), "the chosen folder was not made");
    assert_eq!(std::fs::read_dir(project_dir.join("bin")).map(|r| r.count()).unwrap_or(0), before, "the project's own bin/ is as it was");
    println!("\n== Spec 115 T9 (AC5): a Backend with an [identity] section is refused for {system}, at the Backend step, nothing written ==\n  {text}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Spec 115 T14 (D5, R8): the window of Package Project asks before a download, and only when one would happen: the
/// package is for another system, the project has a Backend, and no runner is in the folder named or in the cache.
/// A runner that is here but cannot be trusted, no list to check one against, and a project with no Backend to join
/// it to are not "to download": the package itself answers them, in words, so the question is never asked for them.
#[test]
fn the_download_is_asked_for_only_when_one_would_happen() {
    use cobolt_project_tools::web::package::needs_runner_download_with;
    let began = Instant::now();
    let system = other_system();
    let (root, manifest) = project("ask-fetch", ADDRESS, true);
    let list = stand_in(&root.join("runners"), system);
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();

    // The runner as a release attachment lands in the cache the first time: the same folder the download writes.
    let cached_root = root.join("cached");
    let cache_list = stand_in(&cached_root.join("cache").join("runners").join(VERSION), system);
    assert_eq!(cache_list.expected(system, cobolt_compiler::backend_runners::RunnerFile::Runner), list.expected(system, cobolt_compiler::backend_runners::RunnerFile::Runner));

    let tampered = root.join("tampered");
    let _ = stand_in(&tampered, system);
    let mut bytes = runner_bytes(system);
    bytes[100] ^= 1;
    std::fs::write(tampered.join(system.to_string()).join(system.runner_name()), &bytes).unwrap();

    let no_backend = project("ask-fetch-none", ADDRESS, true);
    std::fs::remove_file(no_backend.1.parent().unwrap().join("backend").join("exports.toml")).unwrap();

    let host = System::host().expect("a system the product is built for");
    let here = |dir: Option<PathBuf>| options_for(system, &root, dir);
    let cases: Vec<(&str, bool, bool)> = vec![
        ("another system, a Backend, a folder with no runner in it", needs_runner_download_with(&manifest, &here(Some(empty.clone())), &list), true),
        ("another system, a Backend, no folder and an empty cache", needs_runner_download_with(&manifest, &here(None), &list), true),
        ("another system, a Backend, the runner in the folder named", needs_runner_download_with(&manifest, &here(Some(root.join("runners"))), &list), false),
        ("another system, a Backend, the runner already in the cache", needs_runner_download_with(&manifest, &options_for(system, &cached_root, None), &list), false),
        ("a runner that is here but one byte changed", needs_runner_download_with(&manifest, &here(Some(tampered.clone())), &list), false),
        ("an installation with no list of runners", needs_runner_download_with(&manifest, &here(Some(empty.clone())), &RunnerManifest::default()), false),
        ("a project with no Backend to join the runner to", needs_runner_download_with(&no_backend.1, &here(Some(empty.clone())), &list), false),
        ("this computer's own system", needs_runner_download_with(&manifest, &options_for(host, &root, Some(empty.clone())), &list), false),
        ("no system chosen", needs_runner_download_with(&manifest, &PackageOptions { system: None, ..here(Some(empty.clone())) }, &list), false),
        ("a program that does not know its release", needs_runner_download_with(&manifest, &PackageOptions { version: String::new(), ..here(Some(empty.clone())) }, &list), false),
    ];
    println!("\n== Spec 115 T14 (D5): the question before a download ==");
    for (what, got, want) in &cases {
        println!("  {}   {what:<62} asks: {got}", if got == want { "ok  " } else { "FAIL" });
    }
    println!("  {} cases, {} passed, {:.1} ms", cases.len(), cases.iter().filter(|(_, g, w)| g == w).count(), began.elapsed().as_secs_f64() * 1000.0);
    for (what, got, want) in &cases {
        assert_eq!(got, want, "{what}");
    }
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(no_backend.0);
}

// ───────────────────────── spec 118: the package of every system ─────────────────────────

use cobolt_project_tools::web::package::{all_systems_dir, package_web_all_with};
use cobolt_web_bundle::install::{Missing, TargetOs};

/// What a folder holds, sorted, recursively: the check that a refused package left the last one exactly as it was.
fn tree(at: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, at: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        if let Ok(read) = std::fs::read_dir(at) {
            for e in read.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push((p.strip_prefix(base).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(at, at, &mut out);
    out.sort();
    out
}

/// AC7/AC8: a setting the package cannot install is refused at the first step; the last `dist/backend` is untouched and no
/// stage is left behind.
#[test]
fn a_refused_package_of_every_system_leaves_the_last_one_as_it_was() {
    link();
    let began = Instant::now();
    let (root, manifest) = project("all-refuse", ADDRESS, false);
    let project_dir = root.join("PowerOficina");
    let last = all_systems_dir(&project_dir);
    std::fs::create_dir_all(last.join("macos-aarch64")).unwrap();
    std::fs::write(last.join("README.txt"), "the last package").unwrap();
    std::fs::write(last.join("macos-aarch64").join("x.zip"), [1u8, 2, 3]).unwrap();
    let before = tree(&last);
    let mut steps = Vec::new();
    let e = package_web_all_with(&manifest, &en(), &RunnerManifest::default(), &Offline, &mut |f, s| steps.push((f.map(str::to_owned), s)))
        .expect_err("a Backend that anyone may call is refused");
    assert!(matches!(&e, PackageError::Refused(why) if why.contains("[auth]")), "{e}");
    assert_eq!(steps, [(None, Step::Check)], "a refusal stops before the page is built");
    assert_eq!(tree(&last), before, "the last package is exactly as it was");
    let dist = project_dir.join("dist");
    assert!(!dist.join(".backend.part").exists() && !dist.join(".backend.previous").exists(), "no stage is left behind");
    assert!(!dist.join("web").exists(), "nothing was built");
    let _ = std::fs::remove_dir_all(&root);
    println!("package_web_all: refused at Check, the last package kept; {} ms", began.elapsed().as_millis());
}

/// Spec 122: a package folder that holds other files is refused at Check, before the page is built, and its files are kept;
/// so is a relative folder or one whose parent does not exist.
#[test]
fn a_package_folder_holding_other_files_is_refused_before_anything_is_built() {
    link();
    let began = Instant::now();
    let (root, manifest) = project("all-to-refused", ADDRESS, true);
    let theirs = root.join("Desktop");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("notes.txt"), "mine").unwrap();
    let before = tree(&theirs);
    let mut cases = 0;
    for (to, want) in [
        (theirs.clone(), "already holds files that are not a package"),
        (PathBuf::from("relative/pkg"), "absolute path"),
        (root.join("no-such-folder").join("pkg"), "does not exist"),
        (theirs.join("notes.txt"), "is a file"),
    ] {
        let mut steps = Vec::new();
        let options = PackageOptions { to: Some(to.clone()), ..en() };
        let e = package_web_all_with(&manifest, &options, &RunnerManifest::default(), &Offline, &mut |f, s| steps.push((f.map(str::to_owned), s)))
            .expect_err("refused");
        assert!(matches!(&e, PackageError::Refused(why) if why.contains(want)), "{}: {e}", to.display());
        assert_eq!(steps, [(None, Step::Check)], "{}: refused before the page is built", to.display());
        cases += 1;
    }
    assert_eq!(tree(&theirs), before, "the folder's files are exactly as they were");
    assert!(!root.join("PowerOficina").join("dist").join("web").exists(), "nothing was built");
    let _ = std::fs::remove_dir_all(&root);
    println!("package folder: {cases} refusals at Check, the other files kept; {} ms", began.elapsed().as_millis());
}

/// Spec 122 on a project with no Backend: the package goes to the folder named, a new one; it carries the marker, and the
/// next package replaces it there.
#[test]
#[ignore = "builds the page twice; takes a minute or two"]
fn a_package_goes_to_the_folder_named_and_the_next_one_replaces_it() {
    link();
    let (root, manifest) = project("all-to", ADDRESS, true);
    std::fs::remove_file(manifest.parent().unwrap().join("backend").join("exports.toml")).unwrap();
    let to = root.join("Packages").join("PowerOficina 1.0");
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let options = PackageOptions { to: Some(to.clone()), ..en() };
    let started = Instant::now();
    let first = package_web_all_with(&manifest, &options, &RunnerManifest::default(), &Offline, &mut |_, _| {}).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(first.dir, to);
    assert!(to.join(".prc-package").is_file() && to.join("README.txt").is_file() && to.join("linux").is_dir(), "the package is in the folder named");
    assert!(first.systems.iter().all(|s| s.packaged.zip.starts_with(&to)), "the paths are the folder's");
    assert!(!all_systems_dir(&root.join("PowerOficina")).exists(), "nothing went to dist/backend");
    std::fs::write(to.join("linux").join("stale.txt"), "from the first package").unwrap();
    let second = package_web_all_with(&manifest, &options, &RunnerManifest::default(), &Offline, &mut |_, _| {}).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(second.dir, to);
    assert!(!to.join("linux").join("stale.txt").exists(), "the earlier package was replaced");
    let parent: Vec<String> = std::fs::read_dir(to.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(parent, ["PowerOficina 1.0"], "no stage or previous folder is left beside it");
    println!("package folder: made in a new folder, then replaced, in {:.1} s", started.elapsed().as_secs_f64());
    let _ = std::fs::remove_dir_all(&root);
}

/// AC1–AC3, AC8 on PowerOficina: this machine's system with its launcher, a system the list names whose runner cannot be had
/// left out with its reason, the other operating systems named in the README, and the last package replaced.
#[test]
#[ignore = "builds the page and the Backend (cargo and the SDK); takes minutes"]
fn a_real_package_of_every_system_goes_to_dist_backend() {
    link();
    let (root, manifest) = project("all-real", ADDRESS, true);
    let project_dir = root.join("PowerOficina");
    let last = all_systems_dir(&project_dir);
    std::fs::create_dir_all(last.join("old-system")).unwrap();
    std::fs::write(last.join("old-system").join("stale.txt"), "from the last package").unwrap();
    let other = other_system();
    // The list names the other system's runner, but there is none here and the download fails: it is left out, with the reason.
    let list = stand_in(&root.join("elsewhere"), other);
    let options = PackageOptions { lang: "en".into(), version: VERSION.into(), cache_root: Some(root.join("cache")), ..Default::default() };
    let started = Instant::now();
    let mut steps: Vec<(Option<String>, Step)> = Vec::new();
    let all = package_web_all_with(&manifest, &options, &list, &Offline, &mut |f, s| steps.push((f.map(str::to_owned), s)))
        .unwrap_or_else(|e| panic!("the package was not made: {e}"));

    let host = System::host().unwrap().to_string();
    assert_eq!(all.dir, last);
    assert_eq!(steps[..2], [(None, Step::Check), (None, Step::Page)], "the page is built once");
    assert_eq!(all.systems.len(), 1, "{:?}", all.systems.iter().map(|s| &s.folder).collect::<Vec<_>>());
    let own = &all.systems[0];
    assert_eq!(own.folder, host);
    assert!(all.missing.iter().any(|m| matches!(m, Missing::Failed { system, why } if *system == other.to_string() && why.contains("could not be downloaded"))), "{:?}", all.missing);
    assert!(all.missing.iter().any(|m| matches!(m, Missing::OnlyOn { os: TargetOs::Windows, .. })), "{:?}", all.missing);

    let mut names: Vec<String> = std::fs::read_dir(&last).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, [".prc-package".to_string(), "README.txt".to_string(), host.clone()], "the last package was replaced, the failed system left no folder");
    let mut inside: Vec<String> = std::fs::read_dir(last.join(&host)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    inside.sort();
    let stem = "PowerOficina.project";
    let mut want = vec![format!("{stem}.zip"), format!("{stem}-install.{}", if cfg!(windows) { "ps1" } else { "sh" })];
    if cfg!(target_os = "macos") {
        want.push(format!("{stem}-install.command"));
    } else if cfg!(windows) {
        want.push(format!("{stem}-install.cmd"));
    }
    want.sort();
    assert_eq!(inside, want);
    assert_eq!(own.launcher.is_some(), !cfg!(target_os = "linux"));
    assert!(own.packaged.zip.starts_with(&last) && own.packaged.script.starts_with(&last), "the paths are the folder's, not the stage's");
    let dist = project_dir.join("dist");
    assert!(!dist.join(".backend.part").exists() && !dist.join(".backend.previous").exists());

    let readme = std::fs::read_to_string(&all.readme).unwrap();
    for want in [host.as_str(), other.to_string().as_str(), "windows"] {
        assert!(readme.to_lowercase().contains(&want.to_lowercase()), "the README names {want}:\n{readme}");
    }
    assert!(readme.contains("\r\n"), "the README reads on Windows too");
    assert!(!readme.to_lowercase().contains("cobolt"), "no internal name in a README a customer reads");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(l) = &own.launcher {
            assert_eq!(std::fs::metadata(l).unwrap().permissions().mode() & 0o111, 0o111, "the launcher can be double-clicked");
        }
    }
    println!("package_web_all (PowerOficina): {:?} in {:.1} s", names, started.elapsed().as_secs_f64());
    for m in &all.missing {
        println!("  missing: {m:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// AC3: a project with no Backend gets one folder per operating system, each with the same zip and its own installer;
/// `windows/` has the `.ps1` and the `.cmd`, `macos/` the `.command`, and nothing is left out.
#[test]
#[ignore = "builds the page; takes a minute"]
fn a_project_with_no_backend_gets_one_folder_per_operating_system() {
    link();
    let (root, manifest) = project("all-nobackend", ADDRESS, true);
    std::fs::remove_file(manifest.parent().unwrap().join("backend").join("exports.toml")).unwrap();
    let started = Instant::now();
    let all = package_web_all_with(&manifest, &en(), &RunnerManifest::default(), &Offline, &mut |_, _| {}).unwrap_or_else(|e| panic!("the package was not made: {e}"));
    assert!(!all.has_backend);
    assert!(all.missing.is_empty(), "{:?}", all.missing);
    let folders: Vec<&str> = all.systems.iter().map(|s| s.folder.as_str()).collect();
    assert_eq!(folders, ["linux", "macos", "windows"]);
    let stem = "PowerOficina.project";
    let list = |f: &str| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(all.dir.join(f)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    assert_eq!(list("linux"), [format!("{stem}-install.sh"), format!("{stem}.zip")]);
    assert_eq!(list("macos"), [format!("{stem}-install.command"), format!("{stem}-install.sh"), format!("{stem}.zip")]);
    assert_eq!(list("windows"), [format!("{stem}-install.cmd"), format!("{stem}-install.ps1"), format!("{stem}.zip")]);
    let shas: Vec<&str> = all.systems.iter().map(|s| s.packaged.sha256.as_str()).collect();
    assert!(shas.windows(2).all(|w| w[0] == w[1]), "the same zip for every operating system: {shas:?}");
    let cmd = std::fs::read(all.dir.join("windows").join(format!("{stem}-install.cmd"))).unwrap();
    assert!(cmd.windows(2).any(|w| w == b"\r\n") && cmd.is_ascii(), "the .cmd is ASCII with CRLF");
    let readme = std::fs::read_to_string(&all.readme).unwrap();
    for f in ["linux/", "macos/", "windows/"] {
        assert!(readme.contains(f), "the README names {f}:\n{readme}");
    }
    println!("package_web_all (no Backend): {folders:?} in {:.1} s", started.elapsed().as_secs_f64());
    let _ = std::fs::remove_dir_all(&root);
}

/// Spec 117 M15: the package of a Desktop project (a copy of `examples/PowerInsights`) is its Backend alone. The zip has the
/// Backend, its data and one small page; no insight's page. The production settings let the application in without an
/// `Origin`, and the installer and the README speak of the application and of the address it calls.
#[test]
#[ignore = "builds the Backend (cargo and the SDK); takes minutes"]
fn a_desktop_projects_package_is_its_backend_alone() {
    use cobolt_project_tools::web::package::{package_web_all_with, Serves};
    link();
    let root = std::env::temp_dir().join(format!("prc-spec117-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("PowerInsights");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(source.join("PowerInsights.project.toml"), dir.join("PowerInsights.project.toml")).unwrap();
    for folder in ["backend", "data", "indexed", "insights", "COPYBOOKS"] {
        copy_tree(&source.join(folder), &dir.join(folder));
    }
    let toml = dir.join("backend").join("backend.toml");
    std::fs::write(&toml, std::fs::read_to_string(&toml).unwrap() + AUTH).unwrap();
    let options = PackageOptions { lang: "en".into(), version: "0".into(), cache_root: Some(root.join("cache")), ..Default::default() };
    let started = Instant::now();
    let mut steps = Vec::new();
    let list = stand_in(&root.join("elsewhere"), other_system());
    let all = package_web_all_with(&dir.join("PowerInsights.project.toml"), &options, &list, &Offline, &mut |_, s| steps.push(s)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((all.serves, all.has_backend, all.wss), (Serves::Desktop, true, true));
    assert!(!steps.contains(&Step::Page), "there is no page to build: {steps:?}");
    assert!(!dir.join("dist").join("web").exists());

    let packaged = &all.systems[0].packaged;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&packaged.zip).unwrap()).unwrap();
    let names: Vec<String> = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned()).collect();
    assert_eq!(names.iter().filter(|n| n.starts_with("web/")).collect::<Vec<_>>(), ["web/index.html"]);
    assert!(names.iter().any(|n| n.starts_with("bin/powerinsights-backend")) && names.iter().any(|n| n == "data/ledger.db"), "{names:?}");
    let mut config = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("backend.toml").unwrap(), &mut config).unwrap();
    assert!(config.contains("allow_missing_origin = true") && !config.contains("prc-server.invalid"), "{config}");
    let script = std::fs::read_to_string(&packaged.script).unwrap();
    assert!(script.contains("desktop") && script.contains("wss://"), "the installer knows who calls the Backend");
    let readme = std::fs::read_to_string(&all.readme).unwrap();
    assert!(readme.contains("COBOLT_BACKEND_URL=wss://NAME/ws") && !readme.contains("in a browser"), "{readme}");
    println!("package of a Desktop project's Backend: {} files in {:.1} s", packaged.files_in_zip, started.elapsed().as_secs_f64());
    let _ = std::fs::remove_dir_all(&root);
}

/// Spec 127 AC1, AC3: a Mobile project's package has its Backend and no `web/`; the installer proposes the server the
/// application calls; and the packaged Backend, started here with its own settings, admits an application on an iPhone and
/// on Android and refuses a page of another site.
#[test]
#[ignore = "builds the Backend (cargo and the SDK) and starts it; takes minutes"]
fn a_mobile_projects_package_is_its_backend_and_admits_the_application() {
    use cobolt_project_tools::web::package::{package_web_all_with, Serves};
    use std::io::{Read, Write};
    link();
    let root = std::env::temp_dir().join(format!("prc-spec127-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("PowerMobileHello");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerMobileHello");
    copy_tree(&source.join("backend"), &dir.join("backend"));
    copy_tree(&source.join("mobileforms"), &dir.join("mobileforms"));
    let manifest = dir.join("PowerMobileHello.project.toml");
    let text = std::fs::read_to_string(source.join("PowerMobileHello.project.toml")).unwrap();
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with("backend_url")).flat_map(|l| if l == "[mobile]" { vec![l, "backend_url = \"wss://app.example.com/ws\""] } else { vec![l] }).collect();
    let text = lines.join("\n") + "\n";
    let text = if text.contains("backend_url") { text } else { text + "\n[mobile]\nbackend_url = \"wss://app.example.com/ws\"\n" };
    std::fs::write(&manifest, text).unwrap();
    let toml = dir.join("backend").join("backend.toml");
    std::fs::write(&toml, std::fs::read_to_string(&toml).unwrap() + AUTH).unwrap();

    let options = PackageOptions { lang: "en".into(), version: "0".into(), cache_root: Some(root.join("cache")), ..Default::default() };
    let list = stand_in(&root.join("elsewhere"), other_system());
    let mut steps = Vec::new();
    let all = package_web_all_with(&manifest, &options, &list, &Offline, &mut |_, s| steps.push(s)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((all.serves, all.has_backend, all.wss), (Serves::Mobile, true, true));
    assert!(!steps.contains(&Step::Page), "there is no page to build: {steps:?}");
    let packaged = &all.systems[0].packaged;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&packaged.zip).unwrap()).unwrap();
    let names: Vec<String> = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned()).collect();
    println!("the mobile package's zip: {names:?}");
    assert!(!names.iter().any(|n| n.starts_with("web/") || n.ends_with(".html") || n.ends_with(".mcfrm")), "{names:?}");
    let exe = names.iter().find(|n| n.starts_with("bin/") && n.contains("-backend")).expect("the Backend").clone();
    let script = std::fs::read_to_string(&packaged.script).unwrap();
    assert!(script.contains("app.example.com") && script.contains("location / { return 404; }") && !script.contains("@WEB_ROOT@\";"), "the installer proposes the application's server and writes no site");
    assert!(std::process::Command::new("bash").arg("-n").arg(&packaged.script).status().unwrap().success());

    // The packaged files, laid out as the installer does, on a port of this test's own.
    let run = root.join("run");
    zip.extract(&run).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let config = std::fs::read_to_string(run.join("backend.toml")).unwrap();
    assert!(config.contains("127.0.0.1:8443"), "{config}");
    std::fs::write(run.join("backend.toml"), config.replace("127.0.0.1:8443", &format!("127.0.0.1:{port}"))).unwrap();
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _server = Stop(std::process::Command::new(run.join(&exe)).arg("--config").arg(run.join("backend.toml")).current_dir(&run).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap());
    let ask = |request: String| -> Option<String> {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        s.write_all(request.as_bytes()).ok()?;
        let mut buf = [0u8; 512];
        let n = s.read(&mut buf).ok()?;
        Some(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned())
    };
    let health = || ask("GET /health HTTP/1.1\r\nHost: app.example.com\r\nConnection: close\r\n\r\n".into());
    let started = Instant::now();
    while !health().is_some_and(|l| l.contains(" 200")) {
        assert!(started.elapsed().as_secs() < 60, "the packaged Backend did not answer /health");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for (origin, admitted) in [("tauri://localhost", true), ("http://tauri.localhost", true), ("https://tauri.localhost", true), ("https://evil.test", false), ("https://app.example.com", false)] {
        let line = ask(format!("GET /ws HTTP/1.1\r\nHost: app.example.com\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")).unwrap_or_default();
        println!("{origin}: {line}");
        assert_eq!(line.contains(" 101"), admitted, "{origin}: {line}");
        assert_eq!(line.contains(" 403"), !admitted, "{origin}: {line}");
    }
    drop(_server);
    let _ = std::fs::remove_dir_all(&root);
}
