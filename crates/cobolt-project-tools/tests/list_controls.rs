// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **`list_controls` through the coding-agent tools**: which controls a form, or every form, has, in
//! short rows. The same checks run on a Desktop (`.cfrm`), a Web (`.wcfrm`) and a Mobile (`.mcfrm`)
//! project made by `create_project`: every filter, the properties asked for, the limit, the count of what
//! was cut and the character budget that keeps an answer in one piece.
//!
//! Every test prints its figures (GOLDEN RULE #7): what was exercised, and how many rows came back.

use std::path::PathBuf;
use std::time::Instant;

use cobolt_forms::{Control, ControlType, Rect};
use cobolt_project_tools::tools::list_controls::{MAX_ANSWER_CHARS, MAX_VALUE_CHARS};
use cobolt_project_tools::{HeadlessHost, ProjectHost, ProjectTools};
use serde_json::{json, Value};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-list-controls-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn call(tools: &mut ProjectTools<impl ProjectHost>, name: &str, args: Value) -> Result<Value, String> {
    tools.call(name, &args)
}

fn control(id: &str, kind: ControlType, rect: (i32, i32, i32, i32), parent: Option<&str>) -> Control {
    let mut c = Control::new(id, kind, rect.0, rect.1);
    c.rect = Rect::new(rect.0, rect.1, rect.2, rect.3);
    c.parent = parent.map(str::to_owned);
    c
}

/// The first form's controls: 8, of 5 types, one hidden, one non-visual, one with a long Tooltip.
fn first_form_controls() -> Vec<Control> {
    let mut hidden = control("LBL-HIDDEN", ControlType::Label, (20, 140, 200, 24), None);
    hidden.visible = false;
    hidden.set_prop("Caption", "Hidden note");
    let mut title = control("LBL-TITLE", ControlType::Label, (20, 20, 200, 24), None);
    title.set_prop("Caption", "Customer");
    let mut save = control("BTN-SAVE", ControlType::Button, (20, 60, 100, 32), Some("PNL-MAIN"));
    save.set_prop("Caption", "Save");
    let mut cancel = control("BTN-CANCEL", ControlType::Button, (130, 60, 100, 32), Some("PNL-MAIN"));
    cancel.set_prop("Caption", "Cancel");
    let mut name = control("TXT-NAME", ControlType::TextBox, (20, 100, 200, 28), Some("PNL-MAIN"));
    name.set_prop("Text", "Ada");
    let mut notes = control("TXT-NOTES", ControlType::TextBox, (20, 180, 200, 28), None);
    notes.set_prop("Tooltip", "n".repeat(1000));
    vec![
        control("PNL-MAIN", ControlType::Panel, (10, 10, 400, 120), None),
        title,
        save,
        cancel,
        name,
        hidden,
        control("TMR-TICK", ControlType::Timer, (300, 10, 24, 24), None),
        notes,
    ]
}

/// The second form's controls: 3.
fn second_form_controls() -> Vec<Control> {
    let mut ok = control("BTN-OK", ControlType::Button, (10, 10, 80, 30), None);
    ok.set_prop("Caption", "OK");
    let mut help = control("BTN-HELP", ControlType::Button, (100, 10, 80, 30), None);
    help.set_prop("Caption", "Help");
    let mut info = control("LBL-INFO", ControlType::Label, (10, 50, 170, 20), None);
    info.set_prop("Caption", "Info");
    vec![ok, help, info]
}

/// The project's entry form, project-relative. A Web or Mobile project is created with one; a Desktop
/// project is created with none (the developer adds the first in the IDE), so one is written and added here.
fn entry_form(tools: &mut ProjectTools<impl ProjectHost>, folder: &std::path::Path, made: &Value) -> String {
    let view = cobolt_compiler::project_manifest_view(&folder.join(made["project"].as_str().unwrap())).unwrap();
    if let Some(first) = view.forms.first() {
        return first.clone();
    }
    let rel = "forms/main-form.cfrm".to_owned();
    std::fs::create_dir_all(folder.join("forms")).unwrap();
    let mut form = cobolt_forms::Form::new("MAIN-FORM", "Main", 400, 300);
    form.main_form = true;
    cobolt_forms::save_form(&form, &folder.join(&rel)).unwrap();
    call(tools, "add_to_project", json!({"path": rel})).unwrap();
    rel
}

struct Project {
    tools: ProjectTools<HeadlessHost>,
    folder: PathBuf,
    /// The two forms' project-relative paths.
    forms: [String; 2],
}

/// A project of the template's kind with two forms of known controls (11 in all).
fn project(tag: &str, template: &str) -> Project {
    let base = scratch(tag);
    let mut tools = ProjectTools::new(HeadlessHost::new(base.join("nothing-here"), "test"));
    let folder = base.join("Shop");
    let made = call(&mut tools, "create_project", json!({"folder": folder.to_string_lossy(), "name": "Shop", "template": template})).unwrap();
    let first = entry_form(&mut tools, &folder, &made);
    let ext = first.rsplit('.').next().unwrap().to_owned();
    let second = format!("{}/second-form.{ext}", first.rsplit_once('/').unwrap().0);

    let mut form = cobolt_forms::load_form(&folder.join(&first)).unwrap();
    form.controls = first_form_controls();
    cobolt_forms::save_form(&form, &folder.join(&first)).unwrap();
    form.name = "SECOND-FORM".into();
    form.main_form = false;
    form.controls = second_form_controls();
    cobolt_forms::save_form(&form, &folder.join(&second)).unwrap();
    call(&mut tools, "add_to_project", json!({"path": second})).unwrap();
    Project { tools, folder, forms: [first, second] }
}

fn ids(answer: &Value) -> Vec<String> {
    answer["controls"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
}

fn row<'a>(answer: &'a Value, id: &str) -> &'a Value {
    answer["controls"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("no row for {id}: {answer}"))
}

/// Everything `list_controls` promises, on the project of one kind.
fn exercise(kind: &str, template: &str) {
    let started = Instant::now();
    let mut p = project(kind, template);
    let [first, second] = p.forms.clone();
    let first_bytes = std::fs::read(p.folder.join(&first)).unwrap();
    let mut figures: Vec<String> = Vec::new();

    // Every form of the project, in the manifest's order; the default properties are the text a control shows.
    let all = call(&mut p.tools, "list_controls", json!({})).unwrap();
    assert_eq!((all["forms"].clone(), all["total"].clone(), all["returned"].clone()), (json!(2), json!(11), json!(11)), "{all}");
    assert!(all.get("truncated").is_none() && all.get("unreadable").is_none(), "nothing was cut: {all}");
    assert_eq!(all["project"], "Shop.project.toml", "every answer names its project");
    assert_eq!(ids(&all), ["PNL-MAIN", "LBL-TITLE", "BTN-SAVE", "BTN-CANCEL", "TXT-NAME", "LBL-HIDDEN", "TMR-TICK", "TXT-NOTES", "BTN-OK", "BTN-HELP", "LBL-INFO"]);
    assert_eq!(
        row(&all, "LBL-TITLE"),
        &json!({"form": first, "id": "LBL-TITLE", "type": "Label", "parent": null, "x": 20, "y": 20, "w": 200, "h": 24, "props": {"Caption": "Customer"}})
    );
    assert_eq!(row(&all, "BTN-SAVE")["parent"], "PNL-MAIN", "a control in a container names it");
    assert_eq!(row(&all, "BTN-SAVE")["form"], first.as_str());
    assert_eq!(row(&all, "BTN-OK")["form"], second.as_str());
    assert_eq!(row(&all, "TXT-NAME")["props"], json!({"Text": "Ada"}), "a TextBox shows its Text");
    assert_eq!(row(&all, "TMR-TICK")["props"], json!({}), "a control with neither property has none");
    assert_eq!((row(&all, "TMR-TICK")["x"].clone(), row(&all, "TMR-TICK")["w"].clone()), (json!(300), json!(24)), "a non-visual control is listed too");
    figures.push(format!("all forms: {} forms, {} controls", all["forms"], all["total"]));

    // One form.
    let one = call(&mut p.tools, "list_controls", json!({"path": first})).unwrap();
    assert_eq!((one["forms"].clone(), one["total"].clone()), (json!(1), json!(8)), "{one}");
    assert!(ids(&one).iter().all(|id| !["BTN-OK", "BTN-HELP", "LBL-INFO"].contains(&id.as_str())));
    let two = call(&mut p.tools, "list_controls", json!({"path": second})).unwrap();
    assert_eq!(ids(&two), ["BTN-OK", "BTN-HELP", "LBL-INFO"]);
    figures.push(format!("path: {} + {} controls", one["total"], two["total"]));

    // The type, in any case; a type no control has is an answer of none, a name that is no type is refused.
    let mut by_type = Vec::new();
    for (asked, expected) in [("Button", 4), ("button", 4), ("BUTTON", 4), ("Label", 3), ("TextBox", 2), ("Panel", 1), ("Timer", 1), ("DataGrid", 0)] {
        let a = call(&mut p.tools, "list_controls", json!({"type": asked})).unwrap();
        assert_eq!(a["total"], expected, "type {asked}: {a}");
        assert!(a["controls"].as_array().unwrap().iter().all(|r| r["type"].as_str().unwrap().eq_ignore_ascii_case(asked)));
        by_type.push(format!("{asked}={expected}"));
    }
    let both = call(&mut p.tools, "list_controls", json!({"type": "button", "path": second})).unwrap();
    assert_eq!(ids(&both), ["BTN-OK", "BTN-HELP"], "the filters combine");
    let slip = call(&mut p.tools, "list_controls", json!({"type": "Buton"})).unwrap_err();
    assert!(slip.contains("'buton' is not a control type"), "{slip}");
    figures.push(format!("type: {}", by_type.join(" ")));

    // The id: a part of it in any case, or a pattern for the whole.
    let part = call(&mut p.tools, "list_controls", json!({"id": "btn-"})).unwrap();
    assert_eq!(ids(&part), ["BTN-SAVE", "BTN-CANCEL", "BTN-OK", "BTN-HELP"]);
    let part_inside = call(&mut p.tools, "list_controls", json!({"id": "ave"})).unwrap();
    assert_eq!(ids(&part_inside), ["BTN-SAVE"], "a part matches inside the id");
    let glob_end = call(&mut p.tools, "list_controls", json!({"id": "*-SAVE"})).unwrap();
    assert_eq!(ids(&glob_end), ["BTN-SAVE"]);
    let glob_start = call(&mut p.tools, "list_controls", json!({"id": "btn-*"})).unwrap();
    assert_eq!(glob_start["total"], 4);
    let glob_one = call(&mut p.tools, "list_controls", json!({"id": "TXT-????"})).unwrap();
    assert_eq!(ids(&glob_one), ["TXT-NAME"], "? is one character: TXT-NOTES is one longer");
    let anchored = call(&mut p.tools, "list_controls", json!({"id": "BTN*SAV"})).unwrap();
    assert_eq!(anchored["total"], 0, "a pattern matches the whole id");
    figures.push(format!("id: btn-={} ave={} *-SAVE={} btn-*={} TXT-????={} BTN*SAV={}", part["total"], part_inside["total"], glob_end["total"], glob_start["total"], glob_one["total"], anchored["total"]));

    // Visible is the control's own flag.
    let hidden = call(&mut p.tools, "list_controls", json!({"visible": false})).unwrap();
    assert_eq!(ids(&hidden), ["LBL-HIDDEN"]);
    let shown = call(&mut p.tools, "list_controls", json!({"visible": true})).unwrap();
    assert_eq!(shown["total"], 10);
    assert!(!ids(&shown).contains(&"LBL-HIDDEN".to_owned()));
    let hidden_label = call(&mut p.tools, "list_controls", json!({"visible": false, "type": "Button"})).unwrap();
    assert_eq!(hidden_label["total"], 0, "the filters combine");
    let bad = call(&mut p.tools, "list_controls", json!({"visible": "yes"})).unwrap_err();
    assert!(bad.contains("'visible' is true or false"), "{bad}");
    figures.push(format!("visible: false={} true={}", hidden["total"], shown["total"]));

    // The properties asked for: the control's, in any case, Visible and Enabled from the control itself, the
    // columns every row has asked for in vain, and none at all.
    let asked = call(&mut p.tools, "list_controls", json!({"id": "BTN-SAVE", "props": ["Caption", "FontSize", "visible", "Enabled", "Width", "X", "NoSuchProperty"]})).unwrap();
    let props = row(&asked, "BTN-SAVE")["props"].as_object().unwrap().clone();
    assert_eq!(props["Caption"], "Save");
    assert!(props["FontSize"].is_number(), "a number stays a number: {props:?}");
    assert_eq!((props["visible"].clone(), props["Enabled"].clone()), (json!(true), json!(true)));
    let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["Caption", "Enabled", "FontSize", "visible"], "no Width, X or a property the control lacks");
    let lower = call(&mut p.tools, "list_controls", json!({"id": "BTN-SAVE", "props": "caption, Bold"})).unwrap();
    assert_eq!(row(&lower, "BTN-SAVE")["props"]["caption"], "Save", "a name in any case, as a comma list; the key is as asked");
    assert_eq!(row(&lower, "BTN-SAVE")["props"]["Bold"], json!(false), "a boolean stays one");
    let none = call(&mut p.tools, "list_controls", json!({"props": []})).unwrap();
    assert!(none["controls"].as_array().unwrap().iter().all(|r| r["props"] == json!({})));
    let enabled_only = call(&mut p.tools, "list_controls", json!({"props": ["Enabled"], "visible": false})).unwrap();
    assert_eq!(row(&enabled_only, "LBL-HIDDEN")["props"], json!({"Enabled": true}));
    assert!(call(&mut p.tools, "list_controls", json!({"props": [1]})).unwrap_err().contains("property names"));
    figures.push("props: by name (any case), as a list or a comma text, Visible and Enabled, none".to_owned());

    // The limit: the rows that fit, the total of what matched, and how many were left out.
    let cut = call(&mut p.tools, "list_controls", json!({"limit": 3})).unwrap();
    assert_eq!((cut["returned"].clone(), cut["total"].clone(), cut["truncated"].clone()), (json!(3), json!(11), json!(8)), "{cut}");
    assert_eq!(ids(&cut), ["PNL-MAIN", "LBL-TITLE", "BTN-SAVE"], "the first rows, in the form's order");
    assert!(cut["hint"].as_str().unwrap().contains("narrow"));
    let exact = call(&mut p.tools, "list_controls", json!({"limit": 11})).unwrap();
    assert!(exact.get("truncated").is_none(), "a limit that holds everything cuts nothing: {exact}");
    let floor = call(&mut p.tools, "list_controls", json!({"limit": 0})).unwrap();
    assert_eq!((floor["returned"].clone(), floor["truncated"].clone()), (json!(1), json!(10)), "a limit below 1 is 1");
    let filtered_cut = call(&mut p.tools, "list_controls", json!({"type": "Button", "limit": 1})).unwrap();
    assert_eq!((filtered_cut["total"].clone(), filtered_cut["truncated"].clone()), (json!(4), json!(3)), "the count is of what matched");
    figures.push(format!("limit 3: {} of {} rows, truncated {}", cut["returned"], cut["total"], cut["truncated"]));

    // A long text is cut, and the row says which.
    let long = call(&mut p.tools, "list_controls", json!({"id": "TXT-NOTES", "props": ["Tooltip"]})).unwrap();
    let r = row(&long, "TXT-NOTES");
    assert_eq!(r["props"]["Tooltip"].as_str().unwrap().chars().count(), MAX_VALUE_CHARS + 1, "the first {MAX_VALUE_CHARS} characters and an ellipsis");
    assert_eq!(r["clipped"], json!(["Tooltip"]));
    assert!(row(&call(&mut p.tools, "list_controls", json!({"id": "TXT-NAME", "props": ["Tooltip"]})).unwrap(), "TXT-NAME").get("clipped").is_none());
    figures.push(format!("clipped: Tooltip of 1000 characters answered as {}", MAX_VALUE_CHARS + 1));

    // A form that cannot be read is named in an all-forms answer and refused when asked for by itself.
    std::fs::write(p.folder.join(&second), "<Form name=\"SECOND-FORM\"").unwrap();
    let damaged = call(&mut p.tools, "list_controls", json!({})).unwrap();
    assert_eq!((damaged["forms"].clone(), damaged["total"].clone()), (json!(1), json!(8)), "{damaged}");
    assert_eq!(damaged["unreadable"], json!([{"form": second, "error": "the form cannot be loaded"}]));
    assert!(call(&mut p.tools, "list_controls", json!({"path": second})).unwrap_err().contains("cannot be loaded"));
    figures.push("a damaged form: named under unreadable, the other still listed".to_owned());

    // What is not a form, or not there, or not in the project.
    assert!(call(&mut p.tools, "list_controls", json!({"path": "webforms/none.wcfrm"})).unwrap_err().contains("does not exist"));
    assert!(call(&mut p.tools, "list_controls", json!({"path": "Shop.project.toml"})).unwrap_err().contains("is not a form"));
    assert!(call(&mut p.tools, "list_controls", json!({"path": "../outside.cfrm"})).is_err(), "a path outside the project is refused");
    assert!(call(&mut p.tools, "list_controls", json!({"path": 7})).unwrap_err().contains("'path' is text"));

    // Read-only: the form is the bytes it was, and nothing was generated.
    assert_eq!(std::fs::read(p.folder.join(&first)).unwrap(), first_bytes, "the form was not touched");
    assert!(!p.folder.join("generated").join("SECOND-FORM.cbl").exists());

    println!("list_controls ({kind}, {template}) in {:.0} ms:", started.elapsed().as_secs_f64() * 1000.0);
    for f in &figures {
        println!("  {f}");
    }
    let _ = std::fs::remove_dir_all(scratch(kind));
}

#[test]
fn a_desktop_project_lists_its_controls() {
    exercise("desktop", "desktop");
}

#[test]
fn a_web_project_lists_its_controls() {
    exercise("web", "web");
}

#[test]
fn a_mobile_project_lists_its_controls() {
    exercise("mobile", "android-phone");
}

/// A caller that asks for a long property of every control still gets one piece: the rows that fit in the
/// character budget, and the count of the others.
#[test]
fn an_answer_never_outgrows_the_budget_whatever_the_limit() {
    let base = scratch("budget");
    let mut tools = ProjectTools::new(HeadlessHost::new(base.join("nothing-here"), "test"));
    let folder = base.join("Big");
    let made = call(&mut tools, "create_project", json!({"folder": folder.to_string_lossy(), "name": "Big"})).unwrap();
    let form_path = folder.join(entry_form(&mut tools, &folder, &made));
    let mut form = cobolt_forms::load_form(&form_path).unwrap();
    form.controls = (0..400)
        .map(|i| {
            let mut c = control(&format!("LBL-{i:03}"), ControlType::Label, (10, 10 + i * 4, 100, 20), None);
            c.set_prop("Tooltip", "t".repeat(1000));
            c
        })
        .collect();
    cobolt_forms::save_form(&form, &form_path).unwrap();

    let started = Instant::now();
    let wide = call(&mut tools, "list_controls", json!({"props": ["Tooltip"], "limit": 2000})).unwrap();
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let returned = wide["returned"].as_u64().unwrap() as usize;
    let rows_chars: usize = wide["controls"].as_array().unwrap().iter().map(|r| r.to_string().len()).sum();
    assert_eq!(wide["total"], 400, "the total is of what matched, not of what fits");
    assert!(returned > 0 && returned < 400, "some rows fit and not all: {returned}");
    assert_eq!(wide["truncated"].as_u64().unwrap() as usize, 400 - returned);
    assert!(rows_chars <= MAX_ANSWER_CHARS, "{rows_chars} characters of rows against a budget of {MAX_ANSWER_CHARS}");
    assert!(wide.to_string().len() < MAX_ANSWER_CHARS + 1000, "the whole answer stays near the budget");
    assert_eq!(ids(&wide)[0], "LBL-000", "the first rows, in order");

    // The default properties are short: the default limit is what cuts, not the budget.
    let plain = call(&mut tools, "list_controls", json!({})).unwrap();
    assert_eq!((plain["returned"].clone(), plain["total"].clone(), plain["truncated"].clone()), (json!(200), json!(400), json!(200)), "the default limit is 200");

    println!(
        "list_controls budget: 400 controls with a 1000-character Tooltip each, props [Tooltip], limit 2000 -> {returned} rows in {rows_chars} characters (budget {MAX_ANSWER_CHARS}), truncated {}, {elapsed_ms:.0} ms; default limit: 200 of 400",
        wide["truncated"]
    );
    let _ = std::fs::remove_dir_all(base);
}

/// The tool is on offer to a client before a project is open, with every argument described.
#[test]
fn the_tool_is_listed_with_its_arguments() {
    let tools = ProjectTools::<HeadlessHost>::tool_list_with_project();
    let t = tools.iter().find(|t| t.name == "list_controls").expect("list_controls is served");
    let props = t.input_schema["properties"].as_object().unwrap();
    let mut names: Vec<&str> = props.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["id", "limit", "path", "project", "props", "type", "visible"]);
    assert!(t.input_schema.get("required").is_none(), "every argument is optional");
    assert!(t.description.as_deref().unwrap().ends_with("Read-only."));
    println!("list_controls: listed with {} arguments (project included), none required", names.len());
}
