// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T50 — the model editor in the Main Pane: opening a semantic model there, drawing it, and doing
//! what it asks (save, edit as text, close).

use std::path::{Path, PathBuf};

use cobolt_project_tools::ProjectRoot;

use super::CoboltApp;
use crate::panels::model_editor::{ModelEditor, ModelEditorAction};
use crate::project_model::InsightList;

impl CoboltApp {
    /// Whether `path` is a model the editor opens: a `.csem` the project lists as a model (a published
    /// version's frozen copy is not one; it opens as read-only text).
    pub(super) fn is_model_file(&self, path: &Path) -> bool {
        let Some(dir) = self.project_dir() else { return false };
        let Ok(rel) = path.strip_prefix(&dir) else { return false };
        InsightList::of_path(&rel.to_string_lossy()) == Some(InsightList::Models)
    }

    /// Opens the model at `path` in the editor. A file that does not read as a model opens as text, with why.
    /// Answers whether the editor opened.
    pub(super) fn open_model_editor(&mut self, path: PathBuf) -> bool {
        if self.model_editor.as_ref().is_some_and(|e| e.path == path) {
            return true;
        }
        if self.model_editor.as_ref().is_some_and(|e| e.dirty()) {
            self.output.push_status(crate::ui_text::idef("{} has unsaved changes; save or revert them first", &[&self.model_editor.as_ref().map(|e| e.rel.clone()).unwrap_or_default()]));
            return true;
        }
        let (Some(dir), Some(manifest)) = (self.project_dir(), self.project_path.clone()) else { return false };
        let rel = path.strip_prefix(&dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let root = match ProjectRoot::open(&manifest) {
            Ok(r) => r,
            Err(e) => {
                self.output.push_status(e.to_string());
                return false;
            }
        };
        match ModelEditor::open(root, path, rel) {
            Ok(ed) => {
                self.model_editor = Some(ed);
                self.show_project_settings = false;
                self.sql_editor = None;
                self.inspect = None;
                self.indexed_inspect = None;
                self.asset_preview = None;
                true
            }
            Err(e) => {
                self.output.push_status(crate::ui_text::idef("Opened as text: {}", &[&e]));
                false
            }
        }
    }

    /// Draws the model editor and does what it asks.
    pub(super) fn show_model_editor(&mut self, panel_ui: &mut egui::Ui) {
        let ctx = panel_ui.ctx().clone();
        let card = crate::theme::glass_panel_frame(
            crate::aurora::pane_fill(crate::aurora::Pane::Main, ctx.global_style().visuals.panel_fill),
            self.current_theme(),
        );
        let mut action = ModelEditorAction::None;
        egui::CentralPanel::default().frame(card).show(panel_ui, |ui| {
            crate::aurora::glow_card(ui);
            if let Some(ed) = self.model_editor.as_mut() {
                action = ed.show(ui);
            }
        });
        match action {
            ModelEditorAction::None => {}
            ModelEditorAction::Close => self.model_editor = None,
            ModelEditorAction::EditAsText => {
                if let Some(ed) = self.model_editor.take() {
                    self.editor.open_file_ro(ed.path, false);
                }
            }
            ModelEditorAction::Save => self.save_model_editor(),
        }
    }

    /// Writes the model editor's draft, unless a text tab holds unsaved changes to the same file.
    pub(super) fn save_model_editor(&mut self) {
        let Some(ed) = self.model_editor.as_mut() else { return };
        if self.editor.tabs.iter().any(|t| t.path == ed.path && t.dirty) {
            ed.status = Some((crate::ui_text::ide("A text tab holds unsaved changes to this file: save or close it first.").to_string(), true));
            return;
        }
        match ed.save() {
            Ok(line) => {
                let path = ed.path.clone();
                ed.status = None;
                self.output.push_status(line);
                self.editor.reload_file(&path);
                self.project.refresh_insights();
            }
            Err(e) => ed.status = Some((e, true)),
        }
    }
}
