// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **File ▸ Install on This Computer…** (spec 120): the installer's questions in a window.
//!
//! The window installs with the installer the package already carries — the one a person runs from a terminal or with a
//! double-click — so the IDE and the command line install the same way. It reads the installer's facts, fills in what
//! the last install chose (or what the installer would suggest), checks the answers with the installer's own messages,
//! then runs the installer **without questions**, the answers as its parameters, as the administrator: the system's
//! own password window asks (`installer::run::elevated`); the IDE never sees a password. The installer's
//! lines appear in the window as it prints them, and in the Output panel.
//!
//! The state is a plain struct with no painting in it, so each step can be tested; the window never resizes itself.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use cobolt_project_tools::web::package::installer::run::{self, Answers, Field, ScriptFacts};
use cobolt_project_tools::web::package::installer::{msg, Lang};

use crate::i18n::Tr;

/// The window's outer width.
pub const W: f32 = 620.0;

const NGINX_KEY: &str = "install-nginx-folder";
const CERT_KEY: &str = "install-cert";
const KEY_KEY: &str = "install-key";

/// How an installation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The installer ended with 0.
    Installed,
    /// The installer ended with this code; its lines say why, and it put back what it had changed.
    Failed(i32),
    /// The installer never ran: the administrator's password was not given, or the system could not ask for it. The
    /// text is what the system said.
    NotRun(String),
}

/// What the installing thread sends to the window.
pub enum RunMsg {
    Line(String),
    Ended(Outcome),
}

/// Where the window is.
enum Stage {
    /// The project has no install package for this computer yet.
    NoPackage,
    /// The questions.
    Edit,
    /// The installer runs.
    Running(Receiver<RunMsg>),
    /// It ended.
    Done(Outcome),
}

/// What the developer asked the IDE to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Closed the window.
    Close,
    /// Package the project first (no package for this computer yet).
    PackageFirst,
    /// Open the installed site in the browser.
    OpenSite(String),
}

/// The window of Install on This Computer.
pub struct InstallModal {
    project: String,
    /// `<project>/dist/backend`.
    dist: PathBuf,
    /// The installer of this computer's package, and what it says about itself.
    script: Option<(PathBuf, ScriptFacts)>,
    pub answers: Answers,
    remembered: bool,
    secrets_kept: bool,
    lang: Lang,
    problems: Vec<(Field, String)>,
    stage: Stage,
    /// The installer's lines so far.
    pub log: Vec<String>,
}

impl InstallModal {
    /// The window for the project named `project`, whose packages are in `dist` (`<project>/dist/backend`); `system` is
    /// this computer's system folder name (`macos-aarch64`), `lang_code` the IDE's language.
    pub fn new(project: &str, dist: &Path, system: Option<&str>, lang_code: &str) -> Self {
        let lang = Lang::from_code(lang_code);
        let script = run::installer_for_this_computer(dist, system).and_then(|p| run::read_script(&p).ok().map(|f| (p, f)));
        let mut m = InstallModal {
            project: project.to_owned(),
            dist: dist.to_owned(),
            script: None,
            answers: Answers::default(),
            remembered: false,
            secrets_kept: false,
            lang,
            problems: Vec::new(),
            stage: Stage::NoPackage,
            log: Vec::new(),
        };
        if let Some((path, facts)) = script {
            let suggested = run::suggest(&facts);
            m.answers = Answers::from_suggested(&facts, &suggested);
            m.remembered = suggested.remembered;
            m.secrets_kept = facts.has_backend && facts.secrets_kept();
            m.script = Some((path, facts));
            m.stage = Stage::Edit;
        }
        m
    }

    /// The window has an installer to run.
    #[cfg(test)]
    pub fn has_package(&self) -> bool {
        self.script.is_some()
    }

    /// The installer runs: the window cannot be closed.
    pub fn running(&self) -> bool {
        matches!(self.stage, Stage::Running(_))
    }

    /// How it ended, once it has.
    pub fn outcome(&self) -> Option<&Outcome> {
        match &self.stage {
            Stage::Done(o) => Some(o),
            _ => None,
        }
    }

    /// The problems the last *Install* found, each with the installer's own message.
    #[cfg(test)]
    pub fn problems(&self) -> &[(Field, String)] {
        &self.problems
    }

    fn problem(&self, field: Field) -> Option<&str> {
        self.problems.iter().find(|(f, _)| *f == field).map(|(_, m)| m.as_str())
    }

    /// The package is an application's Backend: the server has no site to open.
    fn is_app(&self) -> bool {
        self.script.as_ref().is_some_and(|(_, f)| f.serves.is_app())
    }

    /// The address of the installed site, or the one the application calls.
    pub fn site_url(&self) -> String {
        let wss = self.script.as_ref().is_some_and(|(_, f)| f.wss);
        let host = match self.answers.page_host() {
            "_" | "" => "localhost",
            h => h,
        };
        if self.is_app() {
            return format!("{}://{host}/ws", if wss { "wss" } else { "ws" });
        }
        format!("{}://{host}/", if wss { "https" } else { "http" })
    }

    /// Check the answers; with none wrong, start the installer on a thread. `prompt` is the sentence the system's password
    /// window shows. Answers whether it started.
    pub fn install(&mut self, prompt: &str, ctx: &egui::Context) -> bool {
        let Some((script, facts)) = self.script.clone() else { return false };
        if self.running() {
            return false;
        }
        self.problems = run::check(&facts, &self.answers, self.secrets_kept, self.lang);
        if !self.problems.is_empty() {
            return false;
        }
        let (tx, rx) = channel();
        let answers = self.answers.clone();
        let prompt = prompt.to_owned();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new().name("install-here".into()).spawn({
            let tx = tx.clone();
            move || {
                let outcome = run_installer(&script, &facts, &answers, &prompt, &mut |line| {
                    let _ = tx.send(RunMsg::Line(line));
                    repaint.request_repaint();
                });
                let _ = tx.send(RunMsg::Ended(outcome));
                repaint.request_repaint();
            }
        });
        if let Err(e) = spawned {
            let _ = tx.send(RunMsg::Ended(Outcome::NotRun(format!("cannot start the installing thread: {e}"))));
        }
        self.log.clear();
        self.stage = Stage::Running(rx);
        true
    }

    /// What the installer said since the last frame: the lines, for the Output panel too. A thread that ended without
    /// saying how is a failure.
    pub fn poll(&mut self) -> Vec<String> {
        let Stage::Running(rx) = &self.stage else { return Vec::new() };
        let mut new = Vec::new();
        let mut ended = None;
        loop {
            match rx.try_recv() {
                Ok(RunMsg::Line(l)) => new.push(l),
                Ok(RunMsg::Ended(o)) => {
                    ended = Some(o);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ended = Some(Outcome::NotRun("the installing thread stopped unexpectedly".into()));
                    break;
                }
            }
        }
        self.log.extend(new.iter().cloned());
        if let Some(o) = ended {
            self.stage = Stage::Done(o);
        }
        new
    }

    /// The sentence that says how it ended, in the developer's language.
    pub fn outcome_line(&self, tr: &Tr) -> Option<String> {
        Some(match self.outcome()? {
            Outcome::Installed => if self.is_app() { tr.inst_done_app } else { tr.inst_done }.replace("{name}", &self.project).replace("{url}", &self.site_url()),
            Outcome::Failed(code) => tr.inst_failed.replace("{code}", &code.to_string()),
            Outcome::NotRun(why) => tr.inst_not_run.replace("{why}", why),
        })
    }

    /// Draw the window; answers what the developer asked, once.
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> Option<Answer> {
        for (key, field) in [(NGINX_KEY, 0), (CERT_KEY, 1), (KEY_KEY, 2)] {
            if let Some(Some(p)) = crate::file_dialog::take(key) {
                let v = p.display().to_string();
                match field {
                    0 => self.answers.nginx = v,
                    1 => self.answers.cert = v,
                    _ => self.answers.key = v,
                }
            }
        }
        let mut open = true;
        let mut answer = None;
        let running = self.running();
        let title = tr.inst_title.to_owned();
        crate::panels::fixed_dialog::show(ctx, title, W, &mut open, |ui| {
            let width = ui.available_width();
            ui.add(egui::Label::new(tr.inst_intro.replace("{name}", &self.project)).wrap());
            ui.add_space(6.0);
            let kind = match &self.stage {
                Stage::NoPackage => 0,
                Stage::Edit => 1,
                _ => 2,
            };
            match kind {
                0 => {
                    ui.add(egui::Label::new(tr.inst_no_package.replace("{dir}", &self.dist.display().to_string())).wrap());
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button(tr.inst_package_first).clicked() {
                            answer = Some(Answer::PackageFirst);
                        }
                        if ui.button(tr.btn_cancel).clicked() {
                            answer = Some(Answer::Close);
                        }
                    });
                }
                1 => {
                    answer = self.questions_ui(ui, ctx, tr, width);
                }
                _ => {
                    if running {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add(egui::Label::new(tr.inst_running).wrap());
                        });
                    }
                    egui::ScrollArea::vertical().max_height(260.0).stick_to_bottom(true).show(ui, |ui| {
                        ui.set_width(width);
                        for l in &self.log {
                            ui.add(egui::Label::new(egui::RichText::new(l).monospace()).wrap());
                        }
                    });
                    if let Some(line) = self.outcome_line(tr) {
                        ui.add_space(6.0);
                        let color = if self.outcome() == Some(&Outcome::Installed) { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
                        ui.add(egui::Label::new(egui::RichText::new(line).color(color)).wrap());
                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if self.outcome() == Some(&Outcome::Installed) && !self.is_app() && ui.button(tr.inst_open_site).clicked() {
                                answer = Some(Answer::OpenSite(self.site_url()));
                            }
                            if self.outcome() != Some(&Outcome::Installed) && ui.button(tr.inst_back).clicked() {
                                self.stage = Stage::Edit;
                            }
                            if ui.button(tr.inst_close).clicked() {
                                answer = Some(Answer::Close);
                            }
                        });
                    }
                }
            }
        });
        if !open && !running {
            return Some(Answer::Close);
        }
        answer
    }

    fn questions_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &Tr, width: f32) -> Option<Answer> {
        let Some((script, facts)) = self.script.clone() else { return None };
        let mut answer = None;
        let q = |k: &str| msg(k, self.lang).to_owned();
        ui.add(egui::Label::new(egui::RichText::new(tr.inst_package.replace("{file}", &script.display().to_string())).small()).wrap());
        if self.remembered {
            ui.add(egui::Label::new(egui::RichText::new(tr.inst_update).small()).wrap());
        }
        ui.add_space(6.0);
        let field_w = width - 110.0;
        let error = ui.visuals().error_fg_color;
        let row = |ui: &mut egui::Ui, label: String, value: &mut String, pick: Option<(&str, crate::file_dialog::DialogSpec)>, secret: bool, problem: Option<String>| {
            ui.add(egui::Label::new(label).wrap());
            ui.horizontal(|ui| {
                let w = if pick.is_some() { field_w } else { width };
                ui.add(egui::TextEdit::singleline(value).password(secret).desired_width(w));
                if let Some((key, spec)) = pick {
                    if ui.button(tr.inst_choose).clicked() {
                        crate::file_dialog::begin(ctx, key, spec);
                    }
                }
            });
            if let Some(p) = problem {
                ui.add(egui::Label::new(egui::RichText::new(p).color(error).small()).wrap());
            }
            ui.add_space(4.0);
        };
        let p_nginx = self.problem(Field::Nginx).map(str::to_owned);
        let p_dir = self.problem(Field::InstallDir).map(str::to_owned);
        let p_name = self.problem(Field::ServerName).map(str::to_owned);
        let p_cert = self.problem(Field::Cert).map(str::to_owned);
        let p_key = self.problem(Field::Key).map(str::to_owned);
        row(ui, q("q_nginx"), &mut self.answers.nginx, Some((NGINX_KEY, crate::file_dialog::DialogSpec::folder())), false, p_nginx);
        row(ui, q("q_install"), &mut self.answers.install_dir, None, false, p_dir);
        let was = self.answers.server_name.clone();
        let label = q(if facts.serves.is_app() { "q_server_app" } else { "q_server" });
        row(ui, label, &mut self.answers.server_name, None, false, p_name.clone());
        if self.answers.server_name != was {
            self.answers.other_server = false;
        }
        // A phone's application calls the server it was built with (spec 127 R5): another name needs a yes.
        if facts.is_another_server(&self.answers.server_name) {
            if p_name.is_none() {
                let text = run::other_server_warning(&facts, &self.answers.server_name, self.lang);
                ui.add(egui::Label::new(egui::RichText::new(text).color(ui.visuals().warn_fg_color).small()).wrap());
            }
            ui.checkbox(&mut self.answers.other_server, crate::ui_text::ide("Install with this name anyway"));
            ui.add_space(4.0);
        }
        if facts.wss {
            let pem = || crate::file_dialog::DialogSpec::open().filter("PEM", &["pem", "crt", "cer", "key"]);
            row(ui, q("q_cert"), &mut self.answers.cert, Some((CERT_KEY, pem())), false, p_cert);
            row(ui, q("q_key"), &mut self.answers.key, Some((KEY_KEY, pem())), false, p_key);
        }
        if facts.has_backend && !self.answers.secrets.is_empty() {
            if self.secrets_kept {
                ui.add(egui::Label::new(egui::RichText::new(format!("{} {}", q("q_kept"), tr.inst_secrets_optional)).small()).wrap());
            }
            let problems: Vec<Option<String>> = (0..self.answers.secrets.len()).map(|i| self.problem(Field::Secret(i)).map(str::to_owned)).collect();
            for (i, (name, value)) in self.answers.secrets.iter_mut().enumerate() {
                let label = q("q_secret").replacen("{}", name, 1);
                row(ui, label, value, None, true, problems[i].clone());
            }
        }
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(tr.inst_admin_note).small()).wrap());
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(tr.inst_install).clicked() {
                let prompt = tr.inst_prompt.replace("{name}", &self.project);
                self.install(&prompt, ctx);
            }
            if ui.button(tr.btn_cancel).clicked() {
                answer = Some(Answer::Close);
            }
        });
        answer
    }
}

/// Make a folder only this user can read, for the secrets and the installer's log.
fn private_dir() -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("prc-install-{}-{nanos}", std::process::id()));
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(&dir)?;
    Ok(dir)
}

/// Write the secrets where only this user can read them.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

/// Run the installer as the administrator with these answers, saying each line it prints. The secrets go through a file
/// only this user (and the administrator) can read, removed when the installer ends.
pub fn run_installer(script: &Path, facts: &ScriptFacts, answers: &Answers, prompt: &str, say: &mut dyn FnMut(String)) -> Outcome {
    let dir = match private_dir() {
        Ok(d) => d,
        Err(e) => return Outcome::NotRun(format!("cannot make a temporary folder: {e}")),
    };
    let env_file = dir.join("backend.env");
    let env = match answers.env_file_text() {
        Some(text) => match write_private(&env_file, &text) {
            Ok(()) => Some(env_file.as_path()),
            Err(e) => return Outcome::NotRun(format!("cannot write the secrets file: {e}")),
        },
        None => None,
    };
    let log = dir.join("install.log");
    let exit = dir.join("install.exit");
    let args = run::arguments(facts, answers, env);
    let mut cmd = run::elevated(facts.os, script, &args, &log, &exit, prompt);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let outcome = match cmd.spawn() {
        Err(e) => Outcome::NotRun(format!("{}: {e}", cmd.get_program().to_string_lossy())),
        Ok(mut child) => {
            let mut offset = 0;
            loop {
                let (lines, next) = run::read_new_lines(&log, offset);
                offset = next;
                lines.into_iter().for_each(&mut *say);
                match child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(150)),
                }
            }
            let (lines, _) = run::read_new_lines(&log, offset);
            lines.into_iter().for_each(&mut *say);
            let out = child.wait_with_output().ok();
            match std::fs::read_to_string(&exit).ok().and_then(|s| s.trim().parse::<i32>().ok()) {
                Some(0) => Outcome::Installed,
                Some(code) => Outcome::Failed(code),
                None => {
                    let why = out.map(|o| String::from_utf8_lossy(&o.stderr).trim().to_owned()).unwrap_or_default();
                    Outcome::NotRun(why)
                }
            }
        }
    };
    let _ = std::fs::remove_file(&env_file);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    /// A package folder with a real installer of this computer's system, written by the bundle's own code.
    fn package(dist: &Path, backend: bool, serves: cobolt_project_tools::web::package::Serves) -> PathBuf {
        use cobolt_project_tools::web::package::installer::{BackendFacts, Install, TargetOs};
        let headers = Vec::new();
        let i = Install {
            project: "Power Oficina",
            stem: "PowerOficina".into(),
            slug: "prc-test-120-oficina".into(),
            os: TargetOs::host(),
            lang: Lang::En,
            zip_sha256: "0".repeat(64),
            headers: &headers,
            backend: backend.then(|| BackendFacts { exe: "b".into(), addr: "127.0.0.1:50529".into(), port: 50529, required_secrets: vec!["DB_PASS".into()], has_kb: false, identity: false }),
            server_name: if backend { String::new() } else { "_".into() },
            wss: backend,
            insights: false,
            serves,
        };
        let dir = dist.join("sys-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(i.script_name());
        std::fs::write(&p, i.script()).unwrap();
        p
    }

    /// Spec 120 R1, R3, R4: with no package the window offers to make one; with one it fills in the installer's
    /// suggestions, refuses wrong answers with the installer's messages in the IDE's language, and does not start.
    #[test]
    fn the_window_fills_in_the_installers_suggestions_and_refuses_what_it_would_refuse() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = InstallModal::new("Power Oficina", tmp.path(), Some("sys-test"), "en");
        assert!(!empty.has_package(), "no package: the window says so and offers Package Project");

        package(tmp.path(), true, Default::default());
        let mut m = InstallModal::new("Power Oficina", tmp.path(), Some("sys-test"), "pt");
        assert!(m.has_package());
        assert!(m.answers.install_dir.ends_with("prc-test-120-oficina"), "{}", m.answers.install_dir);
        assert!(!m.answers.server_name.is_empty(), "this computer's name is suggested");
        assert_eq!(m.answers.secrets, vec![("DB_PASS".to_owned(), String::new())]);
        m.answers.nginx = "/no/such/nginx".into();
        m.answers.server_name = "_".into();
        let ctx = egui::Context::default();
        assert!(!m.install("prompt", &ctx), "wrong answers: nothing starts");
        assert!(!m.running());
        let fields: Vec<Field> = m.problems().iter().map(|(f, _)| *f).collect();
        for f in [Field::Nginx, Field::ServerName, Field::Cert, Field::Key, Field::Secret(0)] {
            assert!(fields.contains(&f), "{f:?} in {fields:?}");
        }
        assert!(m.problems().iter().any(|(_, t)| t.contains("primeiro nome")), "the installer's words, in Portuguese: {:?}", m.problems());
        m.answers.server_name = "MacBook-Pro.local".into();
        assert_eq!(m.site_url(), "https://MacBook-Pro.local/");
    }

    /// A Desktop or Mobile project's package (spec 117 M15): the end gives the address the application calls, in every
    /// language, and there is no site to open.
    #[test]
    fn an_applications_backend_ends_with_the_address_the_application_calls() {
        use cobolt_project_tools::web::package::Serves;
        for serves in [Serves::Desktop, Serves::Mobile] {
            let tmp = tempfile::tempdir().unwrap();
            package(tmp.path(), true, serves);
            let mut m = InstallModal::new("Power Oficina", tmp.path(), Some("sys-test"), "en");
            m.answers.server_name = "data.example.com".into();
            assert!(m.is_app());
            assert_eq!(m.site_url(), "wss://data.example.com/ws");
            m.stage = Stage::Done(Outcome::Installed);
            for lang in Language::ALL {
                let line = m.outcome_line(&lang.tr()).unwrap();
                assert!(line.contains("Power Oficina") && line.contains("wss://data.example.com/ws") && !line.contains('{'), "{}: {line}", lang.code());
            }
        }
    }

    /// Spec 120 R6, R7: a run says each line the installer prints and how it ended: 0 is installed, another code a
    /// failure, no exit code at all (the password was not given) "not run" with what the system said.
    #[test]
    fn a_run_says_every_line_and_how_it_ended_in_every_language() {
        let mut m = InstallModal::new("Power Oficina", Path::new("/nowhere"), None, "en");
        let (tx, rx) = channel();
        m.stage = Stage::Running(rx);
        tx.send(RunMsg::Line("==> Checking the system".into())).unwrap();
        tx.send(RunMsg::Line("==> Reloading nginx".into())).unwrap();
        assert_eq!(m.poll().len(), 2);
        assert!(m.running());
        tx.send(RunMsg::Ended(Outcome::Installed)).unwrap();
        m.poll();
        assert_eq!(m.outcome(), Some(&Outcome::Installed));
        assert_eq!(m.log.len(), 2);
        let mut said = 0;
        for lang in Language::ALL {
            let tr = lang.tr();
            for o in [Outcome::Installed, Outcome::Failed(4), Outcome::NotRun("User canceled. (-128)".into())] {
                m.stage = Stage::Done(o.clone());
                let line = m.outcome_line(&tr).unwrap();
                assert!(!line.contains('{') && !line.contains('}'), "{}: {line}", lang.code());
                match o {
                    Outcome::Installed => assert!(line.contains("Power Oficina") && line.contains("http://localhost/"), "{}: {line}", lang.code()),
                    Outcome::Failed(_) => assert!(line.contains('4'), "{}: {line}", lang.code()),
                    Outcome::NotRun(_) => assert!(line.contains("-128"), "{}: {line}", lang.code()),
                }
                said += 1;
            }
            for s in [tr.inst_title, tr.inst_intro, tr.inst_no_package, tr.inst_package_first, tr.inst_package, tr.inst_update, tr.inst_choose, tr.inst_install, tr.inst_running, tr.inst_open_site, tr.inst_back, tr.inst_close, tr.inst_admin_note, tr.inst_prompt, tr.inst_secrets_optional, tr.menu_install_here] {
                assert!(!s.trim().is_empty(), "{}: an empty string", lang.code());
            }
        }
        let (tx, rx) = channel::<RunMsg>();
        m.stage = Stage::Running(rx);
        drop(tx);
        m.poll();
        assert!(matches!(m.outcome(), Some(Outcome::NotRun(_))), "a thread that ends silently is a failure");
        println!("install window: {said} outcome lines in {} languages, none unfilled", Language::ALL.len());
    }

    /// Spec 120 R6: the installing thread really runs the installer of a package (a stand-in for the system's password
    /// window: the elevated command is the same shell line, run without elevation), passes the secrets through a file
    /// only this user reads, says each line and ends with the installer's code. Only where `/bin/sh` exists.
    #[cfg(unix)]
    #[test]
    fn the_installing_thread_runs_the_installer_and_removes_the_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        let script = tmp.path().join("X-install.sh");
        let seen = tmp.path().join("seen");
        std::fs::write(
            &script,
            format!("echo '==> one'\nprev=''\nfor a; do if [ \"$prev\" = --env-file ]; then cat \"$a\" > '{s}'; ls -l \"$a\" | cut -c1-10 >> '{s}'; fi; prev=$a; done\necho '==> two'\nexit 5\n", s = seen.display()),
        )
        .unwrap();
        let facts = ScriptFacts {
            os: cobolt_project_tools::web::package::installer::TargetOs::Linux,
            project: "X".into(),
            slug: "x".into(),
            has_backend: true,
            wss: false,
            required: vec!["DB_PASS".into()],
            install_default: "/opt/x".into(),
            server_default: String::new(),
            serves: Default::default(),
        };
        let answers = Answers { nginx: "/etc/nginx".into(), install_dir: "/opt/x".into(), server_name: "h".into(), secrets: vec![("DB_PASS".into(), "s3cret".into())], ..Answers::default() };
        // The same line the elevated command runs, without the elevation.
        let dir = private_dir().unwrap();
        let env = dir.join("backend.env");
        write_private(&env, &answers.env_file_text().unwrap()).unwrap();
        let log = dir.join("install.log");
        let exit = dir.join("install.exit");
        let line = run::shell_line(&script, &run::arguments(&facts, &answers, Some(&env)), &log, &exit);
        assert!(std::process::Command::new("/bin/sh").arg("-c").arg(&line).status().unwrap().success());
        let (lines, _) = run::read_new_lines(&log, 0);
        assert_eq!(lines, ["==> one", "==> two"]);
        assert_eq!(std::fs::read_to_string(&exit).unwrap().trim(), "5");
        let got = std::fs::read_to_string(&seen).unwrap();
        assert!(got.starts_with("DB_PASS=s3cret\n-rw-------"), "the secrets, readable by this user only: {got}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
