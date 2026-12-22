// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Add Outside Service…** (spec 118 T22): the dialog the *Outside Services* group of the project's *Visual Insights*
//! opens. It offers the connectors the product can write (`cobolt_project_tools::insight_connector`), one of them a
//! commented blank; the one chosen is written as `insights/reference/<name>.cconn` with the agents' `connector_add`
//! and opened in the editor, where the developer completes it. Nothing is sent by adding one.

use cobolt_project_tools::insight_connector::{Preset, PRESETS};

use crate::i18n::Tr;
use crate::ui_text::ide;

/// What the dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectorRequest {
    None,
    Close,
    Add(&'static Preset),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectorDialog {
    /// The preset chosen, by its place in [`PRESETS`].
    pub chosen: usize,
    /// Why the last Add failed.
    pub error: Option<String>,
}

/// A preset's name in the IDE's language.
pub fn title(p: &Preset) -> &'static str {
    match p.id {
        "gleif" => ide("GLEIF: a company's details from its LEI"),
        "nominatim" => ide("Nominatim: coordinates from an address, on your own server"),
        "claude_model" => ide("AI model: columns Claude works out from a text"),
        "local_model" => ide("AI model: the same, with Ollama on your own computer or server"),
        _ => ide("Blank: describe another service"),
    }
}

impl ConnectorDialog {
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> ConnectorRequest {
        let mut open = true;
        let mut asked = ConnectorRequest::None;
        crate::panels::fixed_dialog::show(ctx, ide("Add Outside Service"), 560.0, &mut open, |ui| asked = self.body(ui, tr));
        if !open {
            return ConnectorRequest::Close;
        }
        asked
    }

    /// The dialog's body, which the tests draw in a plain panel.
    pub fn body(&mut self, ui: &mut egui::Ui, tr: &Tr) -> ConnectorRequest {
        let mut asked = ConnectorRequest::None;
        let dim = crate::theme::active().text_dim;
        ui.label(
            egui::RichText::new(ide("An outside service receives the values a query's Enrich step looks up. The Backend asks it only when it refreshes the query, and keeps the answers. Its file opens in the editor; its key stays in an environment variable of the Backend."))
                .color(dim)
                .small(),
        );
        ui.add_space(8.0);
        for (i, p) in PRESETS.iter().enumerate() {
            ui.radio_value(&mut self.chosen, i, title(p));
        }
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(e.as_str()).color(crate::theme::active().warn));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(ide("Add")).clicked() {
                asked = ConnectorRequest::Add(&PRESETS[self.chosen.min(PRESETS.len() - 1)]);
            }
            if ui.button(tr.ins_btn_cancel).clicked() {
                asked = ConnectorRequest::Close;
            }
        });
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_has_its_own_name_in_the_ide() {
        crate::ui_text::begin(crate::i18n::Language::English);
        for p in PRESETS {
            assert_eq!(title(p), p.title);
        }
    }
}
