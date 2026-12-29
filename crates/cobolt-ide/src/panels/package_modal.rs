// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **File ▸ Package Project…** on a Web project (spec 122), and **Package the Backend…** on a Desktop or Mobile one
//! (spec 117 M15): a window that asks what the package needs, then shows its
//! progress and ends with a link to the folder it wrote.
//!
//! It asks the folder the package goes into (`<project>/dist/backend` the first time, the last answer after), a folder of
//! Backend runners of other systems (optional) and the language the installer and the README speak. **Package** checks the
//! answers with the rules the packaging itself applies (`check_destination`) and starts the same packaging `rcrun package`
//! and the `package_project` tool start; the IDE's packaging thread is not this window's, so closing the window while it
//! works leaves it working, and the Output panel says each step as before. The window is a plain struct with no painting in
//! its state, so each step can be tested; it never resizes itself.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cobolt_project_tools::web::package::{AddressProblem, check_destination, package_destination, Serves, Step};

use crate::i18n::{Language, Tr};
use crate::web_package::Msg;

/// The window's outer width.
pub const W: f32 = 640.0;

const TO_KEY: &str = "package-folder";
const RUNNERS_KEY: &str = "package-runners";

/// What the developer answered, kept for the next package of the same project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub to: String,
    pub runner_dir: String,
    pub lang: Language,
}

/// What the IDE is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Package into `to`, with these runners, in this language.
    Start { to: PathBuf, runner_dir: Option<PathBuf>, lang: &'static str },
    /// Open the package folder in the system's file manager.
    OpenFolder(PathBuf),
    /// Open Install on This Computer over this package folder.
    Install(PathBuf),
    /// The window was closed (the packaging, when it runs, goes on).
    Close,
}

/// One line of the progress: what it says, and whether its step is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressLine {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Edit,
    Running { started: Instant },
    /// It ended: the package folder when it was made, and the lines of the result.
    Done { dir: Option<PathBuf>, result: Vec<String> },
}

/// The window of Package Project for a Web project.
pub struct PackageModal {
    project: String,
    /// A Web project, or an application whose Backend alone is packaged.
    serves: Serves,
    project_dir: PathBuf,
    pub choice: Choice,
    problem_to: Option<String>,
    problem_runners: Option<String>,
    /// A Mobile application calls an address no phone would reach (spec 127 R6): nothing is packaged until it changes.
    problem_address: Option<AddressProblem>,
    stage: Stage,
    pub progress: Vec<ProgressLine>,
    /// Spec 123: the window **How to get a certificate…** opens, while it is open.
    pub cert: Option<crate::panels::cert_help::CertHelp>,
}

impl PackageModal {
    /// The window for the project named `project` in `project_dir`; `last` is the developer's last answer for this project,
    /// `ide_lang` the IDE's language (the installer's, the first time).
    pub fn new(project: &str, serves: Serves, project_dir: &Path, last: Option<Choice>, ide_lang: Language) -> Self {
        let choice = last.unwrap_or_else(|| Choice { to: package_destination(project_dir, None).display().to_string(), runner_dir: String::new(), lang: ide_lang });
        PackageModal { project: project.to_owned(), serves, project_dir: project_dir.to_owned(), choice, problem_to: None, problem_runners: None, problem_address: None, stage: Stage::Edit, progress: Vec::new(), cert: None }
    }

    /// The window of a Mobile project, with what is wrong with the address its application calls.
    pub fn calling(mut self, problem: Option<AddressProblem>) -> Self {
        self.problem_address = problem;
        self
    }

    /// The packaging this window started runs.
    pub fn running(&self) -> bool {
        matches!(self.stage, Stage::Running { .. })
    }

    /// Check the answers with the packaging's own rules; the [`Answer::Start`] they make, or `None` with each problem shown
    /// under its field.
    pub fn validate(&mut self, tr: &Tr) -> Option<Answer> {
        let to = PathBuf::from(self.choice.to.trim());
        self.problem_to = if self.choice.to.trim().is_empty() { Some(tr.pkg_to_needed.to_owned()) } else { check_destination(&to, &self.project_dir).err() };
        let runners = self.choice.runner_dir.trim();
        self.problem_runners = None;
        let runner_dir = if runners.is_empty() {
            None
        } else {
            let p = PathBuf::from(runners);
            if !p.is_absolute() || !p.is_dir() {
                self.problem_runners = Some(tr.pkg_runners_bad.replace("{dir}", runners));
            }
            Some(p)
        };
        if self.problem_to.is_some() || self.problem_runners.is_some() || self.problem_address.is_some() {
            return None;
        }
        Some(Answer::Start { to, runner_dir, lang: self.choice.lang.code() })
    }

    /// The packaging started: the window shows its progress.
    pub fn started(&mut self) {
        self.progress.clear();
        self.stage = Stage::Running { started: Instant::now() };
    }

    /// The packaging could not start (another build runs): back to the questions, with why.
    pub fn not_started(&mut self, why: String) {
        self.stage = Stage::Edit;
        self.problem_to = Some(why);
    }

    /// What the packaging thread said, as the Output panel says it.
    pub fn on_msg(&mut self, tr: &Tr, msg: &Msg) {
        if !self.running() {
            return;
        }
        match msg {
            Msg::Step(_, Step::Done) => {}
            Msg::Step(..) => {
                for l in &mut self.progress {
                    l.done = true;
                }
                for text in crate::web_package::lines(tr, msg) {
                    self.progress.push(ProgressLine { text, done: false });
                }
            }
            Msg::Finished(result) => {
                let ok = result.is_ok();
                for l in &mut self.progress {
                    l.done = l.done || ok;
                }
                let dir = result.as_ref().ok().map(|all| all.dir.clone());
                self.stage = Stage::Done { dir, result: crate::web_package::lines(tr, msg) };
            }
        }
    }

    /// The package folder, once it was made.
    pub fn made(&self) -> Option<&Path> {
        match &self.stage {
            Stage::Done { dir: Some(d), .. } => Some(d),
            _ => None,
        }
    }

    /// Draw the window; answers what the developer asked, once.
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> Option<Answer> {
        if let Some(Some(p)) = crate::file_dialog::take(TO_KEY) {
            self.choice.to = p.display().to_string();
        }
        if let Some(Some(p)) = crate::file_dialog::take(RUNNERS_KEY) {
            self.choice.runner_dir = p.display().to_string();
        }
        let mut open = true;
        let mut answer = None;
        crate::panels::fixed_dialog::show(ctx, if self.serves.is_app() { tr.pkg_title_app } else { tr.pkg_title }.to_owned(), W, &mut open, |ui| {
            let width = ui.available_width();
            ui.add(egui::Label::new(if self.serves.is_app() { tr.pkg_intro_app } else { tr.pkg_intro }.replace("{name}", &self.project)).wrap());
            ui.add_space(8.0);
            let kind = match &self.stage {
                Stage::Edit => 0,
                Stage::Running { .. } => 1,
                Stage::Done { .. } => 2,
            };
            match kind {
                0 => answer = self.questions_ui(ui, ctx, tr, width),
                1 => {
                    let secs = match &self.stage {
                        Stage::Running { started } => started.elapsed().as_secs(),
                        _ => 0,
                    };
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add(egui::Label::new(tr.pkg_running.replace("{secs}", &secs.to_string())).wrap());
                    });
                    ui.add_space(4.0);
                    self.progress_ui(ui, width, true);
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(egui::RichText::new(tr.pkg_background).small()).wrap());
                    ui.add_space(6.0);
                    ui.separator();
                    if ui.button(tr.inst_close).clicked() {
                        answer = Some(Answer::Close);
                    }
                }
                _ => {
                    self.progress_ui(ui, width, false);
                    let (dir, result) = match &self.stage {
                        Stage::Done { dir, result } => (dir.clone(), result.clone()),
                        _ => (None, Vec::new()),
                    };
                    ui.add_space(6.0);
                    let color = if dir.is_some() { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
                    egui::ScrollArea::vertical().id_salt("package-result").max_height(220.0).show(ui, |ui| {
                        ui.set_width(width);
                        for l in &result {
                            ui.add(egui::Label::new(egui::RichText::new(l).color(color)).wrap());
                        }
                    });
                    if let Some(d) = &dir {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr.pkg_folder_is);
                            if ui.link(d.display().to_string()).on_hover_text(tr.pkg_open_folder).clicked() {
                                answer = Some(Answer::OpenFolder(d.clone()));
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if let Some(d) = &dir {
                            if ui.button(tr.pkg_open_folder).clicked() {
                                answer = Some(Answer::OpenFolder(d.clone()));
                            }
                            if ui.button(tr.menu_install_here).clicked() {
                                answer = Some(Answer::Install(d.clone()));
                            }
                        } else if ui.button(tr.inst_back).clicked() {
                            self.stage = Stage::Edit;
                        }
                        if ui.button(tr.inst_close).clicked() {
                            answer = Some(Answer::Close);
                        }
                        if ui.button(tr.pkg_cert_help).clicked() {
                            self.cert.get_or_insert_with(Default::default);
                        }
                    });
                }
            }
        });
        // Spec 123: the certificate help stands beside the Package window, and closes with it.
        if let Some(help) = &mut self.cert {
            if !help.show(ctx, tr) {
                self.cert = None;
            }
        }
        if !open {
            self.cert = None;
            return Some(Answer::Close);
        }
        if matches!(answer, Some(Answer::Close)) {
            self.cert = None;
        }
        answer
    }

    fn progress_ui(&self, ui: &mut egui::Ui, width: f32, running: bool) {
        egui::ScrollArea::vertical().id_salt("package-progress").max_height(200.0).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(width);
            let n = self.progress.len();
            for (i, l) in self.progress.iter().enumerate() {
                ui.horizontal(|ui| {
                    if l.done {
                        ui.label("✓");
                    } else if running && i + 1 == n {
                        ui.add(egui::Spinner::new().size(12.0));
                    } else {
                        ui.label("✗");
                    }
                    ui.add(egui::Label::new(&l.text).wrap());
                });
            }
        });
    }

    fn questions_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &Tr, width: f32) -> Option<Answer> {
        let mut answer = None;
        let error = ui.visuals().error_fg_color;
        let field_w = width - 110.0;
        let problem = |ui: &mut egui::Ui, p: &Option<String>| {
            if let Some(p) = p {
                ui.add(egui::Label::new(egui::RichText::new(p).color(error).small()).wrap());
            }
        };
        if let Some(p) = &self.problem_address {
            ui.add(egui::Label::new(egui::RichText::new(crate::web_package::address_line(p)).color(error)).wrap());
            ui.add_space(8.0);
        }
        ui.add(egui::Label::new(tr.pkg_to).wrap());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.choice.to).desired_width(field_w));
            if ui.button(tr.inst_choose).clicked() {
                crate::file_dialog::begin(ctx, TO_KEY, crate::file_dialog::DialogSpec::folder());
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(tr.pkg_to_hint).small()).wrap());
        problem(ui, &self.problem_to);
        ui.add_space(6.0);

        ui.add(egui::Label::new(tr.pkg_lang).wrap());
        egui::ComboBox::from_id_salt("package-lang").selected_text(self.choice.lang.native_name()).show_ui(ui, |ui| {
            for l in Language::ALL {
                ui.selectable_value(&mut self.choice.lang, *l, l.native_name());
            }
        });
        ui.add_space(6.0);

        ui.add(egui::Label::new(tr.pkg_runners).wrap());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.choice.runner_dir).desired_width(field_w));
            if ui.button(tr.inst_choose).clicked() {
                crate::file_dialog::begin(ctx, RUNNERS_KEY, crate::file_dialog::DialogSpec::folder());
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(tr.pkg_runners_hint).small()).wrap());
        problem(ui, &self.problem_runners);
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(self.problem_address.is_none(), egui::Button::new(tr.pkg_start)).clicked() {
                answer = self.validate(tr);
            }
            if ui.button(tr.btn_cancel).clicked() {
                answer = Some(Answer::Close);
            }
            if ui.button(tr.pkg_cert_help).clicked() {
                self.cert.get_or_insert_with(Default::default);
            }
        });
        answer
    }
}

/// Open `dir` in the system's file manager (Finder, Explorer, the desktop's).
pub fn open_folder(dir: &Path) {
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    let _ = std::process::Command::new(cmd).arg(dir).spawn();
}

/// The message a packaging thread ends with when it was refused or failed, for a test.
#[cfg(test)]
fn refused(why: &str) -> Msg {
    Msg::Finished(Err(cobolt_project_tools::web::package::PackageError::Refused(why.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project folder of its own for each test (`tag`): tests run at once, and each removes its folder at the end.
    fn project(tag: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("prc-pkgmodal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("Shop");
        std::fs::create_dir_all(dir.join("webforms")).unwrap();
        (root, dir)
    }

    /// Spec 122 R1, R2: the first time the folder is `<project>/dist/backend` in the IDE's language; the last answer after.
    #[test]
    fn the_window_suggests_dist_backend_then_the_last_answer() {
        let (root, dir) = project("suggest");
        let m = PackageModal::new("Shop", Serves::Site, &dir, None, Language::Portuguese);
        assert_eq!(m.choice.to, dir.join("dist").join("backend").display().to_string());
        assert_eq!((m.choice.lang, m.choice.runner_dir.as_str()), (Language::Portuguese, ""));
        let last = Choice { to: root.join("out").display().to_string(), runner_dir: "/r".into(), lang: Language::French };
        let again = PackageModal::new("Shop", Serves::Site, &dir, Some(last.clone()), Language::English);
        assert_eq!(again.choice, last);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Spec 122 R3: each wrong answer is shown under its field and nothing starts; good answers make the start.
    #[test]
    fn wrong_answers_start_nothing_and_good_ones_start_the_package() {
        let (root, dir) = project("answers");
        let tr = Language::English.tr();
        let mut m = PackageModal::new("Shop", Serves::Site, &dir, None, Language::Spanish);
        let mut refused_cases = 0;
        for (to, runners, field) in [
            ("".to_owned(), "".to_owned(), "to"),
            (dir.display().to_string(), "".to_owned(), "to"),
            ("relative/pkg".to_owned(), "".to_owned(), "to"),
            (root.join("ok").display().to_string(), "/no/such/runners/122".to_owned(), "runners"),
        ] {
            m.choice.to = to;
            m.choice.runner_dir = runners;
            assert_eq!(m.validate(&tr), None);
            assert_eq!((m.problem_to.is_some(), m.problem_runners.is_some()), (field == "to", field == "runners"), "{field}");
            assert!(!m.running());
            refused_cases += 1;
        }
        m.choice.to = format!("  {}  ", root.join("ok").display());
        m.choice.runner_dir = root.display().to_string();
        let start = m.validate(&tr).expect("good answers");
        assert_eq!(start, Answer::Start { to: root.join("ok"), runner_dir: Some(root.clone()), lang: "es" });
        assert!(m.problem_to.is_none() && m.problem_runners.is_none());
        println!("package window: {refused_cases} wrong answers refused under their field, 1 start");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Spec 127 R6: the window of a Mobile project whose application calls an address no phone could reach says why, in the
    /// IDE's language, and starts nothing whatever the other answers are; with a good address it starts.
    #[test]
    fn an_address_no_phone_can_reach_starts_nothing() {
        use cobolt_project_tools::web::package::mobile_address;
        let (root, dir) = project("address");
        let tr = Language::English.tr();
        for url in ["", "ws://app.example.com/ws", "wss://192.168.0.10/ws", "wss://a_b.example.com/ws", "wss://app.example.com"] {
            let problem = mobile_address(url).err().expect(url);
            let mut m = PackageModal::new("Shop", Serves::Mobile, &dir, None, Language::English).calling(Some(problem.clone()));
            m.choice.to = root.join("ok").display().to_string();
            assert_eq!(m.validate(&tr), None, "{url}");
            assert!(m.problem_to.is_none() && !m.running(), "{url}: the folder is right");
            let said = crate::web_package::address_line(&problem);
            assert!(!said.contains("{}") && said.contains("wss://app.example.com/ws"), "{said}");
        }
        let mut m = PackageModal::new("Shop", Serves::Mobile, &dir, None, Language::English).calling(mobile_address("wss://app.example.com/ws").err());
        m.choice.to = root.join("ok").display().to_string();
        assert!(m.validate(&tr).is_some());
        for text in [
            "The application has no Backend address, and it carries the address of the server it calls.",
            "The Backend address {} does not begin with wss://. A phone calls an installed Backend over an encrypted connection only.",
            "The Backend address names {}, which is this computer or a private network: a phone outside it cannot reach it.",
            "The Backend address {} does not name its server by a name or an IPv4 address.",
            "The Backend address {} does not end with /ws, where the installed Backend answers.",
            "Set it in Project Settings, for example wss://app.example.com/ws, then build the application and package again.",
            "Install with this name anyway",
        ] {
            assert!(crate::ui_text::has_ide(text), "{text}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Spec 122 R4, R5: the steps appear as they begin, each one before the current ticked; the end gives the folder, or the
    /// refusal and the way back.
    #[test]
    fn the_progress_ticks_each_step_and_the_end_gives_the_folder_or_why() {
        let (root, dir) = project("progress");
        for lang in Language::ALL {
            let tr = lang.tr();
            let mut m = PackageModal::new("Shop", Serves::Site, &dir, None, *lang);
            m.on_msg(&tr, &Msg::Step(None, Step::Check));
            assert!(m.progress.is_empty(), "nothing is shown before the window started it");
            m.started();
            assert!(m.running());
            for (folder, step) in [(None, Step::Check), (None, Step::Page), (Some("macos-aarch64".to_owned()), Step::Backend)] {
                m.on_msg(&tr, &Msg::Step(folder, step));
            }
            m.on_msg(&tr, &Msg::Step(Some("macos-aarch64".to_owned()), Step::Done));
            assert_eq!(m.progress.len(), 3, "{}: the Done step has no line", lang.code());
            assert_eq!(m.progress.iter().map(|l| l.done).collect::<Vec<_>>(), [true, true, false], "{}", lang.code());
            assert!(m.progress[2].text.starts_with("macos-aarch64 · "), "{}", lang.code());
            m.on_msg(&tr, &refused("[server] listen is wrong"));
            assert!(!m.running() && m.made().is_none());
            match &m.stage {
                Stage::Done { dir: None, result } => assert!(result.join("\n").contains("[server] listen is wrong"), "{}", lang.code()),
                _ => panic!("{}: ended", lang.code()),
            }
            for s in [tr.pkg_title, tr.pkg_intro, tr.pkg_title_app, tr.pkg_intro_app, tr.menu_package_backend, tr.pkg_to, tr.pkg_to_hint, tr.pkg_to_needed, tr.pkg_runners, tr.pkg_runners_hint, tr.pkg_runners_bad, tr.pkg_lang, tr.pkg_start, tr.pkg_running, tr.pkg_background, tr.pkg_folder_is, tr.pkg_open_folder] {
                assert!(!s.trim().is_empty(), "{}: an empty string", lang.code());
            }
            assert!(tr.pkg_intro.contains("{name}") && tr.pkg_intro_app.contains("{name}") && tr.pkg_running.contains("{secs}") && tr.pkg_runners_bad.contains("{dir}"), "{}: the slots", lang.code());
        }
        println!("package window: progress and end in {} languages", Language::ALL.len());
        let _ = std::fs::remove_dir_all(&root);
    }
}
