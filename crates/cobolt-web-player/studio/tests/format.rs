// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T36, T53 and the operator's ruling of 2026-12-24: the Design step's cards on the example's draft. The Field
//! wells hold the dimensions and the measures chosen, each saying what the visual does with it; a click in the Data card,
//! a drag or a chip's own buttons change them; the kind gives way when it cannot draw what is left; a new visual's fields
//! are chosen before its kind; picking another source keeps every field the new query has (A15); the insight's colors
//! carry their contrast; and every change is one patch the draft takes and that still validates.

use std::path::{Path, PathBuf};

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::Insight;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight::validate::validate;
use cobolt_insight_studio::{drop_visual, format_change, map_for, page_pane, visuals_pane, wells_pane};
use serde_json::{json, Value};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/PowerInsights")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(example().join(rel)).unwrap()
}

fn sources() -> Vec<DataSource> {
    ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect()
}

fn model() -> SemanticModel {
    SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap()
}

fn insight() -> Value {
    serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap()
}

fn request(lang: &str, insight: &Value, read_only: Option<&str>, extra: Value) -> String {
    let sources: Vec<Value> = sources().into_iter().map(|s| json!({"rel": "", "source": s})).collect();
    let mut v = json!({
        "lang": lang,
        "opened": {"id": insight["id"], "insight": insight, "state": "created", "readOnly": read_only, "errors": [], "warnings": []},
        "catalog": {"model": model(), "sources": sources, "problems": [], "maxRows": 50000},
    });
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// The patch, as the draft API applies it (T33): `test`, `add` and `replace`.
fn apply(doc: &mut Value, patch: &Value) {
    for op in patch.as_array().unwrap() {
        let path = op["path"].as_str().unwrap();
        let (parent, last) = path.rsplit_once('/').unwrap();
        let last = &last.replace("~1", "/").replace("~0", "~");
        match op["op"].as_str().unwrap() {
            "test" => assert_eq!(doc.pointer(path).unwrap(), &op["value"], "test {path}"),
            "replace" => *doc.pointer_mut(path).unwrap() = op["value"].clone(),
            "add" if last == "-" => doc.pointer_mut(parent).unwrap().as_array_mut().unwrap().push(op["value"].clone()),
            "add" => {
                doc.pointer_mut(parent).unwrap().as_object_mut().unwrap().insert(last.to_string(), op["value"].clone());
            }
            other => panic!("unexpected op {other}"),
        }
    }
}

fn change(insight: &Value, extra: Value) -> Value {
    serde_json::from_str(&format_change(&request("en", insight, None, extra)).unwrap()).unwrap()
}

fn visual<'a>(insight: &'a Value, id: &str) -> &'a Value {
    insight["pages"].as_array().unwrap().iter().flat_map(|p| p["visuals"].as_array().unwrap()).find(|v| v["id"] == id).unwrap()
}

/// The chips of well `id` in the card's markup, in order: each field and its place.
fn chips(html: &str, id: &str) -> Vec<(String, String)> {
    let start = html.find(&format!("data-well=\"{id}\"")).unwrap_or_else(|| panic!("no {id} well in {html}"));
    let well = &html[start..];
    let well = &well[..well.find("<h3>").or_else(|| well.find("class=\"needs\"")).unwrap_or(well.len())];
    let attr = |c: &str, name: &str| c.split(&format!("{name}=\"")).nth(1).unwrap().split('"').next().unwrap().to_string();
    well.split("<div class=\"chip ").skip(1).map(|c| (attr(c, "data-field"), attr(c, "data-from"))).collect()
}

fn names(html: &str, id: &str) -> Vec<String> {
    chips(html, id).into_iter().map(|(f, _)| f).collect()
}

/// `doc` after a change of visual `id`, which still validates.
fn after(doc: &Value, id: &str, mut extra: Value) -> (Value, String) {
    extra["visual"] = json!(id);
    let c = change(doc, extra);
    let mut d = doc.clone();
    apply(&mut d, &c["patch"]);
    valid(&d);
    (d, c["message"].as_str().unwrap().to_string())
}

fn valid(insight: &Value) {
    let parsed = Insight::from_json(&insight.to_string()).unwrap();
    let sources = sources();
    let model = model();
    let issues = validate(&parsed, &Catalog::new(&sources, Some(&model)).unwrap());
    assert!(issues.is_empty(), "{issues:?}");
}

/// A16, T53: the two wells hold the fields chosen, in order, each with what the visual does with it, how a measure is
/// added up, and its buttons; a field its kind does not draw stays and says so.
#[test]
fn the_wells_hold_the_chosen_fields_and_say_what_each_does() {
    let doc = insight();
    let html = wells_pane(&request("en", &doc, None, json!({"visual": "v-table"}))).unwrap();
    assert!(html.contains("<h3>Selected dimensions</h3>") && html.contains("<h3>Selected measures</h3>"), "{html}");
    assert_eq!(chips(&html, "dims"), [("channel".to_string(), "dim".to_string())]);
    assert_eq!(names(&html, "measures"), ["revenue", "margin", "orders"]);
    assert!(html.contains("<span class=\"role\">Axis</span>") && !html.contains("role no"), "{html}");
    assert!(html.contains("aria-label=\"Aggregation of Revenue\"") && html.contains("<option value=\"sum\" selected>Sum</option>"));
    // The first of a well has no button to move it up; each can be taken out.
    assert_eq!((html.matches("data-change=\"up\"").count(), html.matches("data-change=\"remove\"").count()), (2, 4), "{html}");
    assert!(html.contains("title=\"Remove Channel\"") && html.contains("title=\"Move Margin up\""), "{html}");
    // A KPI draws no dimension: its well says what one is for.
    let kpi = wells_pane(&request("en", &doc, None, json!({"visual": "v-kpi-rev"}))).unwrap();
    assert!(names(&kpi, "dims").is_empty() && kpi.contains("What to split the numbers by. Choose dimensions in Data."), "{kpi}");
    assert_eq!(names(&kpi, "measures"), ["revenue", "target"]);
    let ja = wells_pane(&request("ja", &doc, None, json!({"visual": "v-table"}))).unwrap();
    assert!(ja.contains("軸") && ja.contains("選択したメジャー"), "{ja}");

    // A dimension put on a KPI is kept, and said not to be drawn.
    let (d, said) = after(&doc, "v-kpi-rev", json!({"what": "toggle", "value": "region"}));
    assert_eq!((visual(&d, "v-kpi-rev")["dim"].as_str(), said.as_str()), (Some("region"), "Region chosen."));
    let html = wells_pane(&request("en", &d, None, json!({"visual": "v-kpi-rev"}))).unwrap();
    assert!(html.contains("<span class=\"role no\">Not used by this visual</span>"), "{html}");

    // A read-only insight's chips are neither dragged nor changed; several visuals selected have no wells.
    let ro = wells_pane(&request("en", &doc, Some("Archived."), json!({"visual": "v-table"}))).unwrap();
    assert!(!ro.contains("draggable=\"true\"") && ro.matches(" disabled>").count() >= 9, "{ro}");
    let two = wells_pane(&request("en", &doc, None, json!({"visuals": ["v-table", "v-bar"]}))).unwrap();
    assert!(!two.contains("data-well") && two.contains("2 "), "{two}");
}

/// T53, T54: a click chooses a field or takes it out, a drag puts it in a well, a chip moves up or out, and the places
/// follow the order, each with its own aggregation.
#[test]
fn fields_are_chosen_by_a_click_a_drag_or_their_chip() {
    let doc = insight();
    let places = |d: &Value, id: &str| -> Vec<Option<String>> {
        ["dim", "dim2", "measure", "measure2", "measure3"].iter().map(|k| visual(d, id)[*k].as_str().map(String::from)).collect()
    };
    let is = |names: [&str; 5]| -> Vec<Option<String>> { names.iter().map(|n| (!n.is_empty()).then(|| n.to_string())).collect() };
    // A click: a dimension goes to the first free place, and a second click takes it out.
    let (d, said) = after(&doc, "v-table", json!({"what": "toggle", "value": "month"}));
    assert_eq!(places(&d, "v-table"), is(["channel", "month", "revenue", "margin", "orders"]));
    assert_eq!(said, "Stack by now shows Month.");
    let (e, said) = after(&d, "v-table", json!({"what": "toggle", "value": "channel"}));
    assert_eq!(places(&e, "v-table"), is(["month", "", "revenue", "margin", "orders"]), "the next one takes its place");
    assert_eq!(said, "Channel removed.");
    // A full well says so and changes nothing.
    let full = format_change(&request("en", &doc, None, json!({"visual": "v-table", "what": "toggle", "value": "cost"}))).unwrap_err();
    assert_eq!(full, "A visual shows up to 3 measures. Remove one first.");

    // A measure's aggregation goes with it: Orders, counted, moved up twice, then the first one taken out.
    let (d, _) = after(&doc, "v-table", json!({"what": "agg", "slot": "measure3", "value": "count"}));
    let (d, said) = after(&d, "v-table", json!({"what": "up", "slot": "measure3"}));
    assert_eq!(places(&d, "v-table"), is(["channel", "", "revenue", "orders", "margin"]), "{said}");
    assert_eq!(visual(&d, "v-table")["agg"], json!({"measure2": "count"}));
    let (d, _) = after(&d, "v-table", json!({"what": "remove", "slot": "measure"}));
    assert_eq!(places(&d, "v-table"), is(["channel", "", "orders", "margin", ""]));
    assert_eq!(visual(&d, "v-table")["agg"], json!({"measure": "count"}));
    // Up from the first place, or a place with no field: nothing moves, and the second is refused.
    let (same, _) = after(&d, "v-table", json!({"what": "up", "slot": "measure"}));
    assert_eq!(places(&same, "v-table"), places(&d, "v-table"));
    assert!(format_change(&request("en", &d, None, json!({"visual": "v-table", "what": "remove", "slot": "measure3"}))).is_err());

    // Dragged: a dimension among the measures is counted, and can only be counted (T54); a measure among the dimensions is
    // refused, its place said. A chip dragged leaves the place it had.
    let (c, _) = after(&d, "v-table", json!({"what": "drop", "slot": "measures", "value": "channel", "from": "dim"}));
    assert_eq!(places(&c, "v-table"), is(["", "", "orders", "margin", "channel"]));
    assert_eq!(visual(&c, "v-table")["agg"], json!({"measure": "count", "measure3": "count"}));
    let counted = wells_pane(&request("en", &c, None, json!({"visual": "v-table"}))).unwrap();
    assert!(counted.contains("<span class=\"agg-fixed\">Count</span>"), "said, not picked: {counted}");
    let refused = format_change(&request("en", &c, None, json!({"visual": "v-table", "what": "agg", "slot": "measure3", "value": "avg"}))).unwrap_err();
    assert_eq!(refused, "Channel is a dimension: it can only be counted.");
    let refused = format_change(&request("en", &doc, None, json!({"visual": "v-table", "what": "drop", "slot": "dims", "value": "revenue", "from": "measure"}))).unwrap_err();
    assert_eq!(refused, "Revenue is a measure: its place is Selected measures.");
    let (back, _) = after(&c, "v-table", json!({"what": "drop", "slot": "dims", "value": "channel", "from": "measure3"}));
    assert_eq!(places(&back, "v-table"), is(["channel", "", "orders", "margin", ""]));

    // How a measure is added up: stored when it is not its own, and in the title and the captions, in the Studio's language.
    let (a, said) = after(&doc, "v-donut", json!({"what": "agg", "slot": "measure", "value": "avg"}));
    let v = visual(&a, "v-donut");
    assert_eq!((&v["agg"], v["title"].as_str(), &v["captions"]), (&json!({"measure": "avg"}), Some("Average of Revenue by Channel"), &json!({"measure": "Average of {}"})));
    assert_eq!(said, "Value: Average of Revenue.");
    let pt: Value = serde_json::from_str(&format_change(&request("pt", &doc, None, json!({"visual": "v-donut", "what": "agg", "slot": "measure", "value": "avg"}))).unwrap()).unwrap();
    let mut p = doc.clone();
    apply(&mut p, &pt["patch"]);
    let caption = visual(&p, "v-donut")["captions"]["measure"].as_str().unwrap().to_string();
    assert!(caption.contains("{}") && caption != "Average of {}", "Portuguese words: {caption}");
    let (b, _) = after(&a, "v-donut", json!({"what": "agg", "slot": "measure", "value": "sum"}));
    let v = visual(&b, "v-donut");
    assert!(v.get("agg").is_none() && v.get("captions").is_none(), "back to its own: {v}");
    assert_eq!(v["title"], "Revenue by Channel");
    assert!(format_change(&request("en", &doc, None, json!({"visual": "v-donut", "what": "agg", "slot": "dim", "value": "avg"}))).is_err());
}

/// The Visual tab with one selected: its kind is lit, a click changes it, a tile that lacks a field says which; and a kind
/// left without a field it needs gives way to the one that suits what is left.
#[test]
fn a_visual_changes_its_kind_and_gives_way_when_it_cannot_draw() {
    let doc = insight();
    let pane = |d: &Value, id: &str| visuals_pane(&request("en", d, None, json!({"visual": id}))).unwrap();
    let html = pane(&doc, "v-bar");
    assert!(html.contains("Change this visual to") && html.contains("class=\"tile kind on\" data-kind=\"bar\""), "{html}");
    assert!(html.contains("title=\"Heatmap — Add 1 dimension\"") && html.contains("title=\"Scatter — Add 1 measure\""), "{html}");
    // Its settings are under the tiles: the title, and the query it reads with how many share it.
    assert!(html.contains("data-change=\"title\"") && html.contains("<option value=\"LEDGER\" selected>ledger · LEDGER</option>") && html.contains("visuals</option>"), "{html}");
    let (d, said) = after(&doc, "v-bar", json!({"what": "kind", "value": "treemap"}));
    assert_eq!((visual(&d, "v-bar")["type"].as_str(), said.as_str()), (Some("treemap"), "Shown as Treemap."));
    let refused = format_change(&request("en", &doc, None, json!({"visual": "v-bar", "what": "kind", "value": "heatmap"}))).unwrap_err();
    assert_eq!(refused, "Heatmap: Add 1 dimension.");
    // 3D columns without their second dimension: columns. Columns without their only one: a KPI.
    let (d, said) = after(&doc, "v-3d", json!({"what": "remove", "slot": "dim2"}));
    assert_eq!(visual(&d, "v-3d")["type"], "column", "{said}");
    assert!(said.contains("needs more fields: shown as"), "{said}");
    let (d, _) = after(&d, "v-3d", json!({"what": "toggle", "value": "channel"}));
    assert_eq!(visual(&d, "v-3d")["type"], "kpi");
    // Nothing left to draw: it stays, and says what it needs.
    let c = change(&d, json!({"visual": "v-3d", "what": "toggle", "value": "revenue"}));
    let mut e = d.clone();
    apply(&mut e, &c["patch"]);
    assert_eq!(visual(&e, "v-3d")["type"], "kpi");
    let wells = wells_pane(&request("en", &e, None, json!({"visual": "v-3d"}))).unwrap();
    assert!(wells.contains("<p class=\"needs\">KPI card: Add 1 measure.</p>"), "{wells}");
}

/// The word cloud takes any dimension: with no measure it counts how many rows have each word, a measure chosen takes the
/// count's place, and its own setting reads the values as text.
#[test]
fn a_word_cloud_takes_any_dimension_and_counts_it() {
    let doc = insight();
    let words = |v: &Value| (v["dim"].as_str().map(str::to_string), v["measure"].as_str().map(str::to_string), v["agg"]["measure"].as_str().map(str::to_string));
    let some = |d: &str, m: &str, a: Option<&str>| (Some(d.to_string()), Some(m.to_string()), a.map(str::to_string));
    // A new one, of a dimension alone: it is the kind that suits it.
    let draft: Value = serde_json::from_str(&format_change(&request("en", &doc, None, json!({"query": "q-ledger-pg", "draft": null, "what": "toggle", "value": "channel"}))).unwrap()).unwrap();
    let ask = |x: Value| request("en", &doc, None, { let mut x = x; x["query"] = json!("q-ledger-pg"); x["draft"] = draft["draft"].clone(); x });
    let pane = visuals_pane(&ask(json!({}))).unwrap();
    let tile = pane.split("data-kind=\"cloud\"").nth(1).unwrap().split("</button>").next().unwrap();
    assert!(tile.contains("Best fit"), "{tile}");
    let d: Value = serde_json::from_str(&drop_visual(&ask(json!({"kind": "cloud"}))).unwrap()).unwrap();
    let mut with = doc.clone();
    apply(&mut with, &d["patch"]);
    let id = d["visual"].as_str().unwrap().to_string();
    let v = visual(&with, &id);
    assert_eq!((words(v), v["title"].as_str()), (some("channel", "channel", Some("count")), Some("Channel")));
    let wells = wells_pane(&request("en", &with, None, json!({"visual": id}))).unwrap();
    assert!(wells.contains("Words") && wells.contains("Size") && !wells.contains("class=\"needs\""), "{wells}");

    // A measure takes the count's place; without it, the words are counted again; another dimension is counted instead.
    let (a, _) = after(&with, &id, json!({"what": "toggle", "value": "revenue"}));
    assert_eq!((words(visual(&a, &id)), visual(&a, &id)["title"].as_str()), (some("channel", "revenue", None), Some("Revenue by Channel")));
    let (b, _) = after(&a, &id, json!({"what": "toggle", "value": "revenue"}));
    assert_eq!((words(visual(&b, &id)), visual(&b, &id)["type"].as_str()), (some("channel", "channel", Some("count")), Some("cloud")));
    let (c, _) = after(&b, &id, json!({"what": "toggle", "value": "month"}));
    assert_eq!((words(visual(&c, &id)), visual(&c, &id)["dim2"].as_str()), (some("channel", "channel", Some("count")), Some("month")));
    let (c, _) = after(&c, &id, json!({"what": "up", "slot": "dim2"}));
    assert_eq!(words(visual(&c, &id)), some("month", "month", Some("count")), "the first dimension is the words");
    // Each word of the text.
    let set = |d: &Value| visuals_pane(&request("en", d, None, json!({"visual": id}))).unwrap();
    assert!(set(&b).contains("data-change=\"split\">") && !set(&doc).contains("data-change=\"split\""));
    let (s, _) = after(&b, &id, json!({"what": "split", "value": "true"}));
    assert!(visual(&s, &id)["split"] == true && set(&s).contains("data-change=\"split\" checked"));
    let (s, _) = after(&s, &id, json!({"what": "split", "value": "false"}));
    assert!(visual(&s, &id).get("split").is_none());

    // A chart that loses its number still waits for one, and any chart becomes a cloud.
    let (k, said) = after(&doc, "v-bar", json!({"what": "kind", "value": "cloud"}));
    assert_eq!((visual(&k, "v-bar")["type"].as_str(), said.as_str()), (Some("cloud"), "Shown as Word cloud."));
    let measure = visual(&doc, "v-bar")["measure"].as_str().unwrap().to_string();
    let c = change(&doc, json!({"visual": "v-bar", "what": "toggle", "value": measure}));
    let mut e = doc.clone();
    apply(&mut e, &c["patch"]);
    assert_eq!(visual(&e, "v-bar")["type"], "bar");
}

/// A new visual: its fields are chosen first, kept by the page until its kind is; the kinds they suit are open, the best
/// one marked, and the visual is added with those fields.
#[test]
fn a_new_visual_takes_its_fields_before_its_kind() {
    let doc = insight();
    let ask = |draft: &Value, extra: Value| {
        let mut x = extra;
        x["query"] = json!("q-ledger-pg");
        x["draft"] = draft.clone();
        request("en", &doc, None, x)
    };
    let step = |draft: &Value, extra: Value| -> Value {
        let c: Value = serde_json::from_str(&format_change(&ask(draft, extra)).unwrap()).unwrap();
        assert!(c.get("patch").is_none(), "nothing is written yet: {c}");
        c["draft"].clone()
    };
    // Nothing chosen: every kind is open, and starts with the query's first fields.
    let empty = visuals_pane(&ask(&Value::Null, json!({}))).unwrap();
    assert!(empty.contains("Choose one to add it") && !empty.contains("tile kind no") && empty.contains("With no field chosen"), "{empty}");
    let wells = wells_pane(&ask(&Value::Null, json!({}))).unwrap();
    assert!(wells.contains("data-new=\"1\"") && names(&wells, "dims").is_empty(), "{wells}");

    let one = step(&Value::Null, json!({"what": "toggle", "value": "month"}));
    let two = step(&one, json!({"what": "toggle", "value": "revenue"}));
    let two = step(&two, json!({"what": "agg", "slot": "measure", "value": "avg"}));
    let html = visuals_pane(&ask(&two, json!({}))).unwrap();
    let line = html.split("data-kind=\"line\"").nth(1).unwrap().split("</button>").next().unwrap();
    assert!(line.contains("class=\"best\">Best fit"), "a month on the axis: {html}");
    assert!(html.contains("tile kind no\" data-kind=\"heatmap\" draggable=\"false\""), "{html}");
    let d: Value = serde_json::from_str(&drop_visual(&ask(&two, json!({"page": "overview", "kind": "line"}))).unwrap()).unwrap();
    let mut done = doc.clone();
    apply(&mut done, &d["patch"]);
    valid(&done);
    let v = visual(&done, d["visual"].as_str().unwrap());
    assert_eq!((v["type"].as_str(), v["query"].as_str(), v["dim"].as_str(), v["measure"].as_str(), &v["agg"]), (Some("line"), Some("q-ledger-pg"), Some("month"), Some("revenue"), &json!({"measure": "avg"})));
    assert_eq!(v["title"], "Average of Revenue by Month");
    // A kind that lacks a field is refused; a draft of another query is left behind with it.
    let e = drop_visual(&ask(&two, json!({"kind": "heatmap"}))).unwrap_err();
    assert!(e.contains("Add 1 dimension"), "{e}");
    let mut o: Value = serde_json::from_str(&ask(&two, json!({}))).unwrap();
    o["query"] = json!("q-sales-all-sources");
    assert!(names(&wells_pane(&o.to_string()).unwrap(), "dims").is_empty());
    // On a read-only insight nothing is put together.
    let ro = request("en", &doc, Some("Archived."), json!({"what": "toggle", "value": "month", "query": "q-ledger-pg"}));
    assert_eq!(format_change(&ro).unwrap_err(), "Archived.");
}

/// A15: picking another source rebinds the visual to that source's default query and keeps every slot whose field the
/// new query has; an empty required slot is filled, and what changed is said.
#[test]
fn changing_the_source_keeps_the_valid_slots() {
    let doc = insight();
    let before = visual(&doc, "v-line").clone();
    assert_eq!((before["dim"].as_str(), before["measure"].as_str()), (Some("month"), Some("revenue")));
    let c = change(&doc, json!({"visual": "v-line", "what": "source", "value": "TICKETS"}));
    let ops: Vec<&str> = c["patch"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["add", "test", "replace"], "the tickets query is new, then the visual: {}", c["patch"]);
    let mut d = doc.clone();
    apply(&mut d, &c["patch"]);
    let after = visual(&d, "v-line");
    let query = d["queries"].as_array().unwrap().iter().find(|q| q["id"] == after["query"]).unwrap();
    assert_eq!(query["dataset"], json!({"tables": [{"table": "tickets"}], "all": true}), "every field of tickets, as a dataset (T52)");
    assert_eq!(after["dim"], "month", "month is in the tickets query: kept");
    assert_eq!(after["measure"], "csat", "revenue is not: the required Value is filled with the tickets' measure");
    let message = c["message"].as_str().unwrap();
    assert!(message.contains("Value now shows CSAT"), "{message}");
    valid(&d);

    // Back to the ledger: its default query (the example's own ledger query lists its columns, so it is another); month
    // stays, Value takes revenue again. Then to the tickets once more: their default query is reused, not added again.
    let back = change(&d, json!({"visual": "v-line", "what": "source", "value": "LEDGER"}));
    let mut e = d.clone();
    apply(&mut e, &back["patch"]);
    assert_eq!((visual(&e, "v-line")["dim"].as_str(), visual(&e, "v-line")["measure"].as_str()), (Some("month"), Some("revenue")));
    let again = change(&e, json!({"visual": "v-line", "what": "source", "value": "TICKETS"}));
    assert_eq!(again["patch"].as_array().unwrap().len(), 2, "no new query: {}", again["patch"]);
    apply(&mut e, &again["patch"]);
    assert_eq!(visual(&e, "v-line")["query"], visual(&d, "v-line")["query"], "the same tickets query");
    valid(&e);

    // Another query of the insight: the slots its fields hold are kept.
    let q = change(&doc, json!({"visual": "v-col", "what": "query", "value": "q-ledger-pg"}));
    let mut f = doc.clone();
    apply(&mut f, &q["patch"]);
    let col = visual(&f, "v-col");
    assert_eq!((col["query"].as_str(), col["dim2"].as_str(), col["measure"].as_str()), (Some("q-ledger-pg"), Some("channel"), Some("revenue")), "{col}");
    assert_ne!(col["dim"], "region", "region is not in the ledger query");
    valid(&f);
}

/// The Page panel: the insight's own colors with their contrast, and what its readers may do.
#[test]
fn the_page_panel_has_the_insights_colors_and_their_contrast() {
    let doc = insight();
    let pane = |d: &Value| page_pane(&request("en", d, None, json!({"page": "overview"}))).unwrap();
    let theme = pane(&doc);
    assert!(theme.contains("data-theme") && theme.contains("data-change=\"card\"") && theme.contains("data-change=\"canvas\""), "{theme}");
    assert!(theme.contains("data-look=\"theme\"") && theme.contains("data-pp=\"page_name\""), "the themes and the page's own settings: {theme}");
    // Whether its readers may write notes (M10): off unless its developer turns it on.
    assert!(theme.contains("data-change=\"notes\">"), "{theme}");
    let set = |d: &Value, what: &str, value: &str| {
        let mut n = d.clone();
        apply(&mut n, &change(d, json!({"what": what, "value": value}))["patch"]);
        valid(&n);
        n
    };
    let n = set(&doc, "notes", "true");
    assert_eq!(n["notes"], true);
    assert!(pane(&n).contains("data-change=\"notes\" checked"));
    let asks = set(&doc, "ask", "true");
    assert_eq!(asks["ask"], true);
    assert!(pane(&asks).contains("data-change=\"ask\" checked") && !pane(&n).contains("data-change=\"ask\" checked"));
    // Whether they may look at it in another theme.
    let themed = set(&doc, "change_theme", "true");
    assert_eq!(themed["change_theme"], true);
    assert!(pane(&themed).contains("data-change=\"change_theme\" checked") && !theme.contains("data-change=\"change_theme\" checked"));
    assert!(set(&themed, "change_theme", "false").get("change_theme").is_none_or(|v| v == false));
    // The formats they may save a page's data in: none unless listed, kept in one order.
    assert!(theme.contains("data-change=\"export-CSV\">") && !theme.contains("data-change=\"export-PDF\""), "{theme}");
    let e = set(&set(&doc, "export-XML", "true"), "export-CSV", "true");
    assert_eq!(e["export"], serde_json::json!(["CSV", "XML"]));
    assert!(pane(&e).contains("data-change=\"export-XML\" checked"));
    let g = set(&doc, "card", "#101830");
    assert_eq!((g["theme"]["card"].as_str(), g["theme"]["canvas"]["anim"].as_str()), (Some("#101830"), Some("aurora")), "the rest of the theme is kept");
    assert!(pane(&g).contains("passes WCAG AAA"), "the Auto ink turns light on a dark card");
    // A pale ink on a pale card: allowed, and flagged; both can go back to the theme's.
    let pale = set(&set(&doc, "card", "#fdf6e3"), "ink", "#cccccc");
    let flagged = pane(&pale);
    assert!(flagged.contains("class=\"contrast low\"") && flagged.contains("below WCAG AA") && flagged.contains("data-change=\"ink\" data-value=\"\""), "{flagged}");
    let back = set(&pale, "ink", "");
    assert!(back["theme"].get("ink").is_none());
    assert!(format_change(&request("en", &doc, None, json!({"what": "card", "value": "red"}))).unwrap_err().contains("not a color"));
}

/// Titles follow the slots while they are automatic; a typed title stops that. A read-only insight changes nothing.
#[test]
fn titles_follow_the_slots_until_typed_and_a_read_only_insight_is_left_alone() {
    let mut doc = insight();
    let at = |d: &Value| d["pages"][0]["visuals"].as_array().unwrap().iter().position(|v| v["id"] == "v-bar").unwrap();
    let i = at(&doc);
    doc["pages"][0]["visuals"][i]["titleAuto"] = json!(true);
    let mut d = doc.clone();
    apply(&mut d, &change(&doc, json!({"visual": "v-bar", "what": "drop", "slot": "measures", "value": "margin"}))["patch"]);
    let both = d.clone();
    apply(&mut d, &change(&both, json!({"visual": "v-bar", "what": "remove", "slot": "measure"}))["patch"]);
    assert_eq!(visual(&d, "v-bar")["title"], "Margin by Channel");
    let typed = d.clone();
    apply(&mut d, &change(&typed, json!({"visual": "v-bar", "what": "title", "value": "Where margin comes from"}))["patch"]);
    assert_eq!((visual(&d, "v-bar")["title"].as_str(), visual(&d, "v-bar")["titleAuto"].as_bool()), (Some("Where margin comes from"), Some(false)));
    let kept = d.clone();
    apply(&mut d, &change(&kept, json!({"visual": "v-bar", "what": "toggle", "value": "revenue"}))["patch"]);
    assert_eq!(visual(&d, "v-bar")["title"], "Where margin comes from", "a typed title stays");

    let html = visuals_pane(&request("en", &doc, Some("archived"), json!({"visual": "v-bar"}))).unwrap();
    assert!(html.contains("data-change=\"title\" aria-label=\"Title\"") && !html.contains("draggable=\"true\""), "{html}");
    assert_eq!(format_change(&request("en", &doc, Some("Archived: read-only."), json!({"visual": "v-bar", "what": "title", "value": "x"}))).unwrap_err(), "Archived: read-only.");
}

/// A narrative starts with a text about the fields in its wells, in the Studio's language, which follows them until
/// somebody writes another; what it cannot write is said, and the words are kept.
#[test]
fn a_narrative_starts_with_a_text_and_keeps_the_one_written() {
    let doc = insight();
    let text = |d: &Value| visual(d, "v-bar")["text"].as_str().unwrap_or_default().to_string();
    let (a, said) = after(&doc, "v-bar", json!({"what": "kind", "value": "narrative"}));
    assert_eq!((visual(&a, "v-bar")["type"].as_str(), said.as_str()), (Some("narrative"), "Shown as Insights."));
    assert!(text(&a).starts_with("[value:name] is **[value]** over [by:count]"), "{}", text(&a));
    let pt: Value = serde_json::from_str(&format_change(&request("pt", &doc, None, json!({"visual": "v-bar", "what": "kind", "value": "narrative"}))).unwrap()).unwrap();
    let mut p = doc.clone();
    apply(&mut p, &pt["patch"]);
    assert!(text(&p).contains("tem o maior valor"), "{}", text(&p));
    // Without its dimension, the text is about the number alone.
    let dim = visual(&a, "v-bar")["dim"].as_str().unwrap().to_string();
    let (b, _) = after(&a, "v-bar", json!({"what": "toggle", "value": dim}));
    assert_eq!((text(&b).as_str(), visual(&b, "v-bar")["type"].as_str()), ("[value:name] is **[value]**.", Some("narrative")));
    // The settings have the text, and every field, parameter and the analysis to put in it.
    let set = visuals_pane(&request("en", &a, None, json!({"visual": "v-bar"}))).unwrap();
    for has in ["data-change=\"text\"", "value=\"[revenue:highest%]\"", "value=\"[channel:list]\"", "rose|fell|did not change", "value=\"[param:current_date]\"", "value=\"[analysis]\""] {
        assert!(set.contains(has), "{has}: {set}");
    }
    assert!(!visuals_pane(&request("en", &doc, None, json!({"visual": "v-bar"}))).unwrap().contains("data-change=\"text\""));
    // A text of one's own stays, whatever the wells hold and whatever kind it was meanwhile.
    let mine = "# Sales\n[revenue] on [param:current_date] <b>";
    let (c, _) = after(&a, "v-bar", json!({"what": "text", "value": mine}));
    let (c, _) = after(&c, "v-bar", json!({"what": "toggle", "value": dim}));
    let (c, _) = after(&c, "v-bar", json!({"what": "kind", "value": "kpi"}));
    let (c, _) = after(&c, "v-bar", json!({"what": "kind", "value": "narrative"}));
    assert_eq!(text(&c), mine);
    assert!(visuals_pane(&request("en", &c, None, json!({"visual": "v-bar"}))).unwrap().contains("[param:current_date] &lt;b&gt;</textarea>"));
    // Not `after`: the draft holds a text that cannot be written yet, and Validate names it.
    let wrong = change(&c, json!({"visual": "v-bar", "what": "text", "value": "[profit] is up"}));
    let mut d = c.clone();
    apply(&mut d, &wrong["patch"]);
    assert_eq!(text(&d), "[profit] is up");
    assert!(wrong["message"].as_str().unwrap().contains("[profit] is not a field"), "{wrong}");
    // Empty, it starts again.
    let (e, _) = after(&d, "v-bar", json!({"what": "text", "value": " "}));
    assert_eq!(text(&e), "[value:name] is **[value]**.");
}

/// A map: a place and what shades it, counted when no measure is chosen; the area is chosen from the product's maps and the
/// insight's own, one of which a file makes, and the canvas finds the one that knows the places it is answered.
#[test]
fn a_map_takes_its_area_from_a_list_a_file_or_the_answer() {
    let doc = insight();
    let set = |d: &Value| visuals_pane(&request("en", d, None, json!({"visual": "v-bar"}))).unwrap();
    let area = |d: &Value| visual(d, "v-bar")["map"].as_str().map(str::to_string);
    let (a, said) = after(&doc, "v-bar", json!({"what": "kind", "value": "map"}));
    assert_eq!((visual(&a, "v-bar")["type"].as_str(), visual(&a, "v-bar")["labels"].as_bool(), said.as_str()), (Some("map"), Some(false), "Shown as Map."));
    let (back, _) = after(&a, "v-bar", json!({"what": "kind", "value": "bar"}));
    assert_eq!(visual(&back, "v-bar")["labels"], true);
    let pane = set(&a);
    for has in ["<option value=\"world\" selected>World<", "<option value=\"europe\">Europe<", "<option value=\"US\">United States<", "value=\"FR.regions\">France (larger regions)<", "data-map-file="] {
        assert!(pane.contains(has), "{has}: {pane}");
    }
    assert!(!pane.contains("This insight&#39;s maps") && !set(&doc).contains("data-change=\"map\""));
    let wells = wells_pane(&request("en", &a, None, json!({"visual": "v-bar"}))).unwrap();
    assert!(wells.contains("Place") && wells.contains("Shade by"), "{wells}");
    // Without its measure it counts the rows of each place.
    let measure = visual(&a, "v-bar")["measure"].as_str().unwrap().to_string();
    let (c, _) = after(&a, "v-bar", json!({"what": "toggle", "value": measure}));
    assert_eq!((visual(&c, "v-bar")["type"].as_str(), visual(&c, "v-bar")["agg"]["measure"].as_str()), (Some("map"), Some("count")));

    // From the list, whatever the case; one there is not is refused.
    let (b, _) = after(&a, "v-bar", json!({"what": "map", "value": "br"}));
    assert_eq!(area(&b).as_deref(), Some("BR"));
    assert!(format_change(&request("en", &a, None, json!({"visual": "v-bar", "what": "map", "value": "Atlantis"}))).unwrap_err().contains("no map Atlantis"));

    // From the answer: the one that knows the places, once none was chosen.
    let dim = visual(&a, "v-bar")["dim"].as_str().unwrap().to_string();
    let found = |d: &Value, places: Value| map_for(&request("en", d, None, json!({"visual": "v-bar", "answer": {"columns": [dim.to_uppercase(), "revenue"], "rows": places}}))).unwrap();
    assert_eq!(found(&a, json!([["Ohio", 1], ["TX", 2], ["Unknown", 3]])), "US");
    assert_eq!(found(&a, json!([["São Paulo", 1], ["Rio de Janeiro", 2]])), "BR");
    assert_eq!(found(&a, json!([["Brazil", 1], ["Japan", 2], ["Kenya", 1]])), "", "the world is what it draws already");
    assert_eq!(found(&a, json!([["Web", 1], ["Retail", 2]])), "");
    assert_eq!((found(&b, json!([["Ohio", 1]])), found(&doc, json!([["Ohio", 1]]))), (String::new(), String::new()));

    // From a file: the insight has it, any map can choose it, and it goes before the product's.
    let square = |x: f64| json!([[[x, 0.0], [x + 1.0, 0.0], [x + 1.0, 1.0], [x, 1.0], [x, 0.0]]]);
    let file = json!({"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"NAME": "Ohio"}, "geometry": {"type": "Polygon", "coordinates": square(0.0)}},
        {"type": "Feature", "properties": {"NAME": "Texas"}, "geometry": {"type": "Polygon", "coordinates": square(1.0)}}]}).to_string();
    let send = |text: &str| json!({"what": "map_file", "value": json!({"name": "Sales/areas", "text": text}).to_string()});
    let (o, said) = after(&a, "v-bar", send(&file));
    assert_eq!((area(&o).as_deref(), said.as_str()), (Some("Sales/areas"), "Map Sales/areas added, with 2 regions."));
    assert!(o["maps"]["Sales/areas"]["regions"].as_array().is_some_and(|r| r.len() == 2) && set(&o).contains("<optgroup label=\"This insight&#39;s maps\"><option value=\"Sales/areas\" selected>"));
    let mut none = o.clone();
    none["pages"][0]["visuals"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == "v-bar").unwrap().as_object_mut().unwrap().remove("map");
    assert_eq!(found(&none, json!([["Ohio", 1], ["Texas", 2]])), "Sales/areas");
    let refused = |v: Value| format_change(&request("en", &a, None, { let mut v = v; v["visual"] = json!("v-bar"); v })).unwrap_err();
    assert!(refused(send("{}")).contains("not GeoJSON"));
    assert!(refused(json!({"what": "map_file", "value": "{\"name\": \"x\", \"large\": true}"})).contains("larger than 64 MB"));

    // Another field in the place is of another map, unless the map is the insight's own.
    let (n, _) = after(&b, "v-bar", json!({"what": "drop", "value": "month", "slot": "dims"}));
    assert_eq!(area(&n).as_deref(), Some("BR"), "a second one is not drawn");
    let (n, _) = after(&n, "v-bar", json!({"what": "up", "slot": "dim2"}));
    assert_eq!((visual(&n, "v-bar")["dim"].as_str() == Some("month"), area(&n)), (true, None), "{}", visual(&n, "v-bar"));
}

/// A measure's chip says what is shown of its totals: the choice is stored by place, goes with its chip, is said in the
/// title and the captions in the Studio's language, and is offered only where the visual has a use for it.
#[test]
fn a_measure_can_show_a_running_total_a_share_or_a_difference() {
    let doc = insight();
    let wells = |d: &Value, v: &str| wells_pane(&request("en", d, None, json!({"visual": v}))).unwrap();
    let kinds = |html: &str| ["", "running", "share", "change", "growth"].into_iter().filter(|k| html.contains(&format!("<option value=\"{k}\""))).count();
    let offered = wells(&doc, "v-table");
    assert!(offered.contains("data-change=\"calc\" data-slot=\"measure\"") && kinds(&offered) == 5, "{offered}");
    assert!(!wells(&doc, "v-donut").contains("data-change=\"calc\""), "a donut's slices are shares already");

    let (d, said) = after(&doc, "v-table", json!({"what": "calc", "slot": "measure", "value": "running"}));
    let v = visual(&d, "v-table");
    assert_eq!((&v["calc"], &v["captions"]["measure"]), (&json!({"measure": "running"}), &json!("Running total of {}")));
    assert!(said.ends_with("Running total of Revenue."), "{said}");
    assert!(wells(&d, "v-table").contains("<option value=\"running\" selected>Running total</option>"));
    // It moves with its chip, and leaves with it.
    let (moved, _) = after(&d, "v-table", json!({"what": "up", "slot": "measure2"}));
    assert_eq!(visual(&moved, "v-table")["calc"], json!({"measure2": "running"}));
    let (gone, _) = after(&moved, "v-table", json!({"what": "remove", "slot": "measure2"}));
    assert!(visual(&gone, "v-table").get("calc").is_none());
    // On top of an aggregation, in the title, and in Portuguese.
    let (t, _) = after(&d, "v-table", json!({"what": "agg", "slot": "measure", "value": "avg"}));
    let (t, _) = after(&t, "v-table", json!({"what": "title", "value": ""}));
    let title = visual(&t, "v-table")["title"].as_str().unwrap().to_string();
    assert!(title.starts_with("Running total of Average of Revenue by "), "{title}");
    let pt: Value = serde_json::from_str(&format_change(&request("pt", &doc, None, json!({"visual": "v-table", "what": "calc", "slot": "measure", "value": "share"}))).unwrap()).unwrap();
    assert!(pt["message"].as_str().unwrap().contains("(% do total)"), "{pt}");
    // Another kind keeps the choice and does not say it; no choice takes it away.
    let (donut, _) = after(&d, "v-table", json!({"what": "kind", "value": "donut"}));
    let v = visual(&donut, "v-table");
    assert_eq!(v["calc"], json!({"measure": "running"}));
    assert!(v.get("captions").is_none(), "{v}");
    let (off, said) = after(&d, "v-table", json!({"what": "calc", "slot": "measure", "value": ""}));
    assert!(visual(&off, "v-table").get("calc").is_none() && said.contains("no calculation"), "{said}");
    assert!(format_change(&request("en", &doc, None, json!({"visual": "v-table", "what": "calc", "slot": "measure", "value": "median"}))).is_err());
    assert!(format_change(&request("en", &doc, None, json!({"visual": "v-table", "what": "calc", "slot": "dim", "value": "share"}))).is_err());
}

/// Under the dimensions, the levels a reader drills down to: added from a list or dropped there, put in order, taken out,
/// and never a field the visual shows already.
#[test]
fn a_visual_drills_down_levels_in_order() {
    let doc = insight();
    let wells = |d: &Value, v: &str| wells_pane(&request("en", d, None, json!({"visual": v}))).unwrap();
    let offered = wells(&doc, "v-table");
    assert!(offered.contains("data-well=\"drill\"") && offered.contains("data-change=\"drill\""), "{offered}");
    let axis = visual(&doc, "v-table")["dim"].as_str().unwrap().to_string();
    let list = |html: &str| -> Vec<String> { html.split("data-change=\"drill\"").nth(1).unwrap_or("").split("</select>").next().unwrap().split("<option value=\"").skip(2).map(|o| o.split('"').next().unwrap().to_string()).collect() };
    let rest = list(&offered);
    assert!(rest.len() >= 2 && !rest.contains(&axis), "{rest:?}");

    let (d, said) = after(&doc, "v-table", json!({"what": "drill", "value": rest[0]}));
    assert!(said.contains(" is level 2."), "{said}");
    let (d, _) = after(&d, "v-table", json!({"what": "drop", "slot": "drill", "value": rest[1]}));
    assert_eq!(visual(&d, "v-table")["drill"], json!([rest[0], rest[1]]));
    assert!(!list(&wells(&d, "v-table")).contains(&rest[0]) && wells(&d, "v-table").contains("data-from=\"drill:1\""));
    let again = format_change(&request("en", &d, None, json!({"visual": "v-table", "what": "drill", "value": axis}))).unwrap_err();
    assert!(format!("{again:?}").contains("already"), "{again:?}");
    let (d, said) = after(&d, "v-table", json!({"what": "up", "slot": "drill:1"}));
    assert!(visual(&d, "v-table")["drill"] == json!([rest[1], rest[0]]) && said.contains("is level 2."), "{said}");
    // A level dropped among the dimensions leaves the levels; the axis taken out leaves none to come from.
    let (moved, _) = after(&d, "v-table", json!({"what": "remove", "slot": "drill:0"}));
    assert_eq!(visual(&moved, "v-table")["drill"], json!([rest[0]]));
    let (toggled, _) = after(&moved, "v-table", json!({"what": "toggle", "value": rest[0]}));
    assert!(visual(&toggled, "v-table").get("drill").is_none(), "chosen in Data, so taken out");
    // Another kind keeps them.
    let (donut, _) = after(&d, "v-table", json!({"what": "kind", "value": "donut"}));
    assert_eq!(visual(&donut, "v-table")["drill"], json!([rest[1], rest[0]]));
}

/// A pivot table's wells: its rows, the rows under them, its columns and its values; its totals are on until they are
/// turned off, and are named in the Studio's language where that is not *Total*.
#[test]
fn a_pivot_table_has_rows_columns_and_totals() {
    let doc = insight();
    let (d, _) = after(&doc, "v-table", json!({"what": "kind", "value": "pivot"}));
    let v = visual(&d, "v-table");
    assert!(v["type"] == "pivot" && v.get("totals").is_none() && v["captions"].get("total").is_none(), "{v}");
    let wells = wells_pane(&request("en", &d, None, json!({"visual": "v-table"}))).unwrap();
    for said in ["Rows under them", "Readers fold what they do not need.", "data-well=\"drill\""] {
        assert!(wells.contains(said), "{said}: {wells}");
    }
    assert!(!wells.contains("open the next level"), "{wells}");
    let pane = visuals_pane(&request("en", &d, None, json!({"visual": "v-table"}))).unwrap();
    assert!(pane.contains("data-change=\"totals\" checked> Totals and subtotals"), "{pane}");

    let (off, _) = after(&d, "v-table", json!({"what": "totals", "value": "false"}));
    assert_eq!(visual(&off, "v-table")["totals"], json!(false));
    let (on, _) = after(&off, "v-table", json!({"what": "totals", "value": "true"}));
    assert!(visual(&on, "v-table").get("totals").is_none());

    let ja: Value = serde_json::from_str(&format_change(&request("ja", &doc, None, json!({"visual": "v-table", "what": "kind", "value": "pivot"}))).unwrap()).unwrap();
    let mut named = doc.clone();
    apply(&mut named, &ja["patch"]);
    assert_eq!(visual(&named, "v-table")["captions"]["total"], json!("合計"));
    valid(&named);
}
