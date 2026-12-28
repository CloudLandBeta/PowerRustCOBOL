// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T39 (R19): **a Viewer showing an insight, by the rules every host shares**
//! (`viewer_door`, which the interpreter and the desktop runner both apply).
//!
//! A project with the insight `sales-performance-2026` published twice (version 2 live). A Viewer
//! side that keeps its properties and logs its events is driven the way a program drives it:
//! `Source` written, the insight methods called, `SaveAs`, `SaveAsPdf` and `Print` asked for, and
//! the record changed under it (archived; a published file changed). Each step's properties and
//! events are checked. One result block at the end.
//!
//! The assets anchor is process-wide, so this file holds one test.

use std::collections::HashMap;
use std::path::Path;

use cobolt_runtime::viewer_door::{self, ViewerSide, ViewerState};

const ID: &str = "sales-performance-2026";

/// A Viewer as the rules see it: its properties (seeded as a new control's) and the events raised.
struct Side {
    props: HashMap<String, String>,
    events: Vec<String>,
}

impl Side {
    fn new() -> Side {
        let c = cobolt_forms::Control::new("VWR-1", cobolt_forms::ControlType::Viewer, 0, 0);
        let props = c.properties.iter().map(|(k, v)| (k.to_ascii_uppercase(), v.as_str().to_string())).collect();
        Side { props, events: Vec::new() }
    }
    fn take_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.events)
    }
}

impl ViewerSide for Side {
    fn name(&self) -> &str {
        "VWR-1"
    }
    fn get(&self, prop: &str) -> String {
        self.props.get(&prop.to_ascii_uppercase()).cloned().unwrap_or_default()
    }
    fn get_opt(&self, prop: &str) -> Option<String> {
        self.props.get(&prop.to_ascii_uppercase()).cloned()
    }
    fn set(&mut self, prop: &str, value: String) {
        self.props.insert(prop.to_ascii_uppercase(), value);
    }
    fn put_quiet(&mut self, prop: &str, value: String) {
        self.props.insert(prop.to_ascii_uppercase(), value);
    }
    fn event(&mut self, name: &str) {
        self.events.push(name.to_string());
    }
    fn sign_in_connection(&self, _control: &str) -> Option<String> {
        None
    }
}

/// The program writes `Source`, as the interpreter's write hook hands it to the rules.
fn write_source(side: &mut Side, value: &str) {
    side.set("Source", value.to_string());
    viewer_door::written(side, "Source", value);
}

fn call(state: &mut ViewerState, side: &mut Side, m: &str, args: &[&str]) {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let known = viewer_door::method(state, side, m, &args);
    assert!(known.is_some(), "{m} is a Viewer method");
}

fn definition(name: &str) -> String {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../cobolt-insight/tests/fixtures/sales-performance-2026.cins")).unwrap();
    text.replacen("\"name\": \"Sales performance 2026\"", &format!("\"name\": \"{name}\""), 1)
}

#[test]
fn a_viewer_shows_an_insight_by_the_shared_rules() {
    let root = std::env::temp_dir().join(format!("prc-t39-door-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    // Its queries have no field here: each visual prints saying what it needs, and nothing is asked of a Backend.
    let mut page_document = cobolt_insight::player::PlayerDoc::new(&serde_json::from_str(&definition("Sales performance 2026")).unwrap(), &Default::default());
    page_document.fields = page_document.insight.pages.iter().flat_map(|p| &p.visuals).map(|v| (v.query.clone(), Vec::new())).collect();
    cobolt_insight::version::testing::publish_with(&root, ID, &[&definition("Sales performance 2026"), &definition("Sales performance 2026 (Q4)")], &[("bundle/insight.json".into(), page_document.to_json().into_bytes())]).unwrap();
    cobolt_forms::assets::set_base(&root);

    let mut checks: Vec<(String, bool)> = Vec::new();
    let mut check = |what: &str, ok: bool, seen: String| {
        println!("  {} {what}: {seen}", if ok { "pass" } else { "FAIL" });
        checks.push((what.to_string(), ok));
    };
    // ── T40: a form opened with an insight designed on its Viewer opens the live version, as a
    // write would; a document or no source is left to the host, and a loaded Viewer is left alone ──
    let mut designed = Side::new();
    designed.put_quiet("Source", format!("insight:{ID}"));
    viewer_door::designed(&mut designed);
    let ev = designed.take_events();
    check(
        "a designed insight: source opens version 2 when the form opens",
        designed.get("InsightVersion") == "2" && designed.get("Format") == "Insight" && ev == ["onLoadProgress", "onLoaded"],
        format!("version {} format {} events {ev:?}", designed.get("InsightVersion"), designed.get("Format")),
    );
    viewer_door::designed(&mut designed);
    check("…and only once", designed.take_events().is_empty(), String::new());
    let mut document = Side::new();
    document.put_quiet("Source", "data/report.pdf".into());
    viewer_door::designed(&mut document);
    check("a designed document is the host's to draw", document.take_events().is_empty() && document.get("_LoadedSource").is_empty(), document.get("LastError"));

    let mut state = ViewerState::default();
    let mut side = Side::new();

    // ── Source: the live version, at the page named; Page becomes Web ──
    write_source(&mut side, &format!("insight:{ID}#regions"));
    let ev = side.take_events();
    check(
        "Source insight:…#regions loads version 2 at page 2, Format Insight, Layout Web",
        side.get("Format") == "Insight"
            && side.get("InsightVersion") == "2"
            && side.get("View1InsightVersion") == "2"
            && side.get("Page") == "2"
            && side.get("Layout") == "Web"
            && side.get("_PageCount") == "2"
            && ev == ["onLoadProgress", "onLoaded"],
        format!("format {} version {} page {} layout {} events {ev:?}", side.get("Format"), side.get("InsightVersion"), side.get("Page"), side.get("Layout")),
    );

    // ── InsightGoToPage by id and by name; an unknown page lists the pages ──
    call(&mut state, &mut side, "INSIGHTGOTOPAGE", &["overview"]);
    let p1 = side.get("Page");
    call(&mut state, &mut side, "INSIGHTGOTOPAGE", &["Regions & channels"]);
    let p2 = side.get("Page");
    call(&mut state, &mut side, "INSIGHTGOTOPAGE", &["payroll"]);
    let ev = side.take_events();
    check(
        "InsightGoToPage: overview → 1, its name → 2, payroll refused with the pages",
        p1 == "1" && p2 == "2" && side.get("Page") == "2" && ev == ["onError"] && side.get("LastError").contains("its pages are overview, regions"),
        format!("{p1} {p2} {:?} {ev:?}", side.get("LastError")),
    );

    // ── Filters: slicer values, replaced on the same field, never SQL; cleared ──
    call(&mut state, &mut side, "INSIGHTSETFILTER", &["region", "South"]);
    call(&mut state, &mut side, "INSIGHTSETFILTER", &["channel", "Web"]);
    call(&mut state, &mut side, "INSIGHTSETFILTER", &["region", "x' OR '1'='1"]);
    let filters = side.get("InsightFilters");
    let ev = side.take_events();
    check(
        "InsightSetFilter ×3: one slicer per field, the value a value, onInsightFilterChanged each time",
        filters == r#"{"slicers":[{"field":"channel","values":["Web"]},{"field":"region","values":["x' OR '1'='1"]}]}"# && side.get("View1InsightFilters") == filters && ev.len() == 3 && ev.iter().all(|e| e == "onInsightFilterChanged"),
        format!("{filters:?} {ev:?}"),
    );
    side.set("View1InsightSelection", r#"{"visual":"v-line","values":["Mar","Apr"],"brushed":true}"#.into());
    call(&mut state, &mut side, "INSIGHTCLEARFILTERS", &[]);
    let ev = side.take_events();
    check(
        "InsightClearFilters: filters and selection cleared, one event for each",
        side.get("InsightFilters").is_empty() && side.get("View1InsightSelection").is_empty() && ev == ["onInsightFilterChanged", "onInsightSelectionChanged"],
        format!("{ev:?}"),
    );
    call(&mut state, &mut side, "INSIGHTCLEARFILTERS", &[]);
    check("InsightClearFilters with nothing set raises nothing", side.take_events().is_empty(), String::new());

    // ── Ask and Export say why not ──
    call(&mut state, &mut side, "INSIGHTASK", &["best region?"]);
    let off = side.get("LastError");
    side.set("View1InsightAskBar", "true".into());
    call(&mut state, &mut side, "INSIGHTASK", &["best region?"]);
    let later = side.get("LastError");
    call(&mut state, &mut side, "INSIGHTEXPORT", &["CSV", "out.csv"]);
    let not_listed = side.get("LastError");
    side.set("View1InsightAllowExport", "CSV,PDF".into());
    call(&mut state, &mut side, "INSIGHTEXPORT", &["xlsx", "out.xlsx"]);
    let unknown = side.get("LastError");
    let ev = side.take_events();
    check(
        "InsightAsk and InsightExport raise onError with their reason",
        off.contains("InsightAskBar") && later.contains("takes no questions") && not_listed.contains("does not list CSV") && unknown.contains("\"xlsx\"") && ev == ["onError"; 4],
        format!("{off:?} / {later:?} / {not_listed:?} / {unknown:?} {ev:?}"),
    );
    let exported = root.join("page.csv");
    call(&mut state, &mut side, "INSIGHTEXPORT", &["csv", exported.to_str().unwrap()]);
    let ev = side.take_events();
    check(
        "InsightExport of a page whose visuals can show no data says why and writes no file",
        ev == ["onError"] && side.get("LastError").contains("not a field of its query") && !exported.exists(),
        format!("{ev:?} {:?}", side.get("LastError")),
    );

    // ── SaveAs refused; SaveAsPdf writes the current page; Print stages it for the OS ──
    call(&mut state, &mut side, "SAVEAS", &["copy.cins"]);
    let refused = side.get("LastError");
    let ev_saveas = side.take_events();
    let pdf = root.join("page.pdf");
    call(&mut state, &mut side, "SAVEASPDF", &[pdf.to_str().unwrap()]);
    let ev_pdf = side.take_events();
    let bytes = std::fs::read(&pdf).unwrap_or_default();
    let sheets = side.get("PrintedSheets");
    call(&mut state, &mut side, "PRINT", &[]);
    let request = side.get(viewer_door::PRINT_REQUEST);
    check(
        "SaveAs refused naming SaveAsPdf; SaveAsPdf writes a PDF and PrintedSheets; Print hands a PDF to the OS",
        refused.contains("SaveAsPdf") && ev_saveas == ["onError"] && bytes.starts_with(b"%PDF") && ev_pdf == ["onSaveComplete"] && sheets.parse::<u32>().is_ok_and(|n| n >= 1) && request.ends_with(".pdf"),
        format!("{refused:?} {ev_saveas:?}; pdf {} bytes, {ev_pdf:?}, sheets {sheets}; print {request:?}; {:?}", bytes.len(), side.get("LastError")),
    );
    side.set(viewer_door::PRINT_REQUEST, String::new());

    // ── The toolbar's own Print and Save As buttons do the same as the methods (BUG-041) ──
    side.take_events();
    viewer_door::input(&state, &mut side, viewer_door::PRINT_ASK, "1");
    let request = side.get(viewer_door::PRINT_REQUEST);
    let printed = std::fs::read(&request).unwrap_or_default();
    viewer_door::input(&state, &mut side, viewer_door::SAVE_AS_ASK, "1");
    let name = side.get(viewer_door::SAVE_AS_REQUEST);
    let saved = root.join("toolbar.pdf");
    viewer_door::input(&state, &mut side, viewer_door::SAVE_AS_ANSWER, saved.to_str().unwrap());
    let ev = side.take_events();
    check(
        "the toolbar's Print hands the page's PDF to the OS, and its Save As proposes a PDF and writes it",
        printed.starts_with(b"%PDF") && name == format!("{ID}-regions.pdf") && std::fs::read(&saved).unwrap_or_default().starts_with(b"%PDF") && ev == ["onSaveComplete"],
        format!("print {request:?}, save {name:?}, {ev:?}, {:?}", side.get("LastError")),
    );
    side.set(viewer_door::PRINT_REQUEST, String::new());

    // ── The page's own Print or save as PDF button: its PDF, opened by the system; no event unless it fails ──
    viewer_door::input(&state, &mut side, viewer_door::PDF_ASK, "1");
    let opened = std::fs::read(side.get(viewer_door::PDF_REQUEST)).unwrap_or_default();
    viewer_door::input(&state, &mut side, viewer_door::PDF_ANSWER, "1");
    let done = (side.take_events(), side.get(viewer_door::PDF_REQUEST));
    viewer_door::input(&state, &mut side, viewer_door::PDF_ANSWER, "");
    let failed = side.take_events();
    check(
        "the page's Print or save as PDF button opens its PDF and raises onError only when that failed",
        opened.starts_with(b"%PDF") && done == (vec![], String::new()) && failed == ["onError"],
        format!("{} bytes, {done:?}, {failed:?}", opened.len()),
    );
    call(&mut state, &mut side, "SHARE", &[]);
    let ev = side.take_events();
    check("Share refused while InsightAllowShare is off", ev == ["onError"] && side.get("LastError").contains("InsightAllowShare"), side.get("LastError"));

    // ── A pinned version; then refresh to a newer live version ──
    write_source(&mut side, &format!("insight:{ID}@1#overview"));
    let pinned = side.get("InsightVersion");
    side.take_events();
    write_source(&mut side, &format!("insight:{ID}"));
    side.take_events();
    call(&mut state, &mut side, "INSIGHTGOTOPAGE", &["regions"]);
    cobolt_insight::version::make_writable(&root.join("insights"));
    let _ = std::fs::remove_dir_all(&root.join("insights").join(ID));
    cobolt_insight::version::testing::publish(&root, ID, &[&definition("a"), &definition("b"), &definition("c")]).unwrap();
    call(&mut state, &mut side, "INSIGHTREFRESH", &[]);
    let ev = side.take_events();
    check(
        "@1 shows version 1; InsightRefresh opens version 3 on the same page and raises onInsightVersionChanged",
        pinned == "1" && side.get("InsightVersion") == "3" && side.get("Page") == "2" && ev == ["onInsightVersionChanged"],
        format!("pinned {pinned}, now {} page {} {ev:?}", side.get("InsightVersion"), side.get("Page")),
    );
    call(&mut state, &mut side, "INSIGHTREFRESH", &[]);
    check("InsightRefresh with nothing new raises nothing", side.take_events().is_empty(), String::new());

    // ── Archived: once ──
    cobolt_insight::version::testing::archive(&root, ID).unwrap();
    call(&mut state, &mut side, "INSIGHTREFRESH", &[]);
    call(&mut state, &mut side, "INSIGHTREFRESH", &[]);
    let ev = side.take_events();
    check("InsightRefresh on an archived insight raises onInsightArchived once", ev == ["onInsightArchived"], format!("{ev:?}"));

    // ── Refusals that leave what was shown: archived, tampered, Streamed, a bad reference ──
    let mut refusals = Vec::new();
    let mut fresh = Side::new();
    write_source(&mut fresh, &format!("insight:{ID}"));
    refusals.push(("archived", fresh.get("LastError"), fresh.take_events(), fresh.get("Source")));
    cobolt_insight::version::make_writable(&root.join("insights"));
    let _ = std::fs::remove_dir_all(&root.join("insights").join(ID));
    cobolt_insight::version::testing::publish(&root, ID, &[&definition("a")]).unwrap();
    let v1 = root.join("insights").join(ID).join("versions/v0001");
    cobolt_insight::version::make_writable(&v1);
    std::fs::write(v1.join("insight.cins"), definition("changed by hand")).unwrap();
    write_source(&mut fresh, &format!("insight:{ID}"));
    refusals.push(("tampered", fresh.get("LastError"), fresh.take_events(), fresh.get("Source")));
    write_source(&mut fresh, "insight:Sales");
    refusals.push(("bad id", fresh.get("LastError"), fresh.take_events(), fresh.get("Source")));
    write_source(&mut fresh, &format!("insight:{ID}@9"));
    refusals.push(("@9", fresh.get("LastError"), fresh.take_events(), fresh.get("Source")));
    write_source(&mut fresh, "insight:nothing-here");
    refusals.push(("no insight", fresh.get("LastError"), fresh.take_events(), fresh.get("Source")));
    cobolt_insight::version::make_writable(&root.join("insights"));
    let _ = std::fs::remove_dir_all(&root.join("insights").join(ID));
    cobolt_insight::version::testing::publish(&root, ID, &[&definition("a")]).unwrap();
    let mut streamed = Side::new();
    streamed.set("Layout", "Streamed".into());
    write_source(&mut streamed, &format!("insight:{ID}"));
    refusals.push(("Streamed", streamed.get("LastError"), streamed.take_events(), streamed.get("Source")));
    for (what, why, ev, source) in &refusals {
        println!("    {what:<10} → {why} (events {ev:?}, Source {source:?})");
    }
    let reason = |i: usize, needle: &str| refusals[i].1.contains(needle) && refusals[i].2 == ["onError"] && refusals[i].3.is_empty();
    check(
        "Refused with onError, the Source put back: archived, a changed file named, a bad id, an unpublished version, a missing insight, Streamed",
        reason(0, "is Archived") && reason(1, "insight.cins was modified after the version was published") && reason(2, "is not an insight's id") && reason(3, "no version 9") && reason(4, "has no insight \"nothing-here\"") && reason(5, "Streamed is not available"),
        String::new(),
    );

    // ── An insight method with no insight shown ──
    let mut plain = Side::new();
    call(&mut state, &mut plain, "INSIGHTGOTOPAGE", &["overview"]);
    check("An insight method with no insight shown says so", plain.take_events() == ["onError"] && plain.get("LastError").contains("not showing an insight"), plain.get("LastError"));

    let failed: Vec<&String> = checks.iter().filter(|(_, ok)| !*ok).map(|(w, _)| w).collect();
    println!("result: {} of {} checks passed", checks.len() - failed.len(), checks.len());
    cobolt_insight::version::make_writable(&root);
    let _ = std::fs::remove_dir_all(&root);
    assert!(failed.is_empty(), "failed: {failed:?}");
}
