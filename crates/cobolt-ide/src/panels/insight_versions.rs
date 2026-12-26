// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight's menu and its dialogs** (spec 117 §3.1, §8.2, §9; T28, T30).
//!
//! - [`menu`] answers each command of an insight's context menu with whether it is enabled. The
//!   state machine decides (`cobolt_insight::state`): a command is enabled exactly when its
//!   transition is allowed, and a disabled one says the rule that refuses it, in the IDE's
//!   language.
//! - [`InsightDialog`] is the dialog a command opens: Publish…, Version History…, Restore to
//!   Production…, Promote… (M8, T57), Reactivate…, the confirmations of Discard Draft Changes, Copy to Draft and
//!   Delete Permanently…, Rename… and Duplicate…. It never acts itself: [`InsightDialog::show`]
//!   answers a [`Request`] that the app carries out with `cobolt_project_tools::insight` (T26),
//!   the one place an action changes `state.toml` or a version.

use std::collections::BTreeMap;

use cobolt_insight::state::{rules, Actor, Refusal, State, StateFile, DEVELOPMENT, PRODUCTION, TARGETS, TEST};
use cobolt_project_tools::insight::{InsightRow, Outcome, Validation, VersionLine};
use cobolt_project_tools::insight_compare::{Area, Change, Comparison, Difference};
use cobolt_project_tools::insight_package::Package;

use crate::i18n::Tr;
use crate::ui_text::{ide, idef};

/// The commands of an insight's context menu, in the menu's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsightAction {
    /// §3.1: launch Visual Insight Studio on the draft (T32).
    OpenInStudio,
    /// An insight made on a semantic model moves to queries (spec 118 T27). Listed only for one.
    ConvertToQueries,
    Publish,
    Discard,
    VersionHistory,
    RestoreLive,
    /// M8 (T57): the version Development serves goes to Test, the one Test serves to Production.
    Promote,
    Archive,
    Reactivate,
    Reopen,
    Remove,
    Restore,
    DeletePermanently,
    Duplicate,
    Rename,
}

impl InsightAction {
    pub const MENU: [InsightAction; 15] = [
        InsightAction::OpenInStudio,
        InsightAction::ConvertToQueries,
        InsightAction::Publish,
        InsightAction::Discard,
        InsightAction::VersionHistory,
        InsightAction::RestoreLive,
        InsightAction::Promote,
        InsightAction::Archive,
        InsightAction::Reactivate,
        InsightAction::Reopen,
        InsightAction::Remove,
        InsightAction::Restore,
        InsightAction::DeletePermanently,
        InsightAction::Duplicate,
        InsightAction::Rename,
    ];

    pub fn label(self, tr: &Tr) -> &'static str {
        match self {
            InsightAction::OpenInStudio => tr.ins_cmd_open_studio,
            InsightAction::ConvertToQueries => crate::ui_text::ide("Convert to Queries…"),
            InsightAction::Publish => tr.ins_cmd_publish,
            InsightAction::Discard => tr.ins_cmd_discard,
            InsightAction::VersionHistory => tr.ins_cmd_history,
            InsightAction::RestoreLive => tr.ins_cmd_restore_live,
            InsightAction::Promote => tr.ins_cmd_promote,
            InsightAction::Archive => tr.ins_cmd_archive,
            InsightAction::Reactivate => tr.ins_cmd_reactivate,
            InsightAction::Reopen => tr.ins_cmd_reopen,
            InsightAction::Remove => tr.ins_cmd_remove,
            InsightAction::Restore => tr.ins_cmd_restore,
            InsightAction::DeletePermanently => tr.ins_cmd_delete,
            InsightAction::Duplicate => tr.ins_cmd_duplicate,
            InsightAction::Rename => tr.ins_cmd_rename,
        }
    }
}

/// Why a command is disabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// The state machine's rule (`cobolt_insight::state::rules`).
    Rule(&'static str),
    /// Nothing has been published yet.
    NoVersions,
    /// The draft or the record cannot be read or trusted.
    Problem(String),
}

impl Why {
    pub fn text(&self, tr: &Tr) -> String {
        match self {
            Why::Rule(r) => rule_text(tr, r).to_string(),
            Why::NoVersions => tr.ins_no_versions.to_string(),
            Why::Problem(p) => p.clone(),
        }
    }
}

/// A rule of §8.2 in the IDE's language.
pub fn rule_text(tr: &Tr, rule: &str) -> &'static str {
    match rule {
        r if r == rules::EDIT_READ_ONLY => tr.ins_rule_edit_read_only,
        r if r == rules::PUBLISH_FROM => tr.ins_rule_publish_from,
        r if r == rules::DISCARD_FROM => tr.ins_rule_discard_from,
        r if r == rules::DISCARD_NO_LIVE => tr.ins_rule_discard_no_live,
        r if r == rules::RESTORE_LIVE_FROM => tr.ins_rule_restore_live_from,
        r if r == rules::RESTORE_LIVE_UNKNOWN || r == rules::UNKNOWN_VERSION => tr.ins_rule_unknown_version,
        r if r == rules::ARCHIVE_FROM => tr.ins_rule_archive_from,
        r if r == rules::REACTIVATE_FROM => tr.ins_rule_reactivate_from,
        r if r == rules::REOPEN_FROM => tr.ins_rule_reopen_from,
        r if r == rules::REMOVE_LIVE => tr.ins_rule_remove_live,
        r if r == rules::REMOVE_FROM => tr.ins_rule_remove_from,
        r if r == rules::RESTORE_FROM => tr.ins_rule_restore_from,
        r if r == rules::RESTORE_EXPIRED => tr.ins_rule_restore_expired,
        r if r == rules::DELETE_FROM => tr.ins_rule_delete_from,
        r if r == rules::DELETE_OWNER => tr.ins_rule_delete_owner,
        r if r == rules::REMOVED_HIDDEN => tr.ins_rule_removed_hidden,
        r if r == rules::PROMOTE_FROM => tr.ins_rule_promote_from,
        r if r == rules::PROMOTE_TARGET => tr.ins_rule_promote_target,
        r if r == rules::PROMOTE_NOT_LIVE => tr.ins_rule_promote_not_live,
        r if r == rules::PROMOTE_SAME => tr.ins_rule_promote_same,
        r if r == rules::NO_TARGET => tr.ins_rule_no_target,
        _ => tr.ins_unreadable,
    }
}

/// A target's name in the IDE's language: Development, Test, Production.
pub fn target_text(tr: &Tr, target: &str) -> &'static str {
    match target {
        TEST => tr.ins_target_test,
        PRODUCTION => tr.ins_target_production,
        _ => tr.ins_target_development,
    }
}

/// One command of the menu: enabled, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub action: InsightAction,
    pub why: Option<Why>,
}

impl MenuItem {
    pub fn enabled(&self) -> bool {
        self.why.is_none()
    }
}

/// The menu of `row` for the person `me` at `now`, with the project's retention period. Each
/// command asks the state machine; a draft changed in an editor counts as an edit, as Publish and
/// Discard record it (T26).
pub fn menu(row: &InsightRow, me: &str, now: &str, retention_days: u32) -> Vec<MenuItem> {
    let actor = Actor { who: me, when: now };
    let record = row.record.clone().unwrap_or_else(|| StateFile::create(&row.id, &actor));
    // As Publish and Discard see it: a Published draft that differs from its live version is Edited.
    let seen = if record.state == State::Published && row.draft_changed { record.edit(&actor).unwrap_or(record.clone()) } else { record.clone() };
    let last = record.last_version;
    let rule = |r: Result<StateFile, Refusal>| r.err().map(|r| Why::Rule(r.rule));
    let versions = |why: Option<Why>| if last == 0 { Some(Why::NoVersions) } else { why };
    InsightAction::MENU
        .iter()
        .filter(|a| row.on_model || **a != InsightAction::ConvertToQueries)
        .map(|&action| {
            let why = if let Some(p) = &row.problem {
                Some(Why::Problem(p.clone()))
            } else {
                match action {
                    // §3.1: not Removed. An Archived insight opens read-only.
                    InsightAction::OpenInStudio => (record.state == State::Removed).then_some(Why::Rule(rules::REMOVED_HIDDEN)),
                    InsightAction::Publish => rule(seen.publish(&actor, None)),
                    InsightAction::Discard => rule(seen.discard(&actor)),
                    InsightAction::VersionHistory => versions(None),
                    InsightAction::RestoreLive => versions(rule(record.restore_live(&actor, DEVELOPMENT, last, None))),
                    // Enabled when either step would move a pointer; otherwise the first step's refusal says why.
                    InsightAction::Promote => versions({
                        let mut steps = [(TEST, DEVELOPMENT), (PRODUCTION, TEST)]
                            .map(|(to, from)| record.promote(&actor, to, record.live.get(from).copied().unwrap_or(0), None))
                            .into_iter();
                        let first = steps.next().expect("two steps");
                        if first.is_ok() || steps.any(|r| r.is_ok()) {
                            None
                        } else {
                            rule(first)
                        }
                    }),
                    InsightAction::Archive => rule(record.archive(&actor, None)),
                    InsightAction::Reactivate => versions(rule(record.reactivate(&actor, last.max(1), None))),
                    InsightAction::Reopen => rule(record.reopen(&actor)),
                    InsightAction::Remove => rule(record.remove(&actor, None)),
                    InsightAction::Restore => rule(record.restore(&actor, retention_days)),
                    InsightAction::DeletePermanently => rule(record.delete_permanently(&actor)),
                    InsightAction::Duplicate => (record.state == State::Removed).then_some(Why::Rule(rules::REMOVED_HIDDEN)),
                    // Each is a saved change to the draft.
                    InsightAction::Rename | InsightAction::ConvertToQueries => rule(record.edit(&actor)),
                }
            };
            MenuItem { action, why }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The dialogs

/// What a dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Publish { label: String, notes: String, reason: String },
    RestoreLive(u32),
    /// Promote (vN) to Test or Production (M8, T57).
    Promote { target: String, version: u32, reason: String },
    Reactivate(u32),
    CopyToDraft(u32),
    /// Open version N's definition read-only.
    OpenVersion(u32),
    /// What differs from one version to another; `None` is the draft (M15).
    Compare { from: Option<u32>, to: Option<u32> },
    /// Back to Version History.
    History,
    /// Export Version…: version N as a signed file (M15).
    Export(u32),
    /// Definition…: what version N is made of, as JSON or XML (§13).
    Definition(u32),
    /// Import the package the dialog shows (M15).
    Import,
    Discard,
    ConvertToQueries,
    DeletePermanently,
    Rename(String),
    Duplicate { id: String, name: String },
    /// New Insight: a blank insight of this name.
    Create(String),
    /// New Flow (spec 118 R11): a blank flow of this name and label; or, with `from_model` (a model's project path),
    /// *Convert to Flow* (R29, T24).
    CreateFlow { name: String, label: String, from_model: Option<String> },
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Validation first; the outcome with each step's time once published.
    Publish { validation: Validation, label: String, notes: String, reason: String, outcome: Option<Result<Box<Outcome>, String>> },
    /// Every version, newest first: Open, Restore to Production and Copy to Draft. `live` is each
    /// target's live pointer.
    History { versions: Vec<VersionLine>, live: BTreeMap<String, u32>, state: State, confirm_copy: Option<u32> },
    /// Compare, opened from Version History (M15): the two sides and what differs.
    Compare { versions: Vec<VersionLine>, from: Option<u32>, to: Option<u32>, result: Comparison },
    /// Import Insight… (M15): what the package holds and who signed it; once imported, what to look at.
    Import { package: Box<Package>, notes: Option<Vec<String>> },
    /// Promote (M8, T57): what each target serves, and the two steps.
    Promote { live: BTreeMap<String, u32>, versions: Vec<VersionLine>, reason: String },
    /// Restore to Production or Reactivate: one version to choose.
    Choose { reactivate: bool, versions: Vec<VersionLine>, choice: u32 },
    /// Discard Draft Changes: the draft goes back to the live version.
    ConfirmDiscard { live: u32 },
    /// *Convert to Queries…* (spec 118 T27).
    ConfirmConvert,
    /// Delete Permanently: the versions lost.
    ConfirmDelete { versions: Vec<u32> },
    Rename { name: String },
    /// *New Insight…* (blank), spec 117 §3.1, T33.
    NewInsight { name: String },
    /// *New Flow…*, spec 118 R11: its name (a table's, which insights read) and its label. With `from_model`, *Convert
    /// to Flow…* on that model (R29, T24).
    NewFlow { name: String, label: String, from_model: Option<String> },
    Duplicate { id: String, name: String },
}

/// The dialog of one insight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightDialog {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The last action's failure, shown in the dialog.
    pub error: Option<String>,
}

impl InsightDialog {
    pub fn new(id: &str, name: &str, kind: Kind) -> Self {
        InsightDialog { id: id.to_string(), name: name.to_string(), kind, error: None }
    }

    /// The title bar's text.
    pub fn title(&self, tr: &Tr) -> String {
        let what = match &self.kind {
            Kind::Publish { .. } => tr.ins_cmd_publish,
            Kind::History { .. } => tr.ins_cmd_history,
            Kind::Compare { .. } => ide("Compare versions"),
            Kind::Import { .. } => ide("Import Insight…"),
            Kind::Promote { .. } => tr.ins_cmd_promote,
            Kind::Choose { reactivate: false, .. } => tr.ins_cmd_restore_live,
            Kind::Choose { reactivate: true, .. } => tr.ins_cmd_reactivate,
            Kind::ConfirmDiscard { .. } => tr.ins_cmd_discard,
            Kind::ConfirmConvert => crate::ui_text::ide("Convert to Queries…"),
            Kind::ConfirmDelete { .. } => tr.ins_cmd_delete,
            Kind::Rename { .. } => tr.ins_cmd_rename,
            Kind::Duplicate { .. } => tr.ins_cmd_duplicate,
            Kind::NewInsight { .. } => return tr.ins_cmd_new_insight.trim_end_matches('…').to_string(),
            Kind::NewFlow { from_model: None, .. } => return crate::ui_text::ide("New Query…").trim_end_matches('…').to_string(),
            Kind::NewFlow { from_model: Some(_), .. } => crate::ui_text::ide("Convert to Query…"),
        };
        format!("{} — {}", what.trim_end_matches('…'), self.name)
    }

    /// Draws the dialog; answers what the person asked for.
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> Option<Request> {
        let mut open = true;
        let mut asked = None;
        let title = self.title(tr);
        crate::panels::fixed_dialog::show(ctx, title, 560.0, &mut open, |ui| asked = self.body(ui, tr));
        if !open {
            return Some(Request::Close);
        }
        asked
    }

    /// The dialog's body: what [`InsightDialog::show`] draws inside the window, and what the tests
    /// draw in a plain panel.
    pub fn body(&mut self, ui: &mut egui::Ui, tr: &Tr) -> Option<Request> {
        let mut asked = None;
        let dim = crate::theme::active().text_dim;
        let warn = crate::theme::active().warn;
        match &mut self.kind {
            Kind::Publish { validation, label, notes, reason, outcome } => match outcome {
                Some(Ok(done)) => {
                    let v = done.version.unwrap_or_default();
                    ui.label(egui::RichText::new(tr.ins_published.replacen("{}", &v.to_string(), 1)).strong());
                    ui.add_space(6.0);
                    for s in &done.steps {
                        ui.label(format!("✓ {} — {} ms", step_text(tr, s.name), s.ms));
                    }
                    for w in &done.warnings {
                        ui.label(egui::RichText::new(format!("⚠ {w}")).color(warn).small());
                    }
                    ui.add_space(8.0);
                    if btn(ui, true, tr.ins_btn_close).clicked() {
                        asked = Some(Request::Close);
                    }
                }
                _ => {
                    if let Some(Err(e)) = outcome {
                        ui.label(egui::RichText::new(e.as_str()).color(warn));
                        ui.add_space(6.0);
                    }
                    if !validation.errors.is_empty() {
                        ui.label(egui::RichText::new(tr.ins_errors).strong());
                        for e in &validation.errors {
                            ui.label(egui::RichText::new(format!("• {e}")).color(warn).small());
                        }
                        ui.add_space(6.0);
                    }
                    if !validation.warnings.is_empty() {
                        ui.label(egui::RichText::new(tr.ins_warnings).strong());
                        for w in &validation.warnings {
                            ui.label(egui::RichText::new(format!("• {w}")).color(dim).small());
                        }
                        ui.add_space(6.0);
                    }
                    egui::Grid::new("ins_publish_form").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label(tr.ins_label);
                        ui.add(egui::TextEdit::singleline(label).desired_width(f32::INFINITY));
                        ui.end_row();
                        ui.label(tr.ins_notes);
                        ui.add(egui::TextEdit::multiline(notes).desired_rows(3).desired_width(f32::INFINITY));
                        ui.end_row();
                        ui.label(tr.ins_reason);
                        ui.add(egui::TextEdit::singleline(reason).desired_width(f32::INFINITY));
                        ui.end_row();
                    });
                    ui.label(egui::RichText::new(tr.ins_publish_target).color(dim).small());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = validation.errors.is_empty();
                        if btn(ui, ok, tr.ins_btn_publish).clicked() {
                            asked = Some(Request::Publish { label: label.clone(), notes: notes.clone(), reason: reason.clone() });
                        }
                        if btn(ui, true, tr.ins_btn_cancel).clicked() {
                            asked = Some(Request::Close);
                        }
                    });
                }
            },
            Kind::History { versions, live, state, confirm_copy } => {
                if let Some(n) = *confirm_copy {
                    ui.label(tr.ins_confirm_copy.replacen("{}", &n.to_string(), 1));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if btn(ui, true, tr.ins_btn_copy).clicked() {
                            asked = Some(Request::CopyToDraft(n));
                        }
                        if btn(ui, true, tr.ins_btn_cancel).clicked() {
                            *confirm_copy = None;
                        }
                    });
                } else {
                    let can_restore = matches!(state, State::Published | State::Edited);
                    let can_copy = !matches!(state, State::Archived | State::Removed);
                    let development = live.get(DEVELOPMENT).copied();
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        egui::Grid::new("ins_history").num_columns(4).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                            for v in versions.iter() {
                                version_cells(ui, tr, v, live);
                                ui.horizontal(|ui| {
                                    let sound = v.verified.is_ok();
                                    if ui.add_enabled(sound, egui::Button::new(tr.ins_btn_open).small()).clicked() {
                                        asked = Some(Request::OpenVersion(v.number));
                                    }
                                    let restore = ui.add_enabled(sound && can_restore && development != Some(v.number), egui::Button::new(tr.ins_btn_restore_live).small());
                                    if restore.clicked() {
                                        asked = Some(Request::RestoreLive(v.number));
                                    }
                                    if ui.add_enabled(sound && can_copy, egui::Button::new(tr.ins_btn_copy).small()).clicked() {
                                        *confirm_copy = Some(v.number);
                                    }
                                    // With the version before it: what publishing it changed. The first, with the draft.
                                    let before = versions.iter().filter(|o| o.number < v.number && o.verified.is_ok()).map(|o| o.number).max();
                                    let compare = ui.add_enabled(sound, egui::Button::new(ide("Compare")).small());
                                    if compare.on_hover_text(ide("Shows what differs between this version and another, or the draft.")).clicked() {
                                        asked = Some(match before {
                                            Some(b) => Request::Compare { from: Some(b), to: Some(v.number) },
                                            None => Request::Compare { from: Some(v.number), to: None },
                                        });
                                    }
                                    let export = ui.add_enabled(sound, egui::Button::new(ide("Export…")).small());
                                    if export.on_hover_text(ide("Saves this version as a signed file that another project can import.")).clicked() {
                                        asked = Some(Request::Export(v.number));
                                    }
                                    let definition = ui.add_enabled(sound, egui::Button::new(ide("Definition…")).small());
                                    if definition.on_hover_text(ide("Saves what this version is made of, to read or compare: as JSON, or as XML when the file's name ends in .xml.")).clicked() {
                                        asked = Some(Request::Definition(v.number));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if btn(ui, true, tr.ins_btn_close).clicked() {
                        asked = Some(Request::Close);
                    }
                }
            }
            Kind::Compare { versions, from, to, result } => {
                let (mut a, mut b) = (*from, *to);
                ui.horizontal(|ui| {
                    side_choice(ui, "ins_compare_from", versions, &mut a);
                    ui.label("→");
                    side_choice(ui, "ins_compare_to", versions, &mut b);
                });
                if (a, b) != (*from, *to) {
                    // The same side chosen twice: the two change places.
                    asked = Some(if a == b { Request::Compare { from: *to, to: *from } } else { Request::Compare { from: a, to: b } });
                }
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
                    if result.differences.is_empty() {
                        ui.label(ide("Nothing differs."));
                    }
                    for d in &result.differences {
                        ui.label(egui::RichText::new(format!("{} · {}", change_text(d.change), difference_text(d))).strong());
                        for f in &d.fields {
                            let side = |t: &Option<String>| t.clone().unwrap_or_else(|| "—".into());
                            ui.label(egui::RichText::new(format!("    {}: {} → {}", f.path, side(&f.from), side(&f.to))).color(dim).small());
                        }
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, true, ide("Back")).clicked() {
                        asked = Some(Request::History);
                    }
                    if btn(ui, true, tr.ins_btn_close).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::Import { package, notes: Some(notes) } => {
                ui.label(egui::RichText::new(idef("Version {} is in the project, read-only, and is live on Development.", &[&package.info.number])).strong());
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for n in notes.iter() {
                        ui.add_space(4.0);
                        ui.label(format!("• {n}"));
                    }
                });
                ui.add_space(8.0);
                if btn(ui, true, tr.ins_btn_close).clicked() {
                    asked = Some(Request::Close);
                }
            }
            Kind::Import { package, notes: None } => {
                let info = &package.info;
                let line = VersionLine { number: info.number, info: Some(info.clone()), verified: Ok(()) };
                ui.label(egui::RichText::new(version_line(tr, &line)).strong());
                if !info.notes.is_empty() {
                    ui.label(&info.notes);
                }
                ui.add_space(8.0);
                ui.label(idef("Signed with the key {}", &[&package.signer]));
                ui.label(egui::RichText::new(ide("Ask the sender for their key: the Output panel shows it when they export. If it is another one, the file is not theirs.")).color(dim).small());
                ui.add_space(8.0);
                ui.label(egui::RichText::new(ide("An insight brings queries and programs that run with this project. Import it only from someone you trust.")).color(warn));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, true, ide("Import")).clicked() {
                        asked = Some(Request::Import);
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::Promote { live, versions, reason } => {
                ui.label(egui::RichText::new(tr.ins_promote_intro).color(dim).small());
                ui.add_space(6.0);
                egui::Grid::new("ins_promote").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for t in TARGETS {
                        ui.label(egui::RichText::new(target_text(tr, t)).strong());
                        match live.get(t).and_then(|n| versions.iter().find(|v| v.number == *n)) {
                            Some(v) => ui.label(version_line(tr, v)),
                            None => ui.label(live.get(t).map_or("—".to_string(), |n| format!("v{n}"))),
                        };
                        ui.end_row();
                    }
                    ui.label(tr.ins_reason);
                    ui.add(egui::TextEdit::singleline(reason).desired_width(f32::INFINITY));
                    ui.end_row();
                });
                ui.add_space(8.0);
                // A step moves the version the target before serves, when its files are sound and the
                // target serves another.
                let step = |to: &str, from: &str| -> Option<u32> {
                    let n = *live.get(from)?;
                    let sound = versions.iter().any(|v| v.number == n && v.verified.is_ok());
                    (sound && live.get(to) != Some(&n)).then_some(n)
                };
                ui.horizontal(|ui| {
                    for (to, from, text) in [(TEST, DEVELOPMENT, tr.ins_btn_promote_test), (PRODUCTION, TEST, tr.ins_btn_promote_production)] {
                        let n = step(to, from);
                        let shown = live.get(from).map_or("—".to_string(), |n| n.to_string());
                        if btn(ui, n.is_some(), &text.replacen("{}", &shown, 1)).clicked() {
                            if let Some(n) = n {
                                asked = Some(Request::Promote { target: to.to_string(), version: n, reason: reason.trim().to_string() });
                            }
                        }
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::Choose { reactivate, versions, choice } => {
                ui.label(if *reactivate { tr.ins_choose_reactivate } else { tr.ins_choose_restore });
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for v in versions.iter() {
                        ui.horizontal(|ui| {
                            let text = version_line(tr, v);
                            let r = ui.add_enabled(v.verified.is_ok(), egui::RadioButton::new(*choice == v.number, text));
                            if r.clicked() {
                                *choice = v.number;
                            }
                            if let Err(e) = &v.verified {
                                ui.label(egui::RichText::new("⚠").color(warn)).on_hover_text(tr.ins_changed_version.replacen("{}", e, 1));
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = if *reactivate { tr.ins_cmd_reactivate } else { tr.ins_cmd_restore_live };
                    let ok = versions.iter().any(|v| v.number == *choice && v.verified.is_ok());
                    if btn(ui, ok, label.trim_end_matches('…')).clicked() {
                        asked = Some(if *reactivate { Request::Reactivate(*choice) } else { Request::RestoreLive(*choice) });
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::ConfirmConvert => {
                ui.label(crate::ui_text::ide("Each query of this insight becomes a query of the project, with the same rows, fields and policies. The visuals and filters stay as they are, and so do the model and the published versions."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, true, crate::ui_text::ide("Convert")).clicked() {
                        asked = Some(Request::ConvertToQueries);
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::ConfirmDiscard { live } => {
                ui.label(tr.ins_confirm_discard.replacen("{}", &live.to_string(), 1));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, true, tr.ins_btn_discard).clicked() {
                        asked = Some(Request::Discard);
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::ConfirmDelete { versions } => {
                let list = if versions.is_empty() { "—".to_string() } else { versions.iter().map(|n| format!("v{n}")).collect::<Vec<_>>().join(", ") };
                ui.label(tr.ins_confirm_delete.replacen("{}", &self.name, 1).replacen("{}", &list, 1));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, true, tr.ins_btn_delete).clicked() {
                        asked = Some(Request::DeletePermanently);
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::NewInsight { name } => {
                ui.horizontal(|ui| {
                    ui.label(tr.ins_name);
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, !name.trim().is_empty(), tr.ins_btn_create).clicked() {
                        asked = Some(Request::Create(name.trim().to_string()));
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::NewFlow { name, label, from_model } => {
                use crate::ui_text::ide;
                let hint = if from_model.is_some() {
                    ide("The query reads the model's tables, joined as the model joins them, and gives its fields and policies under the same names. The model stays as it is.")
                } else {
                    ide("A query prepares data for the project's insights: its result is a table every insight can read, by the query's name.")
                };
                ui.label(egui::RichText::new(hint).color(dim).small());
                ui.add_space(6.0);
                egui::Grid::new("ins_new_flow").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(tr.ins_name);
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("clean_sales"));
                    ui.end_row();
                    ui.label(ide("Label"));
                    ui.add(egui::TextEdit::singleline(label).desired_width(f32::INFINITY));
                    ui.end_row();
                });
                let ok = cobolt_insight::model::is_logical_name(name.trim());
                if !name.trim().is_empty() && !ok {
                    ui.label(egui::RichText::new(ide("The name is letters, digits and _, starting with a letter.")).color(dim).small());
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, ok, tr.ins_btn_create).clicked() {
                        asked = Some(Request::CreateFlow { name: name.trim().to_string(), label: label.trim().to_string(), from_model: from_model.clone() });
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::Rename { name } => {
                ui.horizontal(|ui| {
                    ui.label(tr.ins_name);
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, !name.trim().is_empty(), tr.ins_cmd_rename.trim_end_matches('…')).clicked() {
                        asked = Some(Request::Rename(name.trim().to_string()));
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
            Kind::Duplicate { id, name } => {
                egui::Grid::new("ins_duplicate").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(tr.ins_name);
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label(tr.ins_new_id);
                    ui.add(egui::TextEdit::singleline(id).desired_width(f32::INFINITY));
                    ui.end_row();
                });
                let id_ok = cobolt_insight::state::is_insight_id(id.trim());
                if !id_ok {
                    ui.label(egui::RichText::new(tr.ins_bad_id).color(dim).small());
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if btn(ui, id_ok && !name.trim().is_empty(), tr.ins_cmd_duplicate.trim_end_matches('…')).clicked() {
                        asked = Some(Request::Duplicate { id: id.trim().to_string(), name: name.trim().to_string() });
                    }
                    if btn(ui, true, tr.ins_btn_cancel).clicked() {
                        asked = Some(Request::Close);
                    }
                });
            }
        }
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(e.as_str()).color(warn));
        }
        asked
    }
}

/// A dialog button. Test builds note where it was drawn, under its text.
fn btn(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let r = ui.add_enabled(enabled, egui::Button::new(text));
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(egui::Id::new(("ins_btn", text.to_string())), r.rect));
    r
}

/// A step's name as Publish lists it.
fn step_text(tr: &Tr, step: &str) -> &'static str {
    match step {
        "validate" => tr.ins_step_validate,
        "regenerate" => tr.ins_step_regenerate,
        "bundle" => tr.ins_step_bundle,
        "snapshot" => tr.ins_step_snapshot,
        "live pointer" => tr.ins_step_live,
        _ => tr.ins_step_other,
    }
}

/// `v3 · Q4 refresh · ana · 2026-12-10 14:20` (and `· live`).
fn version_line(tr: &Tr, v: &VersionLine) -> String {
    match &v.info {
        Some(i) => format!("v{} · {} · {} · {}", v.number, i.label, i.author, i.time.replace('T', " ").trim_end_matches('Z').get(..16).unwrap_or(&i.time)),
        None => format!("v{} · {}", v.number, tr.ins_unreadable),
    }
}

/// One side of a comparison: a version whose files are sound, or the draft.
fn side_choice(ui: &mut egui::Ui, id: &str, versions: &[VersionLine], side: &mut Option<u32>) {
    let text = |s: Option<u32>| match s {
        Some(n) => versions.iter().find(|v| v.number == n).and_then(|v| v.info.as_ref()).filter(|i| i.label != format!("v{n}")).map_or(format!("v{n}"), |i| format!("v{n} · {}", i.label)),
        None => ide("The draft").to_string(),
    };
    egui::ComboBox::from_id_salt(id).width(200.0).selected_text(text(*side)).show_ui(ui, |ui| {
        ui.selectable_value(side, None, text(None));
        for v in versions.iter().filter(|v| v.verified.is_ok()) {
            ui.selectable_value(side, Some(v.number), text(Some(v.number)));
        }
    });
}

fn change_text(change: Change) -> &'static str {
    match change {
        Change::Added => ide("Added"),
        Change::Removed => ide("Taken out"),
        Change::Changed => ide("Changed"),
    }
}

/// What a difference is about, as a person names it.
fn difference_text(d: &Difference) -> String {
    let name = if d.name.is_empty() { &d.id } else { &d.name };
    match (d.area, &d.page) {
        (Area::Insight, _) => ide("The insight's own settings").to_string(),
        (Area::Theme, _) => ide("The theme and the page background").to_string(),
        (Area::Visual, Some(page)) => idef("The visual “{}”, on the page “{}”", &[name, page]),
        (Area::Visual, None) | (Area::Page, _) => idef("The page “{}”", &[name]),
        (Area::InsightQuery | Area::Query, _) => idef("The query “{}”", &[name]),
        (Area::Filter, _) => idef("The filter “{}”", &[name]),
        (Area::Model, _) => ide("The model").to_string(),
        (Area::Source, _) => idef("The data source “{}”", &[name]),
        (Area::Reference, _) => idef("The reference table “{}”", &[name]),
    }
}

fn version_cells(ui: &mut egui::Ui, tr: &Tr, v: &VersionLine, live: &BTreeMap<String, u32>) {
    let warn = crate::theme::active().warn;
    let mut head = format!("v{}", v.number);
    // `· live` where Development serves it, then each other target that serves it (M8).
    if live.get(DEVELOPMENT) == Some(&v.number) {
        head.push_str(&format!(" · {}", tr.ins_live_mark));
    }
    for t in [TEST, PRODUCTION] {
        if live.get(t) == Some(&v.number) {
            head.push_str(&format!(" · {}", target_text(tr, t)));
        }
    }
    ui.label(egui::RichText::new(head).strong());
    match &v.info {
        Some(i) => {
            let r = ui.label(&i.label);
            if !i.notes.is_empty() {
                r.on_hover_text(&i.notes);
            }
            ui.label(egui::RichText::new(format!("{} · {}", i.author, i.time.replace('T', " ").trim_end_matches('Z'))).small());
        }
        None => {
            ui.label(tr.ins_unreadable);
            ui.label("");
        }
    }
    if let Err(e) = &v.verified {
        ui.label(egui::RichText::new("⚠").color(warn)).on_hover_text(tr.ins_changed_version.replacen("{}", e, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_insight::state::Actor;

    const ME: &str = "ana";
    const NOW: &str = "2026-12-10T12:00:00Z";

    fn row(record: Option<StateFile>, draft_changed: bool) -> InsightRow {
        let state = record.as_ref().map_or(State::Created, |r| r.state);
        let live = record.as_ref().and_then(|r| r.live.get(DEVELOPMENT).copied());
        InsightRow { rel: "insights/x/insight.cins".into(), id: "x".into(), name: "X".into(), state, live, last_live: None, draft_changed, problem: None, on_model: false, record }
    }

    fn enabled(r: &InsightRow, me: &str) -> Vec<InsightAction> {
        menu(r, me, NOW, 90).into_iter().filter(|i| i.enabled()).map(|i| i.action).collect()
    }

    /// T28's Verify: every state, each command's enabled flag against the §3.1 table (with the
    /// §8.2 table authoritative where they differ, as the spec says).
    #[test]
    fn each_state_enables_the_commands_of_the_table() {
        use InsightAction::*;
        let a = Actor { who: ME, when: "2026-12-10T10:00:00Z" };
        let created = StateFile::create("x", &a);
        let edited_never = created.edit(&a).unwrap();
        let published = created.publish(&a, None).unwrap();
        let edited_live = published.edit(&a).unwrap();
        let archived = published.archive(&a, None).unwrap();
        let reopened = archived.reopen(&a).unwrap();
        let removed = archived.remove(&a, None).unwrap();
        let cases: Vec<(&str, InsightRow, Vec<InsightAction>)> = vec![
            ("no record yet", row(None, false), vec![OpenInStudio, Publish, Remove, Duplicate, Rename]),
            ("Created", row(Some(created.clone()), false), vec![OpenInStudio, Publish, Remove, Duplicate, Rename]),
            ("Edited, never published", row(Some(edited_never), false), vec![OpenInStudio, Publish, Archive, Remove, Duplicate, Rename]),
            ("Published", row(Some(published.clone()), false), vec![OpenInStudio, VersionHistory, RestoreLive, Promote, Archive, Duplicate, Rename]),
            ("Published, changed in an editor", row(Some(published.clone()), true), vec![OpenInStudio, Publish, Discard, VersionHistory, RestoreLive, Promote, Archive, Duplicate, Rename]),
            ("Edited · live", row(Some(edited_live), false), vec![OpenInStudio, Publish, Discard, VersionHistory, RestoreLive, Promote, Archive, Duplicate, Rename]),
            ("Archived", row(Some(archived), false), vec![OpenInStudio, VersionHistory, Reactivate, Reopen, Remove, Duplicate]),
            // §9.3: Restore to Production is open to any Edited insight, a reopened one too.
            ("Edited, reopened", row(Some(reopened), false), vec![OpenInStudio, Publish, VersionHistory, RestoreLive, Archive, Remove, Duplicate, Rename]),
            ("Removed", row(Some(removed.clone()), false), vec![VersionHistory, Restore, DeletePermanently]),
        ];
        for (name, r, want) in cases {
            assert_eq!(enabled(&r, ME), want, "{name}");
        }
        // Spec 118 T27: an insight on a model may be converted while its draft may be changed.
        let on_model = |record: &StateFile| InsightRow { on_model: true, ..row(Some(record.clone()), false) };
        assert_eq!(enabled(&on_model(&created), ME), vec![OpenInStudio, ConvertToQueries, Publish, Remove, Duplicate, Rename]);
        assert!(!enabled(&on_model(&removed), ME).contains(&ConvertToQueries));
        assert!(menu(&row(Some(created.clone()), false), ME, NOW, 90).iter().all(|i| i.action != ConvertToQueries), "not listed for one that reads queries");
        // M8: Promote stays enabled while a step remains, and says why once every target serves its version.
        let tested = published.promote(&a, TEST, 1, None).unwrap();
        assert!(enabled(&row(Some(tested.clone()), false), ME).contains(&Promote), "v1 can still go to Production");
        let everywhere = tested.promote(&a, PRODUCTION, 1, None).unwrap();
        let item = menu(&row(Some(everywhere), false), ME, NOW, 90).into_iter().find(|i| i.action == Promote).unwrap();
        assert_eq!(item.why, Some(Why::Rule(rules::PROMOTE_SAME)));
        // Only the owner may delete permanently.
        assert_eq!(enabled(&row(Some(removed), false), "bob"), vec![VersionHistory, Restore], "another person");
    }

    /// A disabled command says the rule, in the IDE's language.
    #[test]
    fn a_disabled_command_says_its_rule_in_every_language() {
        let a = Actor { who: ME, when: "2026-12-10T10:00:00Z" };
        let published = StateFile::create("x", &a).publish(&a, None).unwrap();
        let items = menu(&row(Some(published), false), ME, NOW, 90);
        let remove = items.iter().find(|i| i.action == InsightAction::Remove).unwrap();
        assert_eq!(remove.why, Some(Why::Rule(rules::REMOVE_LIVE)));
        for lang in crate::i18n::Language::ALL {
            let tr = lang.tr();
            let text = remove.why.as_ref().unwrap().text(&tr);
            assert!(!text.is_empty() && text != tr.ins_unreadable, "{lang:?}");
        }
        let created = menu(&row(None, false), ME, NOW, 90);
        let history = created.iter().find(|i| i.action == InsightAction::VersionHistory).unwrap();
        assert_eq!(history.why, Some(Why::NoVersions));
        // A record that cannot be trusted disables every command, saying why.
        let mut bad = row(None, false);
        bad.problem = Some("state.toml was edited outside the IDE".into());
        assert!(menu(&bad, ME, NOW, 90).iter().all(|i| matches!(&i.why, Some(Why::Problem(p)) if p.contains("edited"))));
    }

    /// Every rule of the state machine has its text.
    #[test]
    fn every_rule_has_a_text() {
        let tr = crate::i18n::Language::English.tr();
        for r in [
            rules::EDIT_READ_ONLY,
            rules::PUBLISH_FROM,
            rules::DISCARD_FROM,
            rules::DISCARD_NO_LIVE,
            rules::RESTORE_LIVE_FROM,
            rules::RESTORE_LIVE_UNKNOWN,
            rules::ARCHIVE_FROM,
            rules::REACTIVATE_FROM,
            rules::REOPEN_FROM,
            rules::REMOVE_LIVE,
            rules::REMOVE_FROM,
            rules::RESTORE_FROM,
            rules::RESTORE_EXPIRED,
            rules::DELETE_FROM,
            rules::DELETE_OWNER,
            rules::REMOVED_HIDDEN,
            rules::UNKNOWN_VERSION,
            rules::PROMOTE_FROM,
            rules::PROMOTE_TARGET,
            rules::PROMOTE_NOT_LIVE,
            rules::PROMOTE_SAME,
            rules::NO_TARGET,
        ] {
            assert_ne!(rule_text(&tr, r), tr.ins_unreadable, "{r}");
        }
    }

    /// The Publish dialog asks to publish only when validation passed; the confirmations and
    /// Duplicate answer what their buttons say.
    #[test]
    fn the_dialogs_ask_for_what_their_buttons_say() {
        let tr = crate::i18n::Language::English.tr();
        let run = |d: &mut InsightDialog, click: &str| -> Option<Request> {
            let ctx = egui::Context::default();
            let mut asked = None;
            let mut frame = |events: Vec<egui::Event>, asked: &mut Option<Request>| {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 700.0))), events, ..Default::default() };
                ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        if let Some(r) = d.body(ui, &tr) {
                            *asked = Some(r);
                        }
                    });
                })
                .textures_delta
                .clear();
            };
            frame(vec![], &mut asked);
            let rect: egui::Rect = ctx.data(|m| m.get_temp(egui::Id::new(("ins_btn", click.to_string())))).unwrap_or_else(|| panic!("no button {click}"));
            let p = rect.center();
            let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(p), b(true)], &mut asked);
            frame(vec![b(false)], &mut asked);
            asked
        };
        let invalid = Validation { errors: vec!["pages[0].visuals[0].measure: \"nope\" is not a field".into()], warnings: vec![] };
        let mut d = InsightDialog::new("x", "X", Kind::Publish { validation: invalid, label: "v2".into(), notes: String::new(), reason: String::new(), outcome: None });
        assert_eq!(run(&mut d, tr.ins_btn_publish), None, "an error keeps Publish disabled");
        let mut d = InsightDialog::new("x", "X", Kind::Publish { validation: Validation::default(), label: "v2".into(), notes: "n".into(), reason: String::new(), outcome: None });
        assert_eq!(run(&mut d, tr.ins_btn_publish), Some(Request::Publish { label: "v2".into(), notes: "n".into(), reason: String::new() }));
        let mut d = InsightDialog::new("x", "X", Kind::ConfirmDiscard { live: 2 });
        assert_eq!(run(&mut d, tr.ins_btn_discard), Some(Request::Discard));
        let mut d = InsightDialog::new("x", "X", Kind::ConfirmConvert);
        assert_eq!(d.title(&tr), "Convert to Queries — X");
        assert_eq!(run(&mut d, "Convert"), Some(Request::ConvertToQueries));
        let mut d = InsightDialog::new("x", "X", Kind::ConfirmDelete { versions: vec![2, 1] });
        assert_eq!(run(&mut d, tr.ins_btn_delete), Some(Request::DeletePermanently));
        let mut d = InsightDialog::new("x", "X", Kind::Duplicate { id: "../bad".into(), name: "Copy".into() });
        assert_eq!(run(&mut d, tr.ins_cmd_duplicate.trim_end_matches('…')), None, "a bad id keeps Duplicate disabled");
        let mut d = InsightDialog::new("x", "X", Kind::Duplicate { id: "x-copy".into(), name: "Copy".into() });
        assert_eq!(run(&mut d, tr.ins_cmd_duplicate.trim_end_matches('…')), Some(Request::Duplicate { id: "x-copy".into(), name: "Copy".into() }));
        // Promote (M8): each step moves the version the target before serves.
        let line = |number| VersionLine { number, info: None, verified: Ok(()) };
        let live: BTreeMap<String, u32> = [(DEVELOPMENT.to_string(), 2), (TEST.to_string(), 1)].into();
        let promote = |live: &BTreeMap<String, u32>| InsightDialog::new("x", "X", Kind::Promote { live: live.clone(), versions: vec![line(2), line(1)], reason: String::new() });
        assert_eq!(run(&mut promote(&live), "Promote v2 to Test"), Some(Request::Promote { target: TEST.into(), version: 2, reason: String::new() }));
        assert_eq!(run(&mut promote(&live), "Promote v1 to Production"), Some(Request::Promote { target: PRODUCTION.into(), version: 1, reason: String::new() }));
        let mut done = live.clone();
        done.insert(PRODUCTION.to_string(), 1);
        done.insert(TEST.to_string(), 2);
        assert_eq!(run(&mut promote(&done), "Promote v2 to Production"), Some(Request::Promote { target: PRODUCTION.into(), version: 2, reason: String::new() }));
        done.insert(PRODUCTION.to_string(), 2);
        assert_eq!(run(&mut promote(&done), "Promote v2 to Test"), None, "Test already serves v2");
        // Compare (M15): what differs is listed, and Back returns to Version History.
        let field = cobolt_project_tools::insight_compare::Field { path: "title".into(), from: Some("A".into()), to: None };
        let visual = Difference { area: Area::Visual, change: Change::Changed, name: "Sales".into(), id: "v1".into(), page: Some("Overview".into()), fields: vec![field] };
        assert_eq!(difference_text(&visual), "The visual “Sales”, on the page “Overview”");
        let result = Comparison { a: Some(1), b: None, differences: vec![visual] };
        let mut d = InsightDialog::new("x", "X", Kind::Compare { versions: vec![line(2), line(1)], from: Some(1), to: None, result });
        assert_eq!(d.title(&tr), "Compare versions — X");
        assert_eq!(run(&mut d, "Back"), Some(Request::History));
        // Import (M15): what the package holds and who signed it, then what to look at.
        let mut d = InsightDialog::new("x", "X", Kind::Import { package: Box::new(cobolt_project_tools::insight_package::testing::package("x", 3)), notes: None });
        assert_eq!(d.title(&tr), "Import Insight — X");
        assert_eq!(run(&mut d, "Import"), Some(Request::Import));
        assert_eq!(run(&mut d, tr.ins_btn_cancel), Some(Request::Close));
        if let Kind::Import { notes, .. } = &mut d.kind {
            *notes = Some(vec!["Add the connection.".into()]);
        }
        assert_eq!(run(&mut d, tr.ins_btn_close), Some(Request::Close));
        let mut d = InsightDialog::new("x", "X", Kind::ConfirmDiscard { live: 2 });
        assert_eq!(run(&mut d, tr.ins_btn_cancel), Some(Request::Close));
        assert!(d.title(&tr).ends_with("— X"));
        // New Flow and Convert to Flow (spec 118 T24): the same dialog; Convert carries the model.
        let mut d = InsightDialog::new("", "", Kind::NewFlow { name: "clean_sales".into(), label: String::new(), from_model: None });
        assert_eq!(d.title(&tr), "New Query");
        assert_eq!(run(&mut d, tr.ins_btn_create), Some(Request::CreateFlow { name: "clean_sales".into(), label: String::new(), from_model: None }));
        let model = Some("insights/models/sales.csem".to_string());
        let mut d = InsightDialog::new("", "sales", Kind::NewFlow { name: "sales_flow".into(), label: "Sales".into(), from_model: model.clone() });
        assert_eq!(d.title(&tr), "Convert to Query — sales");
        assert_eq!(run(&mut d, tr.ins_btn_create), Some(Request::CreateFlow { name: "sales_flow".into(), label: "Sales".into(), from_model: model }));
        let mut d = InsightDialog::new("", "sales", Kind::NewFlow { name: "Sales Flow".into(), label: String::new(), from_model: Some("m".into()) });
        assert_eq!(run(&mut d, tr.ins_btn_create), None, "not a flow's name");
    }
}
