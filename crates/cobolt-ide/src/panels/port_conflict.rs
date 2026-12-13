// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A run asks for another port when one it needs is taken** (operator, 2026-12-13).
//!
//! A Web or Mobile project's Run and Preview need two ports of this machine: the one the page is served on (the
//! project's `preview_port`) and the one its Backend listens on (`[server] listen` of `backend/backend.toml`, or the
//! port of a loopback Backend address). Run ▸ Start Backend needs the second. Before such a run starts, the IDE looks
//! at both; when another program holds one, the run waits and this dialog asks for a free port instead of starting a
//! page that can only say *Connecting to the server…*.
//!
//! - Each taken port is a row, with the next free port already typed in it; another can be typed, and the row says
//!   whether it is free.
//! - **Change and run** saves the new ports in the project's settings — the Backend's in `backend/backend.toml` and the
//!   address that names it, the page's in `preview_port` — and starts the run. The run uses them from then on.
//! - **Keep and run** is offered when the taken port is the one the project's Backend address names: what listens
//!   there may be this project's Backend, started outside the IDE, and the page then calls it (the behaviour before).
//! - **Cancel** starts nothing.
//!
//! A port the IDE itself holds for this run — the page it is serving, the Backend it runs — is not taken: the run
//! reuses or replaces it.

use cobolt_project_tools::web::devbackend::{self, DevBackendPlan};

/// What a port is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRole {
    /// The port the Preview serves the page on.
    Page,
    /// The port the project's Backend listens on.
    Backend,
}

/// A port a run needs that another program holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub role: PortRole,
    pub port: u16,
    /// The port is the one the project's Backend address names: keeping it is offered.
    pub named_in_address: bool,
}

/// The ports a run needs that another program holds. `page_port` is the page's (none for a run that serves no page);
/// `backend` is the Backend address the project names and `[server] listen`, for a project with a Backend. `ours`
/// answers whether the IDE itself holds a port for this run; `is_free` whether a port can be listened on.
pub fn find(
    page_port: Option<u16>,
    backend: Option<(&str, Option<&str>)>,
    ours: impl Fn(u16) -> bool,
    is_free: impl Fn(u16) -> bool,
) -> Vec<Conflict> {
    let available = |p: u16| ours(p) || is_free(p);
    let mut out = Vec::new();
    if let Some(port) = page_port.filter(|p| !available(*p)) {
        out.push(Conflict { role: PortRole::Page, port, named_in_address: false });
    }
    if let Some((url, listen)) = backend {
        match devbackend::plan(url, listen, available) {
            DevBackendPlan::Taken { url } => {
                if let Some(port) = devbackend::loopback_port_of(&url) {
                    out.push(Conflict { role: PortRole::Backend, port, named_in_address: true });
                }
            }
            DevBackendPlan::PortBusy { port } => out.push(Conflict { role: PortRole::Backend, port, named_in_address: false }),
            _ => {}
        }
    }
    out
}

/// The first free port after `port`, skipping `avoid` (a port another row already proposes). `None` when none of the
/// next 500 is free.
pub fn next_free(port: u16, avoid: &[u16], is_free: impl Fn(u16) -> bool) -> Option<u16> {
    (port.saturating_add(1)..=port.saturating_add(500)).find(|p| *p != port && !avoid.contains(p) && is_free(*p))
}

/// What the run waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingRun {
    /// Run, or the Preview: build, serve and show the page.
    Show,
    /// Run ▸ Start Backend.
    Backend,
}

/// The developer's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortAnswer {
    /// Save these ports in the project's settings, then run.
    Change(Vec<(PortRole, u16)>),
    /// Run with the ports as they are.
    Keep,
    /// Start nothing.
    Cancel,
}

struct Row {
    conflict: Conflict,
    text: String,
    /// What `text` reads as: a port that is free, one that is not, or not a port.
    state: TypedPort,
    /// `text` when `state` was worked out.
    checked: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TypedPort {
    Free(u16),
    Taken(u16),
    NotAPort,
}

/// The dialog of a run that waits for ports.
pub struct PortDialog {
    pub then: PendingRun,
    project: String,
    rows: Vec<Row>,
}

impl PortDialog {
    /// The dialog for `conflicts` of the project named `project`, each row proposing the next free port.
    pub fn new(then: PendingRun, project: &str, conflicts: Vec<Conflict>, is_free: impl Fn(u16) -> bool) -> Self {
        let mut proposed: Vec<u16> = conflicts.iter().map(|c| c.port).collect();
        let mut rows = Vec::new();
        for conflict in conflicts {
            let text = match next_free(conflict.port, &proposed, &is_free) {
                Some(p) => {
                    proposed.push(p);
                    p.to_string()
                }
                None => String::new(),
            };
            rows.push(Row { conflict, text, state: TypedPort::NotAPort, checked: "\u{0}".to_owned() });
        }
        Self { then, project: project.to_owned(), rows }
    }

    /// The ports as typed, when every row holds a free port and no two rows hold the same one.
    fn chosen(&self) -> Option<Vec<(PortRole, u16)>> {
        let mut out: Vec<(PortRole, u16)> = Vec::new();
        for r in &self.rows {
            let TypedPort::Free(p) = r.state else { return None };
            if out.iter().any(|(_, q)| *q == p) {
                return None;
            }
            out.push((r.conflict.role, p));
        }
        Some(out)
    }

    /// Read what each row holds again, when it changed since it was last read.
    fn check(&mut self, is_free: &dyn Fn(u16) -> bool) {
        for r in &mut self.rows {
            if r.checked == r.text {
                continue;
            }
            r.state = match r.text.trim().parse::<u16>() {
                Ok(p) if p != 0 && is_free(p) => TypedPort::Free(p),
                Ok(p) if p != 0 => TypedPort::Taken(p),
                _ => TypedPort::NotAPort,
            };
            r.checked = r.text.clone();
        }
    }

    /// Draw the dialog's body. `settings_unsaved`: Project Settings holds edits not saved yet, which a change would
    /// mix with this one, so changing waits for them.
    pub fn body(&mut self, ui: &mut egui::Ui, settings_unsaved: bool, is_free: &dyn Fn(u16) -> bool) -> Option<PortAnswer> {
        use crate::ui_text::{ide, idef};
        self.check(is_free);
        let theme = crate::theme::active();
        let mut answer = None;
        for r in &mut self.rows {
            let (project, port) = (&self.project, r.conflict.port);
            let said = match r.conflict.role {
                PortRole::Page => idef("The page of {} is served on port {}, and another program already uses it.", &[project, &port]),
                PortRole::Backend => idef("The Backend of {} listens on port {}, and another program already uses it.", &[project, &port]),
            };
            ui.add(egui::Label::new(said).wrap());
            if r.conflict.named_in_address {
                ui.add(egui::Label::new(egui::RichText::new(ide("If that is this project's Backend, started outside the IDE, keep the port: the page calls it.")).color(theme.text_dim)).wrap());
            }
            ui.horizontal(|ui| {
                ui.label(ide("Use port"));
                ui.add(egui::TextEdit::singleline(&mut r.text).desired_width(70.0));
                match r.state {
                    TypedPort::Free(_) => ui.colored_label(theme.accent, ide("free")),
                    TypedPort::Taken(_) => ui.colored_label(theme.error, ide("in use")),
                    TypedPort::NotAPort => ui.colored_label(theme.error, ide("not a port from 1 to 65535")),
                };
            });
            ui.add_space(8.0);
        }
        ui.add(egui::Label::new(egui::RichText::new(ide("The new port is saved in the project's settings, and every run uses it from now on.")).color(theme.text_dim)).wrap());
        if settings_unsaved {
            ui.colored_label(theme.warn, ide("Project Settings has changes not saved yet: save or cancel them first."));
        }
        ui.add_space(6.0);
        let chosen = self.chosen().filter(|_| !settings_unsaved);
        ui.horizontal(|ui| {
            if ui.add_enabled(chosen.is_some(), egui::Button::new(ide("Change and run"))).clicked() {
                answer = chosen.clone().map(PortAnswer::Change);
            }
            if self.rows.iter().all(|r| r.conflict.named_in_address) && ui.button(ide("Keep and run")).clicked() {
                answer = Some(PortAnswer::Keep);
            }
            if ui.button(ide("Cancel")).clicked() {
                answer = Some(PortAnswer::Cancel);
            }
        });
        answer
    }

    /// Draw the dialog over the IDE; closing it is [`PortAnswer::Cancel`].
    pub fn show(&mut self, ctx: &egui::Context, settings_unsaved: bool, is_free: &dyn Fn(u16) -> bool) -> Option<PortAnswer> {
        let mut open = true;
        let mut answer = None;
        crate::panels::fixed_dialog::show(ctx, crate::ui_text::ide("Port in use"), crate::panels::web_settings::CONFIRM_W, &mut open, |ui| {
            answer = self.body(ui, settings_unsaved, is_free);
        });
        if !open {
            answer = Some(PortAnswer::Cancel);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: u16 = 8443;

    fn free(p: u16) -> bool {
        p != HELD && p != 8444 && p != 28611
    }

    #[test]
    fn a_port_another_program_holds_is_a_conflict_and_one_the_ide_holds_is_not() {
        let none = |_| false;
        // The Backend address names the held port (PowerAnalyticsWeb, 2026-12-13): keeping it is offered.
        let found = find(Some(28611), Some(("ws://127.0.0.1:8443/ws", Some("127.0.0.1:8443"))), none, free);
        assert_eq!(
            found,
            [
                Conflict { role: PortRole::Page, port: 28611, named_in_address: false },
                Conflict { role: PortRole::Backend, port: 8443, named_in_address: true },
            ]
        );
        // No address: the port of backend.toml, which only the IDE starts a Backend on.
        assert_eq!(find(None, Some(("", Some("127.0.0.1:8443"))), none, free), [Conflict { role: PortRole::Backend, port: 8443, named_in_address: false }]);
        // The IDE serves the page and runs the Backend on those ports itself.
        let ours = |p| p == 28611 || p == 8443;
        assert!(find(Some(28611), Some(("ws://127.0.0.1:8443/ws", None)), ours, free).is_empty());
        // Another machine's Backend and free ports are no conflict.
        assert!(find(Some(28000), Some(("wss://api.example.com/ws", None)), none, free).is_empty());
        assert!(find(Some(28000), Some(("", Some("127.0.0.1:8450"))), none, free).is_empty());
    }

    #[test]
    fn each_row_proposes_the_next_free_port_and_no_two_rows_the_same() {
        let d = PortDialog::new(
            PendingRun::Show,
            "P",
            vec![Conflict { role: PortRole::Backend, port: 8442, named_in_address: false }, Conflict { role: PortRole::Page, port: 8443, named_in_address: false }],
            free,
        );
        let texts: Vec<&str> = d.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["8445", "8446"], "8443 and 8444 are held, 8445 went to the first row");
        assert_eq!(next_free(u16::MAX, &[], |_| true), None);
    }

    #[test]
    fn change_waits_for_a_free_port_in_every_row_and_two_distinct_ones() {
        let conflicts = vec![Conflict { role: PortRole::Backend, port: HELD, named_in_address: true }, Conflict { role: PortRole::Page, port: 28611, named_in_address: false }];
        let mut d = PortDialog::new(PendingRun::Show, "P", conflicts, free);
        d.check(&free);
        assert_eq!(d.chosen(), Some(vec![(PortRole::Backend, 8445), (PortRole::Page, 28612)]));
        d.rows[1].text = "8445".into();
        d.check(&free);
        assert_eq!(d.chosen(), None, "the same port twice");
        d.rows[1].text = "8444".into();
        d.check(&free);
        assert_eq!(d.rows[1].state, TypedPort::Taken(8444));
        assert_eq!(d.chosen(), None);
        d.rows[1].text = "0".into();
        d.check(&free);
        assert_eq!(d.rows[1].state, TypedPort::NotAPort);
    }

    #[test]
    fn the_dialog_reads_in_every_language() {
        use crate::i18n::Language;
        for lang in Language::ALL {
            let setup = || {
                let conflicts = vec![Conflict { role: PortRole::Backend, port: HELD, named_in_address: true }, Conflict { role: PortRole::Page, port: 28611, named_in_address: false }];
                PortDialog::new(PendingRun::Show, "PowerAnalyticsWeb", conflicts, free)
            };
            let texts = crate::ui_text::probe::texts(*lang, &setup, &|d: &mut PortDialog, ui, _| {
                d.body(ui, true, &free);
            });
            let all = texts.join("\n");
            assert!(all.contains("PowerAnalyticsWeb") && all.contains("8443") && all.contains("28611") && all.contains("8445"), "{lang:?}: {all}");
            if *lang != Language::English {
                for english in ["another program already uses it", "Change and run", "Keep and run", "Use port", "Project Settings has changes", "saved in the project"] {
                    assert!(!all.contains(english), "{lang:?} still says {english:?}: {all}");
                }
            }
        }
    }
}
