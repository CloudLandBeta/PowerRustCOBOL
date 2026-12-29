// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 (R12, AC9): `rcrun package` of a Web project makes the install package of every system this computer can make,
//! in `<project>/dist/backend`, through the real binary; `--target` and `--fetch-runner` of spec 115 are refused naming it.
//!
//! The refusals run in every sweep: they stop before anything is built. The real package builds the page and the Backend
//! and starts this machine's own runner, so it is `#[ignore]` like the other real builds:
//! `PRC_BACKEND_RUNNER=<this machine's prc-backend-runner> cargo test -p cobolt-cli --test package_target -- --ignored --nocapture`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use cobolt_compiler::backend_runners::{Arch, Os, System};
use sha2::{Digest, Sha256};

const ADDRESS: &str = "wss://oficina.example.com/ws";
const AUTH: &str = "\n[auth]\nissuer = [\"https://login.example.com\"]\naudiences = [\"api\"]\n";

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A system that is not this machine's.
fn other_system() -> System {
    let linux_x86 = System { os: Os::Linux, arch: Arch::X86_64 };
    if System::host() == Some(linux_x86) {
        System { os: Os::Linux, arch: Arch::Aarch64 }
    } else {
        linux_x86
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A copy of PowerOficina without its built output, with the address and the sign-in the test gives it.
fn project(tag: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("prc-spec115-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerOficina");
    let dir = root.join("PowerOficina");
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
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
    let lines: Vec<String> = text.lines().map(|l| if l.starts_with("backend_url = ") { format!("backend_url = \"{ADDRESS}\"") } else { l.to_string() }).collect();
    std::fs::write(&manifest, lines.join("\n") + "\n").unwrap();
    let toml = dir.join("backend").join("backend.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(AUTH);
    std::fs::write(&toml, text).unwrap();
    (root, manifest)
}

/// The runners' list an installer brings, naming `system` with the hashes of the two files given.
fn list_file(root: &Path, system: System, runner: &[u8], sbom: &[u8]) -> PathBuf {
    let path = root.join("manifest.txt");
    std::fs::write(&path, format!("{}  {system}/{}\n{}  {system}/prc-backend-runner.sbom.json\n", hex(runner), system.runner_name(), hex(sbom))).unwrap();
    path
}

fn rcrun(args: &[&str], envs: &[(&str, &Path)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rcrun"));
    cmd.arg("package").args(args).env_remove("PRC_BACKEND_RUNNER_DIR").env_remove("PRC_RUNNERS_MANIFEST");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("rcrun starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_flags_of_package_are_refused_or_listed_before_anything_is_built() {
    let began = Instant::now();
    let mut rows: Vec<(&str, f64)> = Vec::new();
    let mut case = |what: &'static str, t: Instant| rows.push((what, t.elapsed().as_secs_f64() * 1000.0));
    let (root, manifest) = project("flags");
    let manifest_arg = manifest.to_str().unwrap();
    let dist = manifest.parent().unwrap().join("dist");
    let other = other_system().to_string();

    // The flags of spec 115 are gone: each is refused naming spec 118, before anything is built.
    let t = Instant::now();
    for args in [vec!["--target", other.as_str(), manifest_arg], vec!["--fetch-runner", manifest_arg], vec!["--target", "bogus", manifest_arg]] {
        let out = rcrun(&args, &[]);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(err.contains("is no longer a flag (spec 118)") && err.contains("dist/backend"), "{args:?}: {err}");
    }
    case("--target and --fetch-runner are refused naming spec 118", t);

    // Spec 122: --output names the package folder; a folder that holds other files is refused before anything is built,
    // and its files are left as they were.
    let t = Instant::now();
    let other_files = root.join("out");
    std::fs::create_dir_all(&other_files).unwrap();
    std::fs::write(other_files.join("keep.txt"), "mine").unwrap();
    let out = rcrun(&[manifest_arg, "--output", other_files.to_str().unwrap()], &[]);
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("already holds files that are not a package"), "{err}");
    assert_eq!(std::fs::read_to_string(other_files.join("keep.txt")).unwrap(), "mine", "the folder's files are kept");
    assert_eq!(std::fs::read_dir(&other_files).unwrap().count(), 1, "nothing was written into it");
    assert!(!dist.join("web").exists(), "nothing was built");
    case("--output into a folder of other files is refused before the build; the files are kept", t);

    // A Desktop project has no Backend runner to look for.
    let t = Instant::now();
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerDemo3/PowerDemo3.project.toml");
    let out = rcrun(&["--runner-dir", "/nowhere", desktop.to_str().unwrap()], &[]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("--runner-dir is for a Web project"), "{}", text(&out.stderr));
    case("--runner-dir on a Desktop project is a usage error", t);

    // `--backend` on a project with no Backend says so and writes neither package nor zip (spec 117 M15).
    let t = Instant::now();
    let bare = root.join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    std::fs::copy(&desktop, bare.join("Bare.project.toml")).unwrap();
    let out = rcrun(&["--backend", bare.join("Bare.project.toml").to_str().unwrap()], &[]);
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("this project has no Backend (backend/exports.toml)"), "{err}");
    assert_eq!(std::fs::read_dir(&bare).unwrap().count(), 1, "nothing was written");
    std::fs::write(bare.join("Bare.project.toml"), "not a project").unwrap();
    let out = rcrun(&["--backend", bare.join("Bare.project.toml").to_str().unwrap()], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("rcrun package: --backend: "), "{}", text(&out.stderr));
    assert_eq!(std::fs::read_dir(&bare).unwrap().count(), 1, "nothing was written");
    case("--backend without a Backend, or on a file that is no project, is refused; nothing is written", t);

    // Spec 127: a Mobile project with a Backend is packaged for a server without `--backend`, so an address no phone can
    // reach stops it; with no Backend it is the zip of its sources, as before.
    let t = Instant::now();
    let phone = root.join("phone");
    std::fs::create_dir_all(phone.join("backend")).unwrap();
    let phone_toml = phone.join("Phone.project.toml");
    std::fs::write(&phone_toml, "[project]\nname = \"Phone\"\nversion = \"1.0.0\"\nmain = \"phone.cbl\"\nkind = \"mobile\"\n\n[mobile]\nplatform = \"android\"\ndevice = \"phone\"\nbackend_url = \"wss://192.168.0.10/ws\"\n").unwrap();
    std::fs::write(phone.join("phone.cbl"), "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. PHONE.\n       PROCEDURE DIVISION.\n           GOBACK.\n").unwrap();
    std::fs::write(phone.join("backend").join("exports.toml"), "[contract]\nversion = \"1.0.0\"\n").unwrap();
    for args in [vec![phone_toml.to_str().unwrap()], vec!["--backend", phone_toml.to_str().unwrap()]] {
        let out = rcrun(&args, &[]);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {err}");
        assert!(err.contains("[mobile] backend_url names 192.168.0.10") && err.contains("Project Settings, Backend address"), "{args:?}: {err}");
        assert!(!phone.join("dist").exists() && !phone.join("Phone.zip").exists(), "{args:?}: nothing was written");
    }
    std::fs::remove_dir_all(phone.join("backend")).unwrap();
    let zip = root.join("sources.zip");
    let out = rcrun(&["--output", zip.to_str().unwrap(), phone_toml.to_str().unwrap()], &[]);
    assert!(out.status.success() && zip.is_file(), "{}", text(&out.stderr));
    case("a Mobile project: its Backend's package, refused for an address no phone reaches; without a Backend, its sources", t);

    // A setting the package cannot install stops at the first step and says the last package is as it was.
    let t = Instant::now();
    // A Backend that anyone may call (no [auth]) is refused; the project's address is no longer read (spec 119).
    let toml = manifest.parent().unwrap().join("backend").join("backend.toml");
    let without = std::fs::read_to_string(&toml).unwrap().replace(AUTH, "");
    std::fs::write(&toml, without).unwrap();
    std::fs::create_dir_all(dist.join("backend")).unwrap();
    std::fs::write(dist.join("backend").join("README.txt"), "the last package").unwrap();
    let out = rcrun(&[manifest_arg], &[]);
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot be installed as it is"), "{err}");
    assert_eq!(std::fs::read_to_string(dist.join("backend").join("README.txt")).unwrap(), "the last package");
    assert!(!dist.join("web").exists(), "nothing was built");
    case("a refused project leaves the last dist/backend as it was", t);

    // The help lists --runner-dir and no longer --target.
    let t = Instant::now();
    let help = text(&Command::new(env!("CARGO_BIN_EXE_rcrun")).arg("help").output().unwrap().stdout);
    assert!(help.contains("--runner-dir <folder>") && help.contains("--backend") && help.contains("dist/backend"), "{help}");
    assert!(!help.contains("--target") && !help.contains("--fetch-runner"), "{help}");
    case("the help lists --runner-dir and dist/backend, not --target or --fetch-runner", t);

    let _ = std::fs::remove_dir_all(&root);
    println!("\n== Spec 118: rcrun package flags, refusals and help (other system {other}) ==");
    for (what, ms) in &rows {
        println!("  ok   {what:<96} {ms:>8.1} ms");
    }
    println!("  {} cases, {} passed, 0 failed, {:.1} ms", rows.len(), rows.len(), began.elapsed().as_secs_f64() * 1000.0);
}

#[test]
#[ignore = "builds the page and the Backend and starts this machine's runner (PRC_BACKEND_RUNNER); takes a minute or more"]
fn the_package_of_every_system_through_the_command_line() {
    let own = std::env::var_os("PRC_BACKEND_RUNNER").expect("PRC_BACKEND_RUNNER names this machine's Backend runner: the twin that Prove starts");
    assert!(Path::new(&own).is_file());
    let system = other_system();
    let (root, manifest) = project("real");
    let runners = root.join("runners");
    let folder = runners.join(system.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    let mut runner = vec![0x7f, b'E', b'L', b'F'];
    runner.extend(format!("stand-in runner of {system} ").bytes().cycle().take(6000));
    let sbom = serde_json::to_vec_pretty(&serde_json::json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "components": [{"type": "library", "name": "wasmtime", "version": "48.0.11", "licenses": [{"license": {"name": "Apache-2.0"}}]}]
    }))
    .unwrap();
    std::fs::write(folder.join(system.runner_name()), &runner).unwrap();
    std::fs::write(folder.join("prc-backend-runner.sbom.json"), &sbom).unwrap();
    let list = list_file(&root, system, &runner, &sbom);
    let build = root.join("build");
    let started = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["package", manifest.to_str().unwrap(), "--runner-dir", runners.to_str().unwrap()])
        .env("PRC_RUNNERS_MANIFEST", &list)
        .env("POWERRUSTCOBOL_BUILD_DIR", &build)
        .output()
        .unwrap();
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{stdout}\n{stderr}");
    let host = System::host().unwrap().to_string();
    let dir = manifest.parent().unwrap().join("dist").join("backend");
    assert!(stdout.contains("Package ready in") && stdout.contains(&format!("  {host}/")) && stdout.contains(&format!("  {system}/")), "{stdout}");
    assert!(stdout.contains("not made: windows-x86_64") || cfg!(windows), "the report names the system this computer cannot make: {stdout}");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut want = vec!["README.txt".to_string(), host.clone(), system.to_string()];
    want.sort();
    assert_eq!(names, want);
    let mut inside: Vec<String> = std::fs::read_dir(dir.join(system.to_string())).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    inside.sort();
    assert_eq!(inside, ["PowerOficina.project-install.sh", "PowerOficina.project.zip"], "Linux has no launcher");
    let mut z = zip::ZipArchive::new(std::fs::File::open(dir.join(system.to_string()).join("PowerOficina.project.zip")).unwrap()).unwrap();
    let mut exe = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name("bin/poweroficina-backend").unwrap(), &mut exe).unwrap();
    assert!(exe.starts_with(&runner), "the Backend begins with the runner of {system}, whole");
    let readme = std::fs::read_to_string(dir.join("README.txt")).unwrap();
    assert!(readme.contains(&host) && readme.contains(&system.to_string()), "{readme}");
    println!("\n== Spec 118: rcrun package (PowerOficina), every system ==");
    println!("  exit 0 in {:.1} s; dist/backend holds {names:?}", started.elapsed().as_secs_f64());
    for line in stdout.lines().filter(|l| l.starts_with("  ") && !l.contains('[')) {
        println!("  {}", line.trim_end());
    }
    let _ = std::fs::remove_dir_all(&root);
}
