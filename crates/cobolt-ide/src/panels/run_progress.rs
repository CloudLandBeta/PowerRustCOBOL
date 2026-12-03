// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The progress window of a Run (or a Build) of a Web or Mobile project.
//!
//! A Run starts the project's Backend, builds the page, serves it and opens the browser, and the first of those can
//! take seconds and the second a minute on a slow machine. For all that time the only sign of life was the Backend
//! window: nothing said whether the IDE was compiling, packaging or waiting for an event. This window says it, step
//! by step, with the time each step took, the last lines the Backend printed, the failure when there is one, and a
//! Cancel button.
//!
//! [`RunProgress`] is a plain struct with no painting in it: the Preview feeds it what it already says — its
//! [`Note`]s, so the window and the Output panel can never disagree — and what the build thread reports
//! ([`BuildStage`]). Every step is a test. [`show`] draws it.
//!
//! A window never resizes itself (`CONVENTIONS.md`): it has one width of its own ([`W`]), and its height is fixed by its
//! structure — one row per step of the run, a details pane of a fixed number of lines (the intro, the Backend's last
//! lines, or the failure, scrolling when it is longer) and one button row — so it keeps its rectangle from the first
//! frame to the last, whatever the run does and in every language.

use std::time::{Duration, Instant};

use cobolt_project_tools::web::BuildStage;

use crate::i18n::Tr;
use crate::panels::web_preview::Note;

/// The window's outer width.
pub const W: f32 = 560.0;

/// The Backend lines the details pane keeps.
const TAIL: usize = 4;
/// The height of the details pane, in lines of text: a heading and the lines under it.
const DETAIL_LINES: f32 = 5.0;

/// One step of a run, in the order they happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    /// The project's Backend starts and says where it listens.
    Backend,
    /// A step of the build of the page.
    Build(BuildStage),
    /// The page server starts.
    Serve,
    /// The page is opened in the browser.
    Open,
}

/// Where a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Running,
    Done,
    /// The Backend was already running: this run started nothing.
    Reused,
    /// Not done, and not needed: no Backend to start, nothing built (no generator is linked).
    Skipped,
    Failed,
}

/// A row of the window.
#[derive(Debug, Clone)]
pub struct Row {
    pub step: Step,
    pub state: State,
    entered: Option<Instant>,
    took: Option<Duration>,
}

impl Row {
    fn new(step: Step) -> Self {
        Self { step, state: State::Waiting, entered: None, took: None }
    }

    /// How long the step took, or has taken so far while it runs.
    pub fn time(&self, now: Instant) -> Option<Duration> {
        match self.state {
            State::Running => self.entered.map(|at| now.saturating_duration_since(at)),
            State::Done => self.took,
            _ => None,
        }
    }

    fn finish(&mut self, state: State, now: Instant) {
        if self.state == State::Running {
            self.took = self.entered.map(|at| now.saturating_duration_since(at));
        }
        self.state = state;
    }
}

/// What the run is doing as a whole.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Running,
    /// Cancel was pressed: the step under way has to end first.
    Cancelling,
    /// The run stopped, with what the Preview said about it.
    Failed(Note),
}

/// The state of the progress window of one run.
#[derive(Debug, Clone)]
pub struct RunProgress {
    name: String,
    shows_page: bool,
    backend_started: bool,
    rows: Vec<Row>,
    phase: Phase,
    started: Instant,
    tail: Vec<String>,
    dismissed: bool,
}

impl RunProgress {
    /// The progress of a run of the project `name`. `shows_page`: the run serves the page and opens it (a Build only
    /// builds it); `with_backend`: the project has a Backend this run starts or finds.
    pub fn new(name: &str, shows_page: bool, with_backend: bool, now: Instant) -> Self {
        let mut rows = Vec::new();
        if with_backend {
            rows.push(Row::new(Step::Backend));
        }
        rows.extend(BuildStage::ALL.iter().map(|s| Row::new(Step::Build(*s))));
        if shows_page {
            rows.push(Row::new(Step::Serve));
            rows.push(Row::new(Step::Open));
        }
        Self { name: name.to_owned(), shows_page, backend_started: false, rows, phase: Phase::Running, started: now, tail: Vec::new(), dismissed: false }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn shows_page(&self) -> bool {
        self.shows_page
    }

    /// Did this run start the Backend (so that Cancel stops it)?
    pub fn backend_started(&self) -> bool {
        self.backend_started
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The Backend's last lines, oldest first.
    pub fn tail(&self) -> &[String] {
        &self.tail
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }

    /// Was the window closed by the developer while the run went on?
    pub fn dismissed(&self) -> bool {
        self.dismissed
    }

    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }

    /// The step the run is at, if any.
    #[cfg(test)]
    pub fn current(&self) -> Option<Step> {
        self.rows.iter().find(|r| r.state == State::Running).map(|r| r.step)
    }

    fn index(&self, step: Step) -> Option<usize> {
        self.rows.iter().position(|r| r.step == step)
    }

    /// The step `step` begins: those before it that were running are done, those that never began are skipped.
    fn enter(&mut self, step: Step, now: Instant) {
        let Some(i) = self.index(step) else { return };
        for row in &mut self.rows[..i] {
            match row.state {
                State::Running => row.finish(State::Done, now),
                State::Waiting => row.state = State::Skipped,
                _ => {}
            }
        }
        let row = &mut self.rows[i];
        if row.state == State::Waiting {
            row.state = State::Running;
            row.entered = Some(now);
        }
    }

    /// The build thread entered `stage`, at `at`.
    pub fn on_stage(&mut self, stage: BuildStage, at: Instant) {
        if self.phase == Phase::Running {
            self.enter(Step::Build(stage), at);
        }
    }

    /// A line the Backend printed (the caller has already left out a token).
    pub fn on_backend_line(&mut self, line: &str) {
        let line = line.trim_end();
        if line.trim().is_empty() {
            return;
        }
        self.tail.push(line.to_owned());
        if self.tail.len() > TAIL {
            self.tail.remove(0);
        }
    }

    /// This run started the Backend (it stays up for the page; Cancel stops it).
    pub fn backend_started_now(&mut self) {
        self.backend_started = true;
    }

    /// Cancel was pressed.
    pub fn cancel(&mut self) {
        if self.phase == Phase::Running {
            self.phase = Phase::Cancelling;
        }
    }

    fn fail(&mut self, note: &Note, now: Instant) {
        // The step that was running failed; when none ran yet (a port that is taken), the run failed where it would begin.
        let at = self.rows.iter().position(|r| r.state == State::Running).or_else(|| self.rows.iter().position(|r| r.state == State::Waiting));
        if let Some(i) = at {
            self.rows[i].finish(State::Failed, now);
        }
        self.phase = Phase::Failed(note.clone());
    }

    fn finish_build(&mut self, now: Instant) {
        for row in &mut self.rows {
            if matches!(row.step, Step::Build(_)) {
                match row.state {
                    State::Running => row.finish(State::Done, now),
                    State::Waiting => row.state = State::Done,
                    _ => {}
                }
            }
        }
    }

    /// What the Preview said. `true` when the run is over and went well: the window goes.
    pub fn on_note(&mut self, note: &Note, now: Instant) -> bool {
        if self.phase != Phase::Running {
            return false;
        }
        match note {
            Note::BackendStarting { .. } => self.enter(Step::Backend, now),
            Note::BackendReady { .. } => {
                if let Some(i) = self.index(Step::Backend) {
                    match self.rows[i].state {
                        State::Running => self.rows[i].finish(State::Done, now),
                        State::Waiting => self.rows[i].state = State::Reused,
                        _ => {}
                    }
                }
            }
            Note::BackendTaken { .. } | Note::BackendRemote { .. } => {
                if let Some(i) = self.index(Step::Backend) {
                    self.rows[i].finish(State::Skipped, now);
                }
            }
            Note::Building => self.enter(Step::Build(BuildStage::Reading), now),
            Note::BuildDone { .. } => {
                self.finish_build(now);
                if !self.shows_page {
                    return true;
                }
                self.enter(Step::Serve, now);
            }
            Note::NotLinked => {
                if self.shows_page {
                    // Nothing was built; the bundle that is there, if any, is served.
                    for row in &mut self.rows {
                        if matches!(row.step, Step::Build(_)) {
                            row.finish(State::Skipped, now);
                        }
                    }
                    self.enter(Step::Serve, now);
                } else {
                    self.fail(note, now);
                }
            }
            Note::Serving { .. } => self.enter(Step::Open, now),
            Note::Opened { .. } | Note::OnDevice { .. } | Note::ChooseDevice => {
                if let Some(i) = self.index(Step::Open) {
                    self.rows[i].finish(State::Done, now);
                }
                return true;
            }
            Note::BrowserFailed { name, .. } if name.is_empty() => self.fail(note, now),
            Note::BuildFailed(_)
            | Note::BuildRefused(_)
            | Note::PlayerPin(_)
            | Note::ServerFailed(_)
            | Note::BackendFailed { .. }
            | Note::BackendPortBusy { .. }
            | Note::BackendNoPort
            | Note::PagePortBusy { .. }
            | Note::BackendTimeout { .. }
            | Note::NoBundle
            | Note::DeviceFailed { .. } => self.fail(note, now),
            _ => {}
        }
        false
    }
}

/// `m:ss`, the same in every language.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// A step's time, as small as it is: `85 ms`, `4.2 s`.
pub fn took(d: Duration) -> String {
    if d < Duration::from_secs(1) {
        format!("{} ms", d.as_millis())
    } else {
        format!("{:.1} s", d.as_secs_f64())
    }
}

/// The words of a step, in the developer's language.
pub fn label(tr: &Tr, step: Step) -> &'static str {
    match step {
        Step::Backend => tr.runprog_backend,
        Step::Build(BuildStage::Reading) => tr.runprog_reading,
        Step::Build(BuildStage::Generating) => tr.runprog_generating,
        Step::Build(BuildStage::Companions) => tr.runprog_companions,
        Step::Build(BuildStage::Assets) => tr.runprog_assets,
        Step::Build(BuildStage::Bundling) => tr.runprog_bundling,
        Step::Build(BuildStage::Writing) => tr.runprog_writing,
        Step::Serve => tr.runprog_serving,
        Step::Open => tr.runprog_opening,
    }
}

/// What the developer did in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Cancel the run.
    Cancel,
    /// Close the window of a run that failed.
    Close,
    /// The window's close button while the run goes on: the window goes, the run does not.
    Hide,
}

/// The colour of a finished step's mark.
const DONE: egui::Color32 = egui::Color32::from_rgb(76, 175, 80);

fn mark(ui: &egui::Ui, rect: egui::Rect, state: State) {
    let painter = ui.painter();
    let c = rect.center();
    let weak = ui.visuals().weak_text_color();
    match state {
        State::Running => egui::Spinner::new().size(rect.width()).paint_at(ui, rect),
        State::Done | State::Reused => {
            let s = egui::Stroke::new(2.0, DONE);
            painter.line_segment([c + egui::vec2(-4.5, 0.5), c + egui::vec2(-1.5, 3.5)], s);
            painter.line_segment([c + egui::vec2(-1.5, 3.5), c + egui::vec2(4.5, -3.5)], s);
        }
        State::Failed => {
            let s = egui::Stroke::new(2.0, ui.visuals().error_fg_color);
            painter.line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], s);
            painter.line_segment([c + egui::vec2(-3.5, 3.5), c + egui::vec2(3.5, -3.5)], s);
        }
        State::Skipped => {
            painter.line_segment([c + egui::vec2(-4.0, 0.0), c + egui::vec2(4.0, 0.0)], egui::Stroke::new(1.5, weak));
        }
        State::Waiting => {
            painter.circle_stroke(c, 3.5, egui::Stroke::new(1.2, weak));
        }
    }
}

/// `text` on one line at most `width` wide, cut with an ellipsis when it is longer.
fn one_line(ui: &egui::Ui, text: &str, font: egui::FontId, color: egui::Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(1.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// A line of the window: `text` on the left (cut to fit), `right` on the right.
fn line(ui: &mut egui::Ui, height: f32, text: &str, right: &str, left_color: egui::Color32, right_color: egui::Color32, bold: bool) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let font = if bold { egui::FontId::proportional(ui.text_style_height(&egui::TextStyle::Body)) } else { egui::TextStyle::Body.resolve(ui.style()) };
    let right_galley = ui.painter().layout_no_wrap(right.to_owned(), egui::TextStyle::Small.resolve(ui.style()), right_color);
    let gap = if right.is_empty() { 0.0 } else { 8.0 };
    let left = one_line(ui, text, font, left_color, rect.width() - right_galley.size().x - gap);
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - left.size().y / 2.0), left, left_color);
    ui.painter().galley(egui::pos2(rect.right() - right_galley.size().x, rect.center().y - right_galley.size().y / 2.0), right_galley, right_color);
    rect
}

fn details(ui: &mut egui::Ui, tr: &Tr, p: &RunProgress, height: f32) {
    egui::ScrollArea::vertical().id_salt("run_progress_details").min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        match p.phase() {
            Phase::Cancelling => {
                ui.add(egui::Label::new(tr.runprog_cancelling).wrap());
            }
            Phase::Failed(note) => {
                ui.label(egui::RichText::new(tr.runprog_failed).strong().color(ui.visuals().error_fg_color));
                for l in note.lines(tr) {
                    ui.add(egui::Label::new(l).wrap());
                }
            }
            Phase::Running if !p.tail().is_empty() => {
                ui.label(egui::RichText::new(tr.runprog_backend_output).weak());
                for l in p.tail() {
                    ui.add(egui::Label::new(egui::RichText::new(l).monospace().small()).truncate());
                }
            }
            Phase::Running => {
                let intro = if p.shows_page() { tr.runprog_intro_show } else { tr.runprog_intro_build };
                ui.add(egui::Label::new(egui::RichText::new(intro).weak()).wrap());
            }
        }
    });
}

/// Draw the window of `progress` and answer what the developer did, once.
pub fn show(ctx: &egui::Context, tr: &Tr, progress: &RunProgress, now: Instant) -> Option<Action> {
    let title = if progress.shows_page() { tr.runprog_title_show } else { tr.runprog_title_build };
    let mut open = true;
    let mut action = None;
    crate::panels::fixed_dialog::show(ctx, title, W, &mut open, |ui| {
        let body_h = ui.text_style_height(&egui::TextStyle::Body);
        let row_h = body_h + 2.0;
        // Room for the lines of the details pane, each with the gap the layout puts between lines.
        let pane_h = (body_h + ui.spacing().item_spacing.y) * DETAIL_LINES;
        let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        line(ui, row_h, progress.name(), &clock(progress.elapsed(now)), text, weak, true);
        ui.separator();
        // The rows sit close, one under the other: ten of them are a block, not a list with gaps.
        ui.scope(|ui| {
          ui.spacing_mut().item_spacing.y = 0.0;
          for row in progress.rows() {
            let rect = line(ui, row_h, "", "", text, weak, false);
            let icon = egui::Rect::from_center_size(egui::pos2(rect.left() + 8.0, rect.center().y), egui::vec2(14.0, 14.0));
            mark(ui, icon, row.state);
            let indent = 24.0;
            let status = match row.state {
                State::Reused => tr.runprog_reused.to_owned(),
                State::Skipped => tr.runprog_skipped.to_owned(),
                _ => row.time(now).map(took).unwrap_or_default(),
            };
            let color = match row.state {
                State::Waiting | State::Skipped => weak,
                State::Failed => ui.visuals().error_fg_color,
                _ => text,
            };
            let font = egui::TextStyle::Body.resolve(ui.style());
            let right = ui.painter().layout_no_wrap(status, egui::TextStyle::Small.resolve(ui.style()), weak);
            let left = one_line(ui, label(tr, row.step), font, color, rect.width() - indent - right.size().x - 8.0);
            ui.painter().galley(egui::pos2(rect.left() + indent, rect.center().y - left.size().y / 2.0), left, color);
            ui.painter().galley(egui::pos2(rect.right() - right.size().x, rect.center().y - right.size().y / 2.0), right, weak);
          }
        });
        ui.separator();
        details(ui, tr, progress, pane_h);
        ui.separator();
        ui.horizontal(|ui| match progress.phase() {
            Phase::Running => {
                if ui.button(tr.btn_cancel).clicked() {
                    action = Some(Action::Cancel);
                }
                if progress.backend_started() {
                    ui.add(egui::Label::new(egui::RichText::new(tr.runprog_cancel_hint).weak().small()).truncate());
                }
            }
            Phase::Cancelling => {
                ui.add_enabled(false, egui::Button::new(tr.btn_cancel));
            }
            Phase::Failed(_) => {
                if ui.button(tr.runprog_close).clicked() {
                    action = Some(Action::Close);
                }
            }
        });
    });
    if !open && action.is_none() {
        action = Some(if matches!(progress.phase(), Phase::Failed(_)) { Action::Close } else { Action::Hide });
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_project_tools::web::{WebDiagnostic, WebDiagnosticKind};

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn states(p: &RunProgress) -> Vec<State> {
        p.rows().iter().map(|r| r.state).collect()
    }

    fn state_of(p: &RunProgress, step: Step) -> State {
        p.rows().iter().find(|r| r.step == step).map(|r| r.state).expect("the row is there")
    }

    fn backend_starting() -> Note {
        Note::BackendStarting { listen: "127.0.0.1:8080".into(), secs: 60 }
    }

    fn build_done() -> Note {
        Note::BuildDone { ms: 1200, bytes: 2_000_000, files: 12, startup_ms: Some(30.0) }
    }

    /// A project with a Backend has a row for it, a Build has no row for the browser, and the rows come in the order a
    /// run goes through them.
    #[test]
    fn the_rows_follow_the_run_the_project_has() {
        let t = Instant::now();
        let steps = |p: &RunProgress| p.rows().iter().map(|r| r.step).collect::<Vec<_>>();
        let build = |extra: &[Step]| BuildStage::ALL.iter().map(|s| Step::Build(*s)).chain(extra.iter().copied()).collect::<Vec<_>>();

        let run = RunProgress::new("Shop", true, true, t);
        assert_eq!(steps(&run), [vec![Step::Backend], build(&[Step::Serve, Step::Open])].concat());
        assert_eq!(steps(&RunProgress::new("Shop", true, false, t)), build(&[Step::Serve, Step::Open]));
        assert_eq!(steps(&RunProgress::new("Shop", false, false, t)), build(&[]));
        assert!(states(&run).iter().all(|s| *s == State::Waiting), "nothing has begun");
        assert_eq!(run.current(), None);
    }

    /// A Run that goes well: each step is running while it runs, done with its time when the next begins, and the run
    /// is over, well, at the Opened note — the window then goes.
    #[test]
    fn a_run_that_goes_well_passes_every_step_and_ends_at_the_open_page() {
        let t = Instant::now();
        let mut p = RunProgress::new("Shop", true, true, t);
        assert!(!p.on_note(&backend_starting(), at(t, 0)));
        assert_eq!(p.current(), Some(Step::Backend));
        p.on_backend_line("loading programs");
        assert!(!p.on_note(&Note::BackendReady { url: "ws://127.0.0.1:8080".into() }, at(t, 10_000)));
        assert_eq!(state_of(&p, Step::Backend), State::Done);
        assert_eq!(p.rows()[0].time(at(t, 20_000)), Some(Duration::from_secs(10)), "the Backend took ten seconds");

        assert!(!p.on_note(&Note::Building, at(t, 10_050)));
        for (stage, ms) in [(BuildStage::Reading, 10_050), (BuildStage::Generating, 10_400), (BuildStage::Companions, 50_400), (BuildStage::Assets, 50_900), (BuildStage::Bundling, 51_000), (BuildStage::Writing, 52_000)] {
            p.on_stage(stage, at(t, ms));
            assert_eq!(p.current(), Some(Step::Build(stage)), "the step the build entered is the one running");
        }
        let generating = p.rows().iter().find(|r| r.step == Step::Build(BuildStage::Generating)).unwrap();
        assert_eq!(generating.state, State::Done);
        assert_eq!(generating.time(at(t, 60_000)), Some(Duration::from_secs(40)), "the long step is the one that shows it");

        assert!(!p.on_note(&build_done(), at(t, 52_300)));
        assert_eq!(state_of(&p, Step::Build(BuildStage::Writing)), State::Done);
        assert_eq!(p.current(), Some(Step::Serve));
        assert!(!p.on_note(&Note::Serving { name: "Shop".into(), url: "http://127.0.0.1:5173".into() }, at(t, 52_310)));
        assert_eq!(p.current(), Some(Step::Open));
        assert!(p.on_note(&Note::Opened { browser: String::new(), url: "http://127.0.0.1:5173".into() }, at(t, 52_400)), "the page is open: the run is over");
        assert!(states(&p).iter().all(|s| *s == State::Done), "{:?}", states(&p));
        assert_eq!(p.elapsed(at(t, 52_400)), Duration::from_millis(52_400));
    }

    /// A Backend that is already running is not started by this run and is said so; one the manifest leaves to
    /// another machine or another program is skipped.
    #[test]
    fn a_backend_that_was_running_or_is_not_the_runs_to_start_is_said_so() {
        let t = Instant::now();
        let mut running = RunProgress::new("Shop", true, true, t);
        running.on_note(&Note::BackendReady { url: "ws://127.0.0.1:8080".into() }, at(t, 5));
        assert_eq!(state_of(&running, Step::Backend), State::Reused);
        assert!(!running.backend_started(), "the run started nothing: Cancel stops nothing");

        let mut remote = RunProgress::new("Shop", true, true, t);
        remote.on_note(&Note::BackendRemote { url: "wss://api.example.com".into() }, at(t, 5));
        assert_eq!(state_of(&remote, Step::Backend), State::Skipped);

        let mut started = RunProgress::new("Shop", true, true, t);
        started.backend_started_now();
        assert!(started.backend_started());
    }

    /// A failure stops the run where it was, keeps what was said about it for the window, and nothing said after it
    /// changes it (the page's own console lines arrive for as long as it is open).
    #[test]
    fn a_failure_stops_at_its_step_and_keeps_what_was_said() {
        let t = Instant::now();
        let refused = Note::BuildRefused(vec![WebDiagnostic { location: "forms/main.wcfrm:12".into(), kind: WebDiagnosticKind::Other, subject: "X".into(), message: "not portable".into(), alternative: String::new() }]);
        for (note, row) in [
            (refused.clone(), Step::Build(BuildStage::Generating)),
            (Note::BuildFailed("disk full".into()), Step::Build(BuildStage::Writing)),
            (Note::ServerFailed("port in use".into()), Step::Serve),
        ] {
            let mut p = RunProgress::new("Shop", true, false, t);
            p.on_note(&Note::Building, at(t, 0));
            p.on_stage(BuildStage::Generating, at(t, 100));
            if row == Step::Build(BuildStage::Writing) {
                p.on_stage(BuildStage::Writing, at(t, 200));
            }
            if row == Step::Serve {
                p.on_note(&build_done(), at(t, 300));
            }
            assert!(!p.on_note(&note, at(t, 400)));
            assert_eq!(p.phase(), &Phase::Failed(note.clone()));
            assert_eq!(state_of(&p, row), State::Failed, "the failure is marked at the step that failed");
            assert!(!p.on_note(&Note::Opened { browser: String::new(), url: "x".into() }, at(t, 500)), "nothing after a failure ends the run well");
            assert_eq!(p.phase(), &Phase::Failed(note));
        }

        // A failure before any step ran (a port that is taken) marks where the run would have begun.
        let mut p = RunProgress::new("Shop", true, true, t);
        p.on_note(&Note::PagePortBusy { port: 5173 }, at(t, 1));
        assert_eq!(state_of(&p, Step::Backend), State::Failed);
        assert!(matches!(p.phase(), Phase::Failed(Note::PagePortBusy { port: 5173 })));
    }

    /// Cancel is said once and the run stops listening: the notes of a run being cancelled change nothing.
    #[test]
    fn cancelling_stops_the_run_listening() {
        let t = Instant::now();
        let mut p = RunProgress::new("Shop", true, true, t);
        p.on_note(&backend_starting(), at(t, 0));
        p.cancel();
        assert_eq!(p.phase(), &Phase::Cancelling);
        assert!(!p.on_note(&Note::BackendReady { url: "ws://127.0.0.1:8080".into() }, at(t, 10)));
        assert_eq!(state_of(&p, Step::Backend), State::Running, "the step under way stays under way until it ends");
        p.on_stage(BuildStage::Generating, at(t, 20));
        assert_eq!(state_of(&p, Step::Build(BuildStage::Generating)), State::Waiting);
        p.cancel();
        assert_eq!(p.phase(), &Phase::Cancelling);
    }

    /// A Build only builds: it has no rows for the page server and the browser and is over, well, at the end of the
    /// build. A build with no generator linked skips the build rows and goes on to serve what is there.
    #[test]
    fn a_build_ends_with_the_build_and_an_unlinked_one_goes_on_to_serve() {
        let t = Instant::now();
        let mut build = RunProgress::new("Shop", false, false, t);
        build.on_note(&Note::Building, at(t, 0));
        assert!(build.on_note(&build_done(), at(t, 800)), "a Build is over when the page is built");

        let mut unlinked = RunProgress::new("Shop", true, false, t);
        unlinked.on_note(&Note::Building, at(t, 0));
        assert!(!unlinked.on_note(&Note::NotLinked, at(t, 5)));
        assert!(unlinked.rows().iter().filter(|r| matches!(r.step, Step::Build(_))).all(|r| r.state == State::Skipped));
        assert_eq!(unlinked.current(), Some(Step::Serve));

        let mut build_unlinked = RunProgress::new("Shop", false, false, t);
        build_unlinked.on_note(&Note::NotLinked, at(t, 5));
        assert!(matches!(build_unlinked.phase(), Phase::Failed(Note::NotLinked)), "a Build with nothing to build with has failed");
    }

    /// The Backend's last lines are kept, a few of them, blank ones left out.
    #[test]
    fn the_backends_last_lines_are_kept_a_few_at_a_time() {
        let mut p = RunProgress::new("Shop", true, true, Instant::now());
        for i in 0..9 {
            p.on_backend_line(&format!("line {i}  "));
            p.on_backend_line("   ");
        }
        assert_eq!(p.tail(), ["line 5", "line 6", "line 7", "line 8"]);
    }

    #[test]
    fn times_are_written_as_small_as_they_are_in_every_language() {
        assert_eq!(clock(Duration::from_secs(0)), "0:00");
        assert_eq!(clock(Duration::from_secs(75)), "1:15");
        assert_eq!(took(Duration::from_millis(85)), "85 ms");
        assert_eq!(took(Duration::from_millis(4_240)), "4.2 s");
    }

    /// No English text reaches a widget from this file: every word the developer reads is a `Tr` field or a fact (a
    /// time, a project's name, a line the Backend printed).
    #[test]
    fn this_file_has_no_literal_text_for_a_widget() {
        let src = include_str!("run_progress.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for (n, line) in body.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            for needle in ["Label::new(\"", "Button::new(\"", ".button(\"", ".label(\"", ".strong(\"", ".weak(\"", "RichText::new(\"", "on_hover_text(\""] {
                if let Some(at) = t.find(needle) {
                    let rest = &t[at + needle.len()..];
                    assert!(!rest.chars().next().is_some_and(|c| c.is_alphabetic()), "line {}: a literal word reaches a widget: {t}", n + 1);
                }
            }
        }
    }

    /// Every step has its words in all six languages, none empty and none the same as another step's.
    #[test]
    fn every_step_has_its_words_in_all_six_languages() {
        let steps: Vec<Step> = [Step::Backend, Step::Serve, Step::Open].into_iter().chain(BuildStage::ALL.iter().map(|s| Step::Build(*s))).collect();
        for lang in crate::i18n::Language::ALL {
            let tr = lang.tr();
            let words: Vec<&str> = steps.iter().map(|s| label(&tr, *s)).collect();
            for (s, w) in steps.iter().zip(&words) {
                assert!(!w.trim().is_empty(), "{lang:?} {s:?}");
            }
            let mut sorted = words.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), words.len(), "{lang:?}: two steps read the same: {words:?}");
            for text in [tr.runprog_title_show, tr.runprog_title_build, tr.runprog_intro_show, tr.runprog_intro_build, tr.runprog_reused, tr.runprog_skipped, tr.runprog_backend_output, tr.runprog_failed, tr.runprog_cancel_hint, tr.runprog_cancelling, tr.runprog_close, tr.pk_prev_cancelled] {
                assert!(!text.trim().is_empty(), "{lang:?}");
            }
        }
    }

    // ── The window ──────────────────────────────────────────────────────────

    /// The rectangle of the window's frame on the last of `frames` frames: all four corners rounded and a stroke.
    fn window_rect(language: crate::i18n::Language, progress: &RunProgress, frames: usize, ctx: &egui::Context) -> egui::Rect {
        let tr = language.tr();
        let mut frame = None;
        for i in 0..frames {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0)));
            ctx.begin_pass(input);
            let _ = show(ctx, &tr, progress, Instant::now());
            let mut full = ctx.end_pass();
            full.textures_delta.clear();
            if i + 1 == frames {
                fn walk(s: &egui::Shape, out: &mut Option<egui::Rect>) {
                    match s {
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                        egui::Shape::Rect(r) => {
                            let c = r.corner_radius;
                            if c.nw > 0 && c.ne > 0 && c.sw > 0 && c.se > 0 && r.stroke.width > 0.0 && out.is_none_or(|o| r.rect.area() > o.area()) {
                                *out = Some(r.rect);
                            }
                        }
                        _ => {}
                    }
                }
                for cs in &full.shapes {
                    walk(&cs.shape, &mut frame);
                }
            }
        }
        frame.expect("the window's frame was painted")
    }

    fn long_refusal() -> Note {
        Note::BuildRefused((1..=14).map(|i| WebDiagnostic { location: format!("webforms/main.wcfrm:{i}"), kind: WebDiagnosticKind::Other, subject: "Construct".into(), message: "a browser cannot run this construct; use the alternative the reference names".into(), alternative: String::new() }).collect())
    }

    /// A window never resizes itself: in every language, from the first frame to the last, through every phase of a run
    /// — running, with the Backend's lines, failed with a long refusal, cancelling — it keeps one rectangle, and its
    /// width is the one it was given.
    #[test]
    fn the_window_keeps_its_rectangle_in_every_language_and_every_phase() {
        let t = Instant::now();
        for language in crate::i18n::Language::ALL {
            let ctx = egui::Context::default();
            crate::app::apply_glass_visuals(&ctx, crate::theme::default_theme());

            let mut running = RunProgress::new("A project with a long name that does not fit a single line of the window at all", true, true, t);
            running.backend_started_now();
            running.on_note(&backend_starting(), t);
            let before = window_rect(*language, &running, 3, &ctx);
            assert!((before.width() - W).abs() < 1.0, "{language:?}: the window is {} wide, not {W}", before.width());
            assert!(before.height() > 250.0 && before.height() < 540.0, "{language:?}: a window of {} points is not the window of a run's steps", before.height());
            println!("{language:?}: the window is {:.0} x {:.0} points, through every phase of a run", before.width(), before.height());

            let mut with_lines = running.clone();
            for i in 0..8 {
                with_lines.on_backend_line(&format!("a line the Backend printed, number {i}, that is quite a bit longer than the window is wide, so it is cut"));
            }
            let mut ready = with_lines.clone();
            ready.on_note(&Note::BackendReady { url: "ws://127.0.0.1:8080".into() }, t);
            ready.on_note(&Note::Building, t);
            ready.on_stage(BuildStage::Generating, t);
            let mut failed = ready.clone();
            failed.on_note(&long_refusal(), t);
            let mut cancelling = ready.clone();
            cancelling.cancel();
            for (what, p) in [("the Backend's lines", &with_lines), ("building", &ready), ("a long failure", &failed), ("cancelling", &cancelling)] {
                let r = window_rect(*language, p, 120, &ctx);
                assert_eq!(r, before, "{language:?}: the window moved or changed size on {what}");
            }
        }
    }

    /// The same, for the run with no Backend and for a Build: their windows have the rows they have and keep their own
    /// rectangle through their phases.
    #[test]
    fn a_run_without_a_backend_and_a_build_keep_their_rectangle_too() {
        let t = Instant::now();
        for (shows_page, with_backend) in [(true, false), (false, false)] {
            for language in crate::i18n::Language::ALL {
                let ctx = egui::Context::default();
                crate::app::apply_glass_visuals(&ctx, crate::theme::default_theme());
                let mut p = RunProgress::new("Shop", shows_page, with_backend, t);
                p.on_note(&Note::Building, t);
                let before = window_rect(*language, &p, 3, &ctx);
                p.on_stage(BuildStage::Generating, t);
                let mut failed = p.clone();
                failed.on_note(&long_refusal(), t);
                assert_eq!(window_rect(*language, &p, 60, &ctx), before, "{language:?}: building");
                assert_eq!(window_rect(*language, &failed, 60, &ctx), before, "{language:?}: failed");
            }
        }
    }

    /// A window nobody touches answers nothing, in a run that goes on and in one that failed.
    #[test]
    fn a_window_nobody_touches_answers_nothing() {
        let t = Instant::now();
        let running = RunProgress::new("Shop", true, false, t);
        let mut failed = running.clone();
        failed.on_note(&Note::BuildFailed("x".into()), t);
        let tr = crate::i18n::Language::ALL[0].tr();
        for p in [&running, &failed] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0)));
            ctx.begin_pass(input);
            assert_eq!(show(&ctx, &tr, p, t), None);
            let mut full = ctx.end_pass();
            full.textures_delta.clear();
        }
        assert!(!running.dismissed());
    }
}
