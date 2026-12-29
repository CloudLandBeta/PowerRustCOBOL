// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Package Project for a Web project (spec 118), and Package the Backend for a Desktop or Mobile one (spec 117 M15): `cobolt_project_tools::web::package::package_web_all` on a background
//! thread, into `<project>/dist/backend`, its steps and its result handed to the frame as messages, and the words the
//! Output panel says about them in the developer's language. The work is the tools' (the same function `rcrun package`
//! and the MCP tool call); this file knows only threads and text.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use cobolt_project_tools::web::package::{package_destination, package_web_all, Missing, PackageError, PackageOptions, PackagedAll, Serves, Step, TargetOs};

use crate::i18n::Tr;

/// What the thread sends to the frame.
pub enum Msg {
    /// A step began: for the system folder named, or (`None`) a step done once for every system.
    Step(Option<String>, Step),
    /// The package was made, or why not. Always the last message.
    Finished(Result<PackagedAll, PackageError>),
}

/// What a `package_project` call may say about a Web package (spec 118 R12): `runner_dir`, an existing absolute folder that
/// holds Backend runners of other systems. `target` and `fetch_runner` of spec 115 are refused naming spec 118: the systems
/// are every one this computer can make, and a runner that is not here is downloaded and verified without being asked.
///
/// `installs`: the call makes an install package — a Web project's, or with `backend` a Desktop or Mobile project's.
pub fn runner_dir_from_tool_args(args: &serde_json::Value, installs: bool) -> Result<Option<PathBuf>, String> {
    for gone in ["target", "fetch_runner"] {
        if args.get(gone).is_some_and(|v| !v.is_null()) {
            return Err(format!(
                "`{gone}` is no longer an argument (spec 118): a Web project is packaged for every system this computer can make, into <project>/dist/backend, and a runner that is not here is downloaded and verified"
            ));
        }
    }
    let Some(d) = args.get("runner_dir").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !installs {
        return Err("`runner_dir` is for an install package (a Web project, a Mobile one with a Backend or, with `backend`, a Desktop one): its Backend is joined to the runner of each system".to_owned());
    }
    let p = PathBuf::from(d);
    if !p.is_absolute() || !p.is_dir() {
        return Err(format!("'{d}' is not an existing absolute folder"));
    }
    Ok(Some(p))
}

/// Why no phone could call the Backend its application was built with, in the IDE's language (spec 127 R6).
pub fn address_line(problem: &cobolt_project_tools::web::package::AddressProblem) -> String {
    use crate::ui_text::{ide, idef};
    use cobolt_project_tools::web::package::AddressProblem as P;
    let why = match problem {
        P::Missing => ide("The application has no Backend address, and it carries the address of the server it calls.").to_owned(),
        P::NotSecure(url) => idef("The Backend address {} does not begin with wss://. A phone calls an installed Backend over an encrypted connection only.", &[url]),
        P::Private(host) => idef("The Backend address names {}, which is this computer or a private network: a phone outside it cannot reach it.", &[host]),
        P::Host(url) => idef("The Backend address {} does not name its server by a name or an IPv4 address.", &[url]),
        P::Path(url) => idef("The Backend address {} does not end with /ws, where the installed Backend answers.", &[url]),
    };
    format!("{why} {}", ide("Set it in Project Settings, for example wss://app.example.com/ws, then build the application and package again."))
}

/// A package being made.
pub struct Run {
    rx: Receiver<Msg>,
    /// The package folder: `<project>/dist/backend`, or the one the developer chose (spec 122).
    pub dir: PathBuf,
    over: bool,
}

impl Run {
    /// Start packaging the project at `manifest` for every system into `to` (`None`: `<project>/dist/backend`); `lang` is
    /// the language code of the installers and the README, `runner_dir` a folder of runners of other systems the developer
    /// named.
    pub fn start(manifest: PathBuf, lang: &'static str, runner_dir: Option<PathBuf>, to: Option<PathBuf>, ctx: egui::Context) -> Run {
        let dir = package_destination(manifest.parent().unwrap_or(Path::new(".")), to.as_deref());
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new().name("package-web".into()).spawn({
            let tx = tx.clone();
            let ctx = ctx.clone();
            move || {
                let progress = tx.clone();
                let repaint = ctx.clone();
                let options = PackageOptions {
                    lang: lang.to_string(),
                    system: None,
                    runner_dir,
                    fetch_runner: true,
                    version: crate::version::VERSION.to_string(),
                    cache_root: None,
                    to,
                };
                let result = package_web_all(&manifest, &options, &mut |folder, step| {
                    let _ = progress.send(Msg::Step(folder.map(str::to_owned), step));
                    repaint.request_repaint();
                });
                let _ = tx.send(Msg::Finished(result));
                ctx.request_repaint();
            }
        });
        if let Err(e) = spawned {
            let _ = tx.send(Msg::Finished(Err(PackageError::Failed(format!("cannot start the packaging thread: {e}")))));
        }
        Run { rx, dir, over: false }
    }

    /// Everything that arrived since the last frame. A thread that ended without saying how (it panicked) is a failure.
    pub fn drain(&mut self) -> Vec<Msg> {
        let mut got = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(msg) => {
                    if matches!(msg, Msg::Finished(_)) {
                        self.over = true;
                    }
                    got.push(msg);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.over {
                        self.over = true;
                        got.push(Msg::Finished(Err(PackageError::Failed("the packaging stopped unexpectedly".into()))));
                    }
                    break;
                }
            }
        }
        got
    }

    /// Has the last message been drained?
    pub fn is_over(&self) -> bool {
        self.over
    }
}

fn fill(template: &str, pairs: &[(&str, String)]) -> String {
    pairs.iter().fold(template.to_owned(), |t, (k, v)| t.replace(&format!("{{{k}}}"), v))
}

/// The line that says the packaging begins, and where it goes.
pub fn started_line(tr: &Tr, name: &str, dir: &Path, serves: Serves) -> String {
    fill(if serves.is_app() { tr.webpack_started_app } else { tr.webpack_started }, &[("name", name.to_owned()), ("dir", dir.display().to_string())])
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn os_word(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Linux => "Linux",
        TargetOs::MacOs => "Mac",
        TargetOs::Windows => "Windows",
    }
}

/// The Output panel's lines for one message, in the developer's language. What a refusal or a failure says (it names a
/// setting of the project, a file or a tool) stays as the tools wrote it, English like every report of the tools.
pub fn lines(tr: &Tr, msg: &Msg) -> Vec<String> {
    match msg {
        Msg::Step(folder, step) => {
            let text = match step {
                Step::Check => tr.webpack_step_check,
                Step::Page => tr.webpack_step_page,
                Step::Backend => tr.webpack_step_backend,
                Step::Prove => tr.webpack_step_prove,
                Step::Zip => tr.webpack_step_zip,
                Step::Script => tr.webpack_step_script,
                // The last step has no line of its own: the result says it.
                Step::Done => return Vec::new(),
            };
            vec![match folder {
                Some(f) => format!("{f} · {text}"),
                None => text.to_owned(),
            }]
        }
        Msg::Finished(Err(PackageError::Refused(why))) => vec![fill(tr.webpack_refused, &[("why", why.clone())])],
        Msg::Finished(Err(PackageError::Failed(why))) => vec![fill(tr.webpack_failed, &[("why", why.clone())])],
        Msg::Finished(Ok(all)) => {
            let mut out = vec![fill(tr.webpack_done, &[("dir", all.dir.display().to_string()), ("secs", format!("{:.0}", all.seconds))])];
            out.push(tr.webpack_readme.to_owned());
            for s in &all.systems {
                let p = &s.packaged;
                out.push(format!("📁 {}/", s.folder));
                // How the Backend was made (spec 114 R13, R16): the module path says its time, the Cargo path says why. The
                // reasons stay as the Build words them, English like every report of the tools.
                if let Some(made) = &p.backend {
                    match made.engine {
                        cobolt_compiler::backend_module::BackendEngine::Module => {
                            let ms: u128 = made.phases.iter().map(|(_, ms)| ms).sum();
                            out.push(fill(tr.webpack_backend_module, &[("ms", ms.to_string())]));
                        }
                        cobolt_compiler::backend_module::BackendEngine::Cargo => {
                            for why in &made.reasons {
                                out.push(fill(tr.webpack_backend_cargo, &[("why", why.clone())]));
                            }
                        }
                    }
                }
                let kb = p.zip_bytes.div_ceil(1024);
                out.push(fill(tr.webpack_zip_line, &[("file", file_name(&p.zip)), ("kb", kb.to_string()), ("n", p.files_in_zip.to_string())]));
                out.push(format!("   {}", file_name(&p.script)));
                if let Some(l) = &s.launcher {
                    out.push(fill(tr.webpack_launcher, &[("file", file_name(l))]));
                }
                // What Prove did and did not run for another system (spec 115 R6), in the developer's language: the library's
                // English sentence of it is the one left out here.
                let twin = p.system.filter(|_| !p.executable_run && p.has_backend);
                if let Some(system) = twin {
                    out.push(fill(tr.webpack_not_run, &[("system", system.to_string())]));
                }
                out.extend(
                    p.notes
                        .iter()
                        .filter(|n| twin.map_or(true, |s| **n != cobolt_project_tools::web::package::twin_note(s)))
                        .map(|n| format!("   {n}")),
                );
            }
            for m in &all.missing {
                out.push(match m {
                    Missing::OnlyOn { system, os } => fill(tr.webpack_missing_only_on, &[("system", system.clone()), ("os", os_word(*os).to_owned())]),
                    Missing::Failed { system, why } => fill(tr.webpack_missing_failed, &[("system", system.clone()), ("why", why.clone())]),
                });
            }
            out.push(tr.webpack_how.to_owned());
            if all.wss {
                out.push(if all.serves.is_app() { tr.webpack_cert_app } else { tr.webpack_cert }.to_owned());
            }
            if !all.required_secrets.is_empty() {
                out.push(fill(tr.webpack_secrets, &[("names", all.required_secrets.join(", "))]));
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use cobolt_compiler::backend_runners::{Arch, Os, System};
    use cobolt_project_tools::web::package::{Packaged, SystemPackage};

    const LINUX: System = System { os: Os::Linux, arch: Arch::X86_64 };
    const MAC: System = System { os: Os::MacOs, arch: Arch::Aarch64 };

    fn packaged(system: System, stem: &str, ext: &str) -> Packaged {
        Packaged {
            zip: PathBuf::from(format!("/p/dist/backend/{system}/{stem}.zip")),
            script: PathBuf::from(format!("/p/dist/backend/{system}/{stem}-install.{ext}")),
            zip_bytes: 2_500_000,
            sha256: "0".repeat(64),
            files_in_zip: 321,
            has_backend: true,
            serves: Serves::Site,
            system: Some(system),
            executable_run: true,
            wss: false,
            required_secrets: Vec::new(),
            backend: None,
            notes: vec!["a note".into()],
            timings: Vec::new(),
            seconds: 0.0,
        }
    }

    /// This Mac's package, a Linux package made with a runner proven here by its twin, and Windows left out.
    fn all(wss: bool, secrets: &[&str]) -> PackagedAll {
        let mac = SystemPackage {
            folder: MAC.to_string(),
            os: TargetOs::MacOs,
            launcher: Some(PathBuf::from("/p/dist/backend/macos-aarch64/PowerOficina-install.command")),
            packaged: packaged(MAC, "PowerOficina", "sh"),
        };
        let mut linux = packaged(LINUX, "PowerOficina", "sh");
        linux.executable_run = false;
        linux.notes = vec![cobolt_project_tools::web::package::twin_note(LINUX), "another note".into()];
        PackagedAll {
            dir: PathBuf::from("/p/dist/backend"),
            readme: PathBuf::from("/p/dist/backend/README.txt"),
            systems: vec![mac, SystemPackage { folder: LINUX.to_string(), os: TargetOs::Linux, launcher: None, packaged: linux }],
            missing: vec![
                Missing::OnlyOn { system: "windows-x86_64".into(), os: TargetOs::Windows },
                Missing::Failed { system: "linux-aarch64".into(), why: "the runner could not be downloaded".into() },
            ],
            has_backend: true,
            serves: Serves::Site,
            wss,
            required_secrets: secrets.iter().map(|s| (*s).to_owned()).collect(),
            seconds: 183.4,
        }
    }

    /// Spec 118 R1, R4, R12: every language says every step (with its system folder), each folder with its files and its
    /// launcher, each system left out and why, and how to install; nothing is left unfilled.
    #[test]
    fn every_language_says_every_step_every_folder_and_every_system_left_out() {
        let mut said = 0;
        for lang in Language::ALL {
            let tr = lang.tr();
            let start = started_line(&tr, "Power Oficina", Path::new("/p/dist/backend"), Serves::Site);
            assert!(start.contains("Power Oficina") && start.contains("/p/dist/backend") && !start.contains('{'), "{}: {start}", lang.code());
            let mut all_lines = vec![start];
            for step in [Step::Check, Step::Page] {
                all_lines.extend(lines(&tr, &Msg::Step(None, step)));
            }
            for step in [Step::Backend, Step::Prove, Step::Zip, Step::Script] {
                let l = lines(&tr, &Msg::Step(Some("linux-x86_64".into()), step));
                assert!(l[0].starts_with("linux-x86_64 · "), "{}: {l:?}", lang.code());
                all_lines.extend(l);
            }
            assert!(lines(&tr, &Msg::Step(Some("x".into()), Step::Done)).is_empty());
            all_lines.extend(lines(&tr, &Msg::Finished(Ok(all(true, &["CRM_TOKEN", "COOKIE_KEY"])))));
            all_lines.extend(lines(&tr, &Msg::Finished(Err(PackageError::Refused("[server] listen is wrong".into())))));
            all_lines.extend(lines(&tr, &Msg::Finished(Err(PackageError::Failed("the disk is full".into())))));
            for l in &all_lines {
                assert!(!l.is_empty() && !l.contains('{') && !l.contains('}'), "{}: unfilled text in {l:?}", lang.code());
            }
            let text = all_lines.join("\n");
            for must in [
                "/p/dist/backend", "README.txt", "📁 macos-aarch64/", "📁 linux-x86_64/", "PowerOficina.zip", "PowerOficina-install.sh",
                "PowerOficina-install.command", "321", "windows-x86_64", "Windows", "linux-aarch64", "the runner could not be downloaded",
                "CRM_TOKEN, COOKIE_KEY", "wss://", "[server] listen is wrong", "the disk is full", "a note", "another note",
            ] {
                assert!(text.contains(must), "{}: {must} in\n{text}", lang.code());
            }
            // The twin sentence is said in the developer's language, for Linux only, and the library's English one is not.
            assert!(text.contains(&fill(tr.webpack_not_run, &[("system", LINUX.to_string())])), "{}", lang.code());
            assert!(!text.contains(&fill(tr.webpack_not_run, &[("system", MAC.to_string())])), "{}", lang.code());
            assert!(!text.contains(&cobolt_project_tools::web::package::twin_note(LINUX)), "{}", lang.code());
            assert_eq!(text.matches(&fill(tr.webpack_launcher, &[("file", "PowerOficina-install.command".into())])).count(), 1, "{}: one launcher line", lang.code());
            said += all_lines.len();
        }
        // A Desktop or Mobile project's: the Backend is named, and nothing speaks of a page.
        for lang in Language::ALL {
            let tr = lang.tr();
            let start = started_line(&tr, "Power Oficina", Path::new("/p/dist/backend"), Serves::Desktop);
            assert!(start.contains("Power Oficina") && start.contains("/p/dist/backend") && !start.contains('{'), "{}: {start}", lang.code());
            let mut app = all(true, &[]);
            app.serves = Serves::Mobile;
            let text = lines(&tr, &Msg::Finished(Ok(app))).join("\n");
            assert!(text.contains(tr.webpack_cert_app) && !text.contains(tr.webpack_cert), "{}: {text}", lang.code());
        }
        println!("web package (every system): {said} lines across {} languages, none with an unfilled slot", Language::ALL.len());
    }

    /// Spec 114 R13, R16 (T33): each folder says how its Backend was made, in every language.
    #[test]
    fn the_result_says_how_each_backend_was_made_in_every_language() {
        use cobolt_compiler::backend_module::BackendEngine;
        use cobolt_project_tools::web::package::BackendMade;
        let mut checked = 0;
        for lang in Language::ALL {
            let tr = lang.tr();
            let mut a = all(false, &[]);
            a.systems[0].packaged.backend = Some(BackendMade { engine: BackendEngine::Module, reasons: vec![], phases: vec![("check".into(), 7), ("assemble".into(), 4915)] });
            a.systems[1].packaged.backend = Some(BackendMade { engine: BackendEngine::Cargo, reasons: vec!["backend/src/a.cbl line 3 holds an EXEC RUST block".into()], phases: vec![] });
            let said = lines(&tr, &Msg::Finished(Ok(a))).join("\n");
            assert!(said.contains("4922") && said.contains("EXEC RUST") && !said.contains('{'), "{}: {said}", lang.code());
            checked += 1;
        }
        println!("web package engine lines: {checked} languages; PASS");
    }

    #[test]
    fn the_result_says_the_certificate_and_the_secrets_only_when_they_apply() {
        let tr = Language::English.tr();
        let plain = lines(&tr, &Msg::Finished(Ok(all(false, &[])))).join("\n");
        assert!(!plain.contains("wss://") && !plain.contains("secrets"), "{plain}");
        let full = lines(&tr, &Msg::Finished(Ok(all(true, &["K"])))).join("\n");
        assert!(full.contains("wss://") && full.contains("secrets"), "{full}");
    }

    #[test]
    fn a_thread_that_ends_silently_is_a_failure_and_the_run_is_over() {
        let (tx, rx) = channel();
        let mut run = Run { rx, dir: PathBuf::from("/out"), over: false };
        tx.send(Msg::Step(None, Step::Check)).unwrap();
        drop(tx);
        let got = run.drain();
        assert_eq!(got.len(), 2);
        assert!(matches!(&got[1], Msg::Finished(Err(PackageError::Failed(_)))));
        assert!(run.is_over());
        assert!(run.drain().is_empty(), "once over, nothing more is said");
    }

    /// Spec 118 R12 (AC9): `package_project` takes `runner_dir` for a Web project and refuses `target` and `fetch_runner`
    /// naming spec 118, as `rcrun package` refuses `--target` and `--fetch-runner`.
    #[test]
    fn the_arguments_of_package_project_are_runner_dir_only() {
        use serde_json::json;
        let folder = std::env::temp_dir();
        let mut cases = 0;
        assert_eq!(runner_dir_from_tool_args(&json!({}), true), Ok(None));
        assert_eq!(runner_dir_from_tool_args(&json!({ "to": "/somewhere" }), false), Ok(None), "a Desktop zip takes `to` and nothing else");
        assert_eq!(runner_dir_from_tool_args(&json!({ "runner_dir": folder.to_str().unwrap() }), true), Ok(Some(folder.clone())));
        cases += 3;
        for args in [json!({ "target": "linux-x86_64" }), json!({ "fetch_runner": true }), json!({ "fetch_runner": false, "runner_dir": folder.to_str().unwrap() })] {
            for web in [true, false] {
                let why = runner_dir_from_tool_args(&args, web).unwrap_err();
                assert!(why.contains("no longer an argument (spec 118)") && why.contains("dist/backend"), "{why}");
                cases += 1;
            }
        }
        for d in ["runners", "/no/such/folder/118"] {
            assert!(runner_dir_from_tool_args(&json!({ "runner_dir": d }), true).unwrap_err().contains("not an existing absolute folder"));
            cases += 1;
        }
        assert!(runner_dir_from_tool_args(&json!({ "runner_dir": folder.to_str().unwrap() }), false).unwrap_err().contains("is for an install package (a Web project, a Mobile one with a Backend"));
        cases += 1;
        println!("package_project arguments: {cases} cases, {cases} passed, 0 failed");
    }
}
