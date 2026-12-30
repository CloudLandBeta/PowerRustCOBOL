// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §11.2, T38: a Viewer whose `Source` is an `insight:` reference shows the insight's
//! draft in the form designer, by layout, and says why when it cannot. One test: the asset base
//! (the project folder the reference is read from) is process-global.

#![cfg(feature = "render")]

use cobolt_forms::containers::ActiveTabs;
use cobolt_forms::model::{Control, ControlType, PropValue, Rect as MRect};
use cobolt_forms::render::{FormState, RenderInput, RenderMode};
use egui::{pos2, Rect, Vec2};

const FORM: Vec2 = Vec2::new(900.0, 700.0);

struct Designer;
impl FormState for Designer {}

fn viewer(source: &str, layout: &str) -> Control {
    let mut c = Control::new("VWR-1", ControlType::Viewer, 40, 40);
    c.rect = MRect::new(40, 40, 800, 600);
    c.set_prop("Layout", PropValue::String(layout.into()));
    c.set_prop("Source", PropValue::String(source.into()));
    c
}

/// Every text the frame painted, joined.
fn painted(source: &str, layout: &str) -> String {
    let mut text = String::new();
    for (words, _) in texts(viewer(source, layout), false) {
        text.push_str(&words);
        text.push('\n');
    }
    text
}

/// The colors `source` is written in inside a Viewer whose background is `face`, its toolbar left out.
fn inks_on(source: &str, layout: &str, face: &str) -> Vec<egui::Color32> {
    let mut c = viewer(source, layout);
    c.set_prop("BackgroundColor", PropValue::String(face.into()));
    c.set_prop("Transparency", PropValue::Int(0));
    texts(c, false).into_iter().filter(|(words, _)| words.contains("insight") || words.contains("\"id\"")).map(|(_, ink)| ink).collect()
}

/// Every text a running form's Viewer paints for `source`, whose program says `last_error`.
fn running(source: &str, last_error: &str) -> String {
    let mut c = viewer(source, "Web");
    c.set_prop("LastError", PropValue::String(last_error.into()));
    texts(c, true).into_iter().map(|(words, _)| words).collect::<Vec<_>>().join("\n")
}

/// Nothing is painted where the host's web view shows the page (BUG-055), and the summary is back without it.
#[test]
fn the_page_on_screen_has_nothing_painted_behind_it() {
    let project = tempfile::tempdir().unwrap();
    let folder = project.path().join("insights/sales-performance-2026");
    let version = folder.join("versions/v0001");
    std::fs::create_dir_all(&version).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights/insights/sales-performance-2026/insight.cins");
    std::fs::copy(example, version.join("insight.cins")).unwrap();
    let mut c = viewer("insight:sales-performance-2026", "Web");
    c.set_prop("InsightVersion", PropValue::String("1".into()));
    let folder_of = cobolt_forms::viewer_insight::insight_reference("insight:sales-performance-2026").unwrap().unwrap().version_folder(1);
    assert!(project.path().join(&folder_of).join("insight.cins").is_file(), "the version's folder is {folder_of}");
    for on_screen in [false, true] {
        let ctx = egui::Context::default();
        if on_screen {
            cobolt_forms::paint::set_insight_pages_on_screen(&ctx, ["VWR-1".to_string()].into());
        }
        let _files = cobolt_forms::assets::thread_base(project.path());
        let said: String = texts_in(&ctx, c.clone()).into_iter().map(|(words, _)| words + "\n").collect();
        assert_eq!(said.contains("Sales performance 2026"), !on_screen, "{said}");
    }
}

/// Every text the frame painted, and its first color; in a `running` form or on the designer's canvas.
fn texts(control: Control, running: bool) -> Vec<(String, egui::Color32)> {
    let ctx = egui::Context::default();
    if running {
        cobolt_forms::paint::set_running_form(&ctx);
    }
    texts_in(&ctx, control)
}

fn texts_in(ctx: &egui::Context, control: Control) -> Vec<(String, egui::Color32)> {
    let controls = [control];
    let active = ActiveTabs::new();
    let mut text = Vec::new();
    // Two frames: the first lays the fonts out, the second paints for real.
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), FORM)), ..Default::default() };
        let mut full = ctx.run_ui(input, |root| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(root, |ui| {
                let inp = RenderInput {
                    css_final: None,
                    controls: &controls,
                    state: &Designer,
                    form_size: FORM,
                    glass: true,
                    mode: RenderMode::Interactive,
                    active_tabs: &active,
                    backdrop: Default::default(),
                };
                cobolt_forms::render::render_form(ui, &inp);
            });
        });
        fn walk(s: &egui::Shape, into: &mut Vec<(String, egui::Color32)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, into)),
                egui::Shape::Text(t) => {
                    let ink = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
                    into.push((t.galley.text().to_owned(), t.override_text_color.unwrap_or(ink)));
                }
                _ => {}
            }
        }
        text.clear();
        for cs in &full.shapes {
            walk(&cs.shape, &mut text);
        }
        full.textures_delta.clear();
    }
    text
}

#[test]
fn a_viewer_shows_the_insight_draft_by_layout_and_says_why_when_it_cannot() {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights");
    assert!(project.join("insights/sales-performance-2026/insight.cins").is_file());
    cobolt_forms::assets::set_base(&project);

    // Web: the page the reference names, its visuals, and that the player draws it at run time.
    let web = painted("insight:sales-performance-2026#regions", "Web");
    for needle in ["Sales performance 2026", "Regions & channels", "page 2 of 2", "draft", "Revenue by region and channel", "gauge"] {
        assert!(web.contains(needle), "Web shows `{needle}`:\n{web}");
    }
    assert!(!web.contains("Revenue vs target"), "only the page asked for: {web}");
    // No page: the first; a pinned version is named.
    let first = painted("insight:sales-performance-2026@3", "Web");
    assert!(first.contains("Overview") && first.contains("page 1 of 2") && first.contains("version 3: that version was never published"), "{first}");

    // Nothing is published here, and it says so before the form is run.
    assert!(web.contains("Not published yet") && web.contains("choose Publish"), "{web}");

    // Print and Page: the page as a sheet.
    for layout in ["Print", "Page"] {
        let paper = painted("insight:sales-performance-2026#overview", layout);
        assert!(paper.contains("Sales performance 2026 — Overview") && paper.contains("Print layout of page 1 of 2"), "{layout}:\n{paper}");
        assert!(paper.contains("Revenue vs target"), "{layout}:\n{paper}");
    }

    // Raw: the definition itself.
    let raw = painted("insight:sales-performance-2026", "Raw");
    assert!(raw.contains("\"id\": \"sales-performance-2026\"") && raw.contains("\"pages\""), "Raw shows insight.cins:\n{raw}");

    // Streamed: not available, and why.
    let streamed = painted("insight:sales-performance-2026", "Streamed");
    assert!(streamed.contains("Streamed is not available for an insight"), "{streamed}");

    // What cannot be shown says why.
    let cases = [
        ("insight:no-such-insight", "has no insight \"no-such-insight\""),
        ("insight:sales-performance-2026#payroll", "has no page \"payroll\": its pages are overview, regions"),
        ("insight:Sales", "\"Sales\" is not an insight's id"),
        ("insight:sales-performance-2026@0", "\"@0\" is not a version"),
    ];
    for (source, why) in cases {
        let got = painted(source, "Web");
        println!("{source:<42} → {}", got.lines().find(|l| l.contains(why)).unwrap_or("(not found)"));
        assert!(got.contains(why), "{source}: {got}");
    }
    // On a dark face, what is said about an insight is light (BUG-052).
    for source in ["insight:no-such-insight", "insight:sales-performance-2026"] {
        let layout = if source.contains("no-such") { "Web" } else { "Raw" };
        let inks = inks_on(source, layout, "#36383EFF");
        assert!(!inks.is_empty() && inks.iter().all(|c| c.r() > 180), "{source}: {inks:?}");
    }

    // Once published, the note names the version a running form shows, without the form being opened again.
    let copy = tempfile::tempdir().unwrap();
    let folder = copy.path().join("insights/sales-performance-2026");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(project.join("insights/sales-performance-2026/insight.cins"), folder.join("insight.cins")).unwrap();
    cobolt_forms::assets::set_base(copy.path());
    let state = "format = 1\nid = \"sales-performance-2026\"\nowner = \"ana\"\nstate = \"published\"\nlast_version = 4\n\n[live]\ndevelopment = 4\n";
    std::fs::write(folder.join("state.toml"), state).unwrap();
    let live = painted("insight:sales-performance-2026", "Web");
    assert!(live.contains("it shows version 4 here") && !live.contains("Not published"), "{live}");

    // A running form draws no draft (BUG-054): it opens the version, or says why it cannot.
    let opening = running("insight:sales-performance-2026", "");
    assert!(!opening.contains("Sales performance") && !opening.contains("cannot"), "{opening}");
    let damaged = running("insight:sales-performance-2026", "version 4 of the insight is not shown: insight.wasm does not match its hash");
    assert!(damaged.contains("cannot show its insight: version 4") && !damaged.contains("Sales performance"), "{damaged}");
    std::fs::remove_file(folder.join("state.toml")).unwrap();
    let unpublished = running("insight:sales-performance-2026", "the insight has no live version");
    assert!(unpublished.contains("not published yet") && unpublished.contains("Then run the form again") && !unpublished.contains("Sales performance"), "{unpublished}");
    let unknown = running("insight:no-such-insight", "");
    assert!(unknown.contains("has no insight \"no-such-insight\""), "{unknown}");
    println!("Web, page 2:\n{}", web.lines().filter(|l| !l.trim().is_empty()).take(12).collect::<Vec<_>>().join("\n"));
}

/// A picture of PowerChat's preview form with its Viewer on the insight, as the designer draws it,
/// to look at: `PRC_T38_OUT=<dir> cargo test -p cobolt-forms --features render --test
/// a_viewer_shows_an_insight_source -- --ignored`.
#[test]
#[ignore = "writes pictures to look at"]
fn a_picture_of_the_designer() {
    let out = std::path::PathBuf::from(std::env::var("PRC_T38_OUT").expect("PRC_T38_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let form_file = root.join("examples/PowerChat/forms/preview-form.cfrm");
    for (layout, source, name) in [
        ("Web", "insight:sales-performance-2026#regions", "web.png"),
        ("Page", "insight:sales-performance-2026", "page.png"),
        ("Raw", "insight:sales-performance-2026", "raw.png"),
        ("Web", "insight:no-such-insight", "missing.png"),
    ] {
        let mut form = cobolt_forms::load_form(&form_file).expect("the form loads");
        let v = form.find_control_mut("Vwr-Doc").expect("the Viewer");
        v.set_prop("Source", PropValue::String(source.into()));
        v.set_prop("Layout", PropValue::String(layout.into()));
        cobolt_forms::assets::set_base(root.join("examples/PowerInsights"));
        let opts = cobolt_forms::snapshot::SnapshotOptions { scale: 1.0, ..Default::default() };
        let image = cobolt_forms::snapshot::render_form_image(&form, &opts);
        let png = cobolt_forms::raster::to_png(&image).unwrap();
        std::fs::write(out.join(name), png).unwrap();
        println!("{name}: {:?}", image.size);
    }
}
