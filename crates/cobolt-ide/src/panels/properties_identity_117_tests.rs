// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T66 — a Viewer's `InsightIdentity` is picked from the form's AwsCognito controls in the
//! Properties pane, in every language; a name that is none of them is shown, marked, not lost.

use cobolt_forms::{Control, ControlType, Form, PropValue};

use crate::i18n::Language;
use crate::panels::properties::{cognito_control_ids, PropertiesPanel};
use crate::ui_text::probe::texts;

fn form_with(identity: &str) -> (PropertiesPanel, Form) {
    let mut form = Form::new("F", "F", 800, 600);
    let mut viewer = Control::new("VWR-1", ControlType::Viewer, 10, 10);
    viewer.set_prop("Source", PropValue::String("insight:sales".into()));
    viewer.set_prop("InsightIdentity", PropValue::String(identity.into()));
    form.controls.push(viewer);
    form.controls.push(Control::new("COG-1", ControlType::AwsCognito, 0, 0));
    let mut panel = PropertiesPanel::new();
    panel.cognito_controls = cognito_control_ids(&form.controls);
    (panel, form)
}

fn drawn(identity: &str, lang: Language) -> Vec<String> {
    let make = || form_with(identity);
    texts(lang, &make, &|(panel, form), ui, tr| {
        let ctrl = form.controls[0].clone();
        let _ = panel.show(ui, form, Some(&ctrl), &[], tr);
    })
}

#[test]
fn the_form_s_cognito_controls_are_found_nested_or_not() {
    let mut panel = Control::new("PNL-1", ControlType::Panel, 0, 0);
    panel.children.push(Control::new("COG-2", ControlType::AwsCognito, 0, 0));
    let controls = vec![Control::new("COG-1", ControlType::AwsCognito, 0, 0), Control::new("BTN-1", ControlType::Button, 0, 0), panel];
    assert_eq!(cognito_control_ids(&controls), vec!["COG-1".to_string(), "COG-2".to_string()]);
}

#[test]
fn the_identity_row_shows_the_application_a_cognito_control_or_a_marked_stranger_in_each_language() {
    for &lang in Language::ALL {
        crate::ui_text::begin(lang);
        let application = crate::ui_text::tx("(the application)").to_owned();
        let stranger = crate::ui_text::txf("{} (not an AwsCognito control of this form)", &[&"TXT-9"]);
        crate::ui_text::begin(Language::English);
        if lang != Language::English {
            assert_ne!(application, "(the application)", "{lang:?}: no translation");
            assert!(!stranger.contains("not an AwsCognito"), "{lang:?}: no translation: {stranger}");
        }
        let has = |d: &[String], s: &str| d.iter().any(|t| t.contains(s));
        assert!(has(&drawn("", lang), &application), "{lang:?}: empty is the application");
        let named = drawn("cog-1", lang);
        assert!(has(&named, "cog-1") && !has(&named, &stranger), "{lang:?}: a control of the form: {named:?}");
        assert!(has(&drawn("TXT-9", lang), &stranger), "{lang:?}: a stranger is marked");
    }
}
