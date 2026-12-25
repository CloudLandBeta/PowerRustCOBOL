// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T36, T53: the Format pane on the example's draft. The field wells hold the slots and the field list offers
//! exactly the dataset's fields (A16), clicked or dragged into a well, a measure with its aggregation; picking
//! another source keeps every slot whose field the new query has (A15); colors carry their contrast; with nothing
//! selected the pane formats the theme; and every change is one patch the draft takes and that still validates.

use std::path::{Path, PathBuf};

use cobolt_insight::fields::{query_fields, Catalog, FieldKind};
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::Insight;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight::validate::validate;
use cobolt_insight_studio::{format_change, format_pane};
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

/// The field the well of `slot` holds in the pane's markup, if any.
fn held(html: &str, slot: &str) -> Option<String> {
    let start = html.find(&format!("data-well=\"{slot}\"")).unwrap_or_else(|| panic!("no {slot} well in {html}"));
    let well = &html[start..start + html[start..].find("</div>").unwrap()];
    well.find("data-field=\"").map(|at| well[at + 12..].split('"').next().unwrap().to_string())
}

/// The fields the field list offers in the group headed `title`, by name.
fn listed(html: &str, title: &str) -> Vec<String> {
    let start = html.find(&format!("<h5>{title}</h5>")).unwrap_or_else(|| panic!("no {title} in {html}"));
    let group = &html[start..start + html[start..].find("</div>").unwrap()];
    group.split("data-value=\"").skip(1).map(|o| o[..o.find('"').unwrap()].to_string()).collect()
}

fn valid(insight: &Value) {
    let parsed = Insight::from_json(&insight.to_string()).unwrap();
    let sources = sources();
    let model = model();
    let issues = validate(&parsed, &Catalog::new(&sources, Some(&model)).unwrap());
    assert!(issues.is_empty(), "{issues:?}");
}

/// A16, T53: the wells hold the slots the visual's kind draws, and the field list offers exactly the dataset's fields
/// as T11 resolves them, by dimension and measure. A measure well takes measures only.
#[test]
fn the_wells_hold_the_slots_and_the_field_list_offers_the_datasets_fields() {
    let doc = insight();
    let html = format_pane(&request("en", &doc, None, json!({"visual": "v-table"}))).unwrap();
    let parsed = Insight::from_json(&doc.to_string()).unwrap();
    let sources = sources();
    let model = model();
    let catalog = Catalog::new(&sources, Some(&model)).unwrap();
    let q = parsed.queries.iter().find(|q| q.id == "q-ledger-pg").unwrap();
    let fields = query_fields(q, &catalog).unwrap();
    let dims: Vec<String> = fields.iter().filter(|f| matches!(f.kind, FieldKind::Dimension)).map(|f| f.name.clone()).collect();
    let measures: Vec<String> = fields.iter().filter(|f| matches!(f.kind, FieldKind::Measure(_))).map(|f| f.name.clone()).collect();
    assert_eq!(listed(&html, "Dimensions"), dims);
    assert_eq!(listed(&html, "Measures"), measures);
    assert!(html.contains("class=\"fchip dim used\" draggable=\"true\" data-change=\"add\" data-value=\"channel\""), "a field in use is marked");
    // A table draws every slot: each well holds its field, an empty one says what it takes.
    assert_eq!(held(&html, "dim").as_deref(), Some("channel"));
    assert_eq!(held(&html, "dim2"), None);
    assert!(html.contains("<span class=\"well-empty\">Drop a field here</span>"));
    assert_eq!(held(&html, "measure3").as_deref(), Some("orders"));
    // A measure's chip says how it is added up; a required well has no remove button, an optional one does.
    assert!(html.contains("aria-label=\"Aggregation of Revenue\"") && html.contains("<option value=\"sum\" selected>Sum</option>"));
    assert!(!html.contains("data-change=\"slot\" data-slot=\"measure\" data-value=\"\""));
    assert!(html.contains("data-change=\"slot\" data-slot=\"measure3\" data-value=\"\""));
    // A KPI draws its value and reference only; a donut its slices and values.
    let kpi = format_pane(&request("en", &doc, None, json!({"visual": "v-kpi-rev"}))).unwrap();
    assert!(!kpi.contains("data-well=\"dim\"") && kpi.contains("data-well=\"measure2\""), "{kpi}");
    let donut = format_pane(&request("en", &doc, None, json!({"visual": "v-donut"}))).unwrap();
    assert!(!donut.contains("data-well=\"dim2\"") && !donut.contains("data-well=\"measure2\""));
    // The source and the dataset it reads are chosen; the dataset says how many visuals share it.
    assert!(html.contains("<option value=\"LEDGER\" selected>ledger · LEDGER</option>"), "{html}");
    assert!(html.contains("<option value=\"q-ledger-pg\" selected>"));
    assert!(html.contains("visuals</option>"));
    // In Japanese, the slots' roles and the field wells.
    let ja = format_pane(&request("ja", &doc, None, json!({"visual": "v-table"}))).unwrap();
    assert!(ja.contains("軸") && ja.contains("積み上げ") && ja.contains("フィールドウェル"));

    // A dimension in a value well is counted (T54), and can only be counted; a measure is taken as it is.
    let mut c = doc.clone();
    apply(&mut c, &change(&doc, json!({"visual": "v-table", "what": "slot", "slot": "measure", "value": "channel"}))["patch"]);
    assert_eq!((visual(&c, "v-table")["measure"].as_str(), &visual(&c, "v-table")["agg"]), (Some("channel"), &json!({"measure": "count"})));
    valid(&c);
    let counted = format_pane(&request("en", &c, None, json!({"visual": "v-table"}))).unwrap();
    assert!(counted.contains("<span class=\"agg-fixed\">Count</span>"), "said, not picked");
    let refused = format_change(&request("en", &c, None, json!({"visual": "v-table", "what": "agg", "slot": "measure", "value": "avg"}))).unwrap_err();
    assert_eq!(refused, "Channel is a dimension: it can only be counted.");
    let mut d = doc.clone();
    apply(&mut d, &change(&doc, json!({"visual": "v-table", "what": "slot", "slot": "measure3", "value": "cost"}))["patch"]);
    assert_eq!(visual(&d, "v-table")["measure3"], "cost");
    valid(&d);
}

/// T53, T54: a click puts a field in the first free well of its kind, a drag moves a chip between wells with its
/// aggregation, and a measure's aggregation is chosen on its chip, stored only when it is not the field's own.
#[test]
fn fields_go_into_wells_by_click_or_drag_and_a_measure_chooses_its_aggregation() {
    let doc = insight();
    // A click on a dimension: the free Stack by well; on a measure when every measure well is full: the Value well.
    let mut d = doc.clone();
    let c = change(&doc, json!({"visual": "v-table", "what": "add", "value": "month"}));
    apply(&mut d, &c["patch"]);
    assert_eq!(visual(&d, "v-table")["dim2"], "month");
    assert!(c["message"].as_str().unwrap().contains("Stack by now shows Month."), "{c}");
    let mut e = d.clone();
    apply(&mut e, &change(&d, json!({"visual": "v-table", "what": "add", "value": "cost"}))["patch"]);
    assert_eq!(visual(&e, "v-table")["measure"], "cost");
    valid(&e);
    // A KPI has no axis well: a dimension clicked there is counted in its Value.
    let mut k = doc.clone();
    apply(&mut k, &change(&doc, json!({"visual": "v-kpi-rev", "what": "add", "value": "channel"}))["patch"]);
    assert_eq!((visual(&k, "v-kpi-rev")["measure"].as_str(), &visual(&k, "v-kpi-rev")["agg"]), (Some("channel"), &json!({"measure": "count"})));
    assert_eq!(visual(&k, "v-kpi-rev")["captions"], json!({"measure": "Count of {}"}), "named as counted wherever it shows");
    valid(&k);

    // The donut's values become an average: stored, said, and in the title it keeps from the fields.
    let mut a = doc.clone();
    let c = change(&doc, json!({"visual": "v-donut", "what": "agg", "slot": "measure", "value": "avg"}));
    apply(&mut a, &c["patch"]);
    assert_eq!(visual(&a, "v-donut")["agg"], json!({"measure": "avg"}));
    assert_eq!(visual(&a, "v-donut")["title"], "Average of Revenue by Channel");
    assert_eq!(c["message"], "Value: Average of Revenue.");
    assert_eq!(visual(&a, "v-donut")["captions"], json!({"measure": "Average of {}"}), "the legend's words, as the title's");
    valid(&a);
    // In the Studio's language, as the title is.
    let mut p = doc.clone();
    apply(&mut p, &format_change(&request("pt", &doc, None, json!({"visual": "v-donut", "what": "agg", "slot": "measure", "value": "avg"}))).map(|s| serde_json::from_str::<Value>(&s).unwrap()).unwrap()["patch"]);
    assert_eq!(visual(&p, "v-donut")["captions"]["measure"].as_str().unwrap().matches("{}").count(), 1);
    assert_ne!(visual(&p, "v-donut")["captions"], visual(&a, "v-donut")["captions"], "Portuguese words: {}", visual(&p, "v-donut")["captions"]);
    valid(&p);
    let html = format_pane(&request("en", &a, None, json!({"visual": "v-donut"}))).unwrap();
    assert!(html.contains("<option value=\"avg\" selected>Average</option>"));
    // Back to the field's own: nothing stored.
    let mut b = a.clone();
    apply(&mut b, &change(&a, json!({"visual": "v-donut", "what": "agg", "slot": "measure", "value": "sum"}))["patch"]);
    assert!(visual(&b, "v-donut").get("agg").is_none() && visual(&b, "v-donut").get("captions").is_none(), "{}", visual(&b, "v-donut"));
    assert_eq!(visual(&b, "v-donut")["title"], "Revenue by Channel");
    // No aggregation on a dimension well.
    assert!(format_change(&request("en", &doc, None, json!({"visual": "v-donut", "what": "agg", "slot": "dim", "value": "avg"}))).is_err());

    // Dragging Orders, counted, from Size to Reference: Size empties, Reference holds it, still counted.
    let mut m = doc.clone();
    apply(&mut m, &change(&doc, json!({"visual": "v-table", "what": "agg", "slot": "measure3", "value": "count"}))["patch"]);
    let before = m.clone();
    apply(&mut m, &change(&before, json!({"visual": "v-table", "what": "move", "slot": "measure2", "from": "measure3", "value": "orders"}))["patch"]);
    let v = visual(&m, "v-table");
    assert_eq!((v["measure2"].as_str(), v.get("measure3")), (Some("orders"), None));
    assert_eq!(v["agg"], json!({"measure2": "count"}));
    valid(&m);
    // Emptying a well drops its aggregation.
    let mut x = m.clone();
    apply(&mut x, &change(&m, json!({"visual": "v-table", "what": "slot", "slot": "measure2", "value": ""}))["patch"]);
    assert!(visual(&x, "v-table").get("agg").is_none());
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

/// The card and text colors, their contrast, and the theme with nothing selected.
#[test]
fn colors_carry_their_contrast_and_the_theme_is_formatted_with_nothing_selected() {
    let doc = insight();
    let html = format_pane(&request("en", &doc, None, json!({"visual": "v-kpi-rev"}))).unwrap();
    assert!(html.contains("Contrast 1") && html.contains("passes WCAG AAA"), "the Auto ink on the white card: {html}");
    // A pale ink on a pale card: allowed, and flagged.
    let mut d = doc.clone();
    apply(&mut d, &change(&doc, json!({"visual": "v-kpi-rev", "what": "bg", "value": "#fdf6e3"}))["patch"]);
    let pale = d.clone();
    apply(&mut d, &change(&pale, json!({"visual": "v-kpi-rev", "what": "ink", "value": "#cccccc"}))["patch"]);
    assert_eq!(visual(&d, "v-kpi-rev")["style"], json!({"bg": "#fdf6e3", "ink": "#cccccc"}));
    let flagged = format_pane(&request("en", &d, None, json!({"visual": "v-kpi-rev"}))).unwrap();
    assert!(flagged.contains("class=\"contrast low\"") && flagged.contains("below WCAG AA"), "{flagged}");
    assert!(flagged.contains("As the theme"), "a reset to the theme's color");
    // Both back to the theme's: no style left.
    let mut e = d.clone();
    apply(&mut e, &change(&d, json!({"visual": "v-kpi-rev", "what": "ink", "value": ""}))["patch"]);
    let f0 = e.clone();
    apply(&mut e, &change(&f0, json!({"visual": "v-kpi-rev", "what": "bg", "value": ""}))["patch"]);
    assert!(visual(&e, "v-kpi-rev").get("style").is_none(), "{}", visual(&e, "v-kpi-rev"));
    assert!(format_change(&request("en", &doc, None, json!({"visual": "v-kpi-rev", "what": "bg", "value": "red"}))).unwrap_err().contains("not a color"));

    // Nothing selected: the theme.
    let theme = format_pane(&request("en", &doc, None, json!({}))).unwrap();
    assert!(theme.contains("data-theme") && theme.contains("data-change=\"card\"") && theme.contains("data-change=\"canvas\""), "{theme}");
    // Whether its readers may write notes (M10).
    assert!(theme.contains("data-change=\"notes\">") || theme.contains("data-change=\"notes\"> "), "off unless its developer turns it on: {theme}");
    let mut n = doc.clone();
    apply(&mut n, &change(&doc, json!({"what": "notes", "value": "true"}))["patch"]);
    assert_eq!(n["notes"], true);
    valid(&n);
    assert!(format_pane(&request("en", &n, None, json!({}))).unwrap().contains("data-change=\"notes\" checked"));
    let mut g = doc.clone();
    let c = change(&doc, json!({"what": "card", "value": "#101830"}));
    assert_eq!(c["patch"][0]["path"], "/theme");
    apply(&mut g, &c["patch"]);
    assert_eq!(g["theme"]["card"], "#101830");
    assert_eq!(g["theme"]["canvas"]["anim"], "aurora", "the rest of the theme is kept");
    let dark = format_pane(&request("en", &g, None, json!({}))).unwrap();
    assert!(dark.contains("passes WCAG AAA"), "the Auto ink turns light on a dark card: {dark}");
    valid(&g);
}

/// Titles follow the slots while they are automatic; a typed title stops that. A read-only insight changes nothing.
#[test]
fn titles_follow_the_slots_until_typed_and_a_read_only_insight_is_left_alone() {
    let mut doc = insight();
    let at = |d: &Value| d["pages"][0]["visuals"].as_array().unwrap().iter().position(|v| v["id"] == "v-bar").unwrap();
    let i = at(&doc);
    doc["pages"][0]["visuals"][i]["titleAuto"] = json!(true);
    let mut d = doc.clone();
    apply(&mut d, &change(&doc, json!({"visual": "v-bar", "what": "slot", "slot": "measure", "value": "margin"}))["patch"]);
    assert_eq!(visual(&d, "v-bar")["title"], "Margin by Channel");
    let typed = d.clone();
    apply(&mut d, &change(&typed, json!({"visual": "v-bar", "what": "title", "value": "Where margin comes from"}))["patch"]);
    assert_eq!((visual(&d, "v-bar")["title"].as_str(), visual(&d, "v-bar")["titleAuto"].as_bool()), (Some("Where margin comes from"), Some(false)));
    let kept = d.clone();
    apply(&mut d, &change(&kept, json!({"visual": "v-bar", "what": "slot", "slot": "measure", "value": "revenue"}))["patch"]);
    assert_eq!(visual(&d, "v-bar")["title"], "Where margin comes from", "a typed title stays");

    let html = format_pane(&request("en", &doc, Some("archived"), json!({"visual": "v-bar"}))).unwrap();
    assert!(html.contains("disabled"), "{html}");
    assert_eq!(format_change(&request("en", &doc, Some("Archived: read-only."), json!({"visual": "v-bar", "what": "title", "value": "x"}))).unwrap_err(), "Archived: read-only.");
}
