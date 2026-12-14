// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T35: the Visuals pane, a visual dropped on the canvas, and the canvas's player document, on the
//! example's insight, model and data sources.

use std::path::{Path, PathBuf};

use cobolt_insight::cross::FilterValues;
use cobolt_insight::fields::{default_query_text, Catalog};
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::{FormFactor, Insight};
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight::player::PlayerDoc;
use cobolt_insight::validate::validate;
use cobolt_insight_studio::{canvas_doc, drop_visual, visuals_pane};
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

/// `{"lang", "opened", "catalog"}` for `insight`, as `api/insight` and `api/catalog` answer.
fn request(lang: &str, insight: &Value, read_only: Option<&str>) -> Value {
    let sources: Vec<Value> = sources().into_iter().map(|s| json!({"rel": "", "source": s})).collect();
    json!({
        "lang": lang,
        "opened": {"id": insight["id"], "insight": insight, "state": "created", "readOnly": read_only, "errors": [], "warnings": []},
        "catalog": {"model": model(), "sources": sources, "problems": [], "maxRows": 50000},
    })
}

fn with(mut v: Value, extra: Value) -> String {
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// The patch's `add` and `test` operations, as the draft API applies them (T33).
fn apply(doc: &mut Value, patch: &Value) {
    for op in patch.as_array().unwrap() {
        let path = op["path"].as_str().unwrap();
        let (parent, last) = path.rsplit_once('/').unwrap();
        match op["op"].as_str().unwrap() {
            "test" => assert_eq!(doc.pointer(path).unwrap(), &op["value"], "test {path}"),
            "add" if last == "-" => doc.pointer_mut(parent).unwrap().as_array_mut().unwrap().push(op["value"].clone()),
            "add" => {
                doc.pointer_mut(parent).unwrap().as_object_mut().unwrap().insert(last.to_string(), op["value"].clone());
            }
            other => panic!("unexpected op {other}"),
        }
    }
}

fn drop(insight: &Value, page: &str, kind: &str) -> Value {
    serde_json::from_str(&drop_visual(&with(request("en", insight, None), json!({"page": page, "kind": kind}))).unwrap()).unwrap()
}

/// T35's Verify: a column chart dropped reads the first source's default query, with no error state.
#[test]
fn a_dropped_column_chart_reads_the_default_query_and_is_valid() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let queries = insight["queries"].as_array().unwrap().len();
    let d = drop(&insight, "overview", "column");
    // The example has no default query on LEDGER yet: the drop adds it, then the visual.
    let ops: Vec<&str> = d["patch"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["add", "test", "add"], "{d}");
    // The first source's (Default) query, as a dataset (T52): the IDE writes its text when it stores the draft.
    assert_eq!(d["patch"][0]["value"]["dataset"], json!({"tables": [{"table": "ledger"}], "all": true}), "the first source's (Default) query");
    assert!(d["patch"][0]["value"].get("text").is_none(), "{d}");
    assert_eq!(d["visual"], "v-column");
    apply(&mut insight, &d["patch"]);
    assert_eq!(insight["queries"].as_array().unwrap().len(), queries + 1);

    let mut typed = Insight::from_json(&insight.to_string()).unwrap();
    for q in &mut typed.queries {
        q.settle();
    }
    let added = typed.queries.iter().find(|q| q.id == "q-ledger").unwrap();
    assert_eq!(added.text, default_query_text(&sources()[0]), "stored as the text a default query has always had");
    let page = &typed.pages[0];
    let v = page.visuals.iter().find(|v| v.id == "v-column").unwrap();
    assert_eq!(v.query, "q-ledger", "{v:?}");
    assert_eq!((v.dim.as_deref(), v.measure.as_deref()), (Some("month"), Some("revenue")), "the first dimension and measure");
    assert_eq!(v.title, "Revenue by Month", "the labels as the model writes them");
    assert!(v.title_auto && d["needs"].is_null());
    // Placed where nothing is, on Desktop; the other form factors flow.
    let cell = v.layout[&FormFactor::Desktop];
    let others: Vec<_> = cobolt_insight::layout::cards(page, FormFactor::Desktop).into_iter().filter(|c| c.visual.id != "v-column").map(|c| c.cell).collect();
    assert!(others.iter().all(|c| cell.x + cell.w <= c.x || c.x + c.w <= cell.x || cell.y + cell.h <= c.y || c.y + c.h <= cell.y), "{cell:?} overlaps");
    assert_eq!((cell.w, v.layout.len()), (6, 1));

    // No error state: the insight validates, and the Backend can build the visual's statement.
    let sources = sources();
    let model = model();
    let catalog = Catalog::new(&sources, Some(&model)).unwrap();
    let issues = validate(&typed, &catalog);
    assert!(issues.is_empty(), "{issues:?}");
    let query = typed.queries.iter().find(|q| q.id == v.query).unwrap();
    let frozen = cobolt_insight::sql::parse(&query.text, query.lang.into()).unwrap();
    let (sent, _) = cobolt_insight::service::statement_for(&typed, page, v, &frozen, &catalog, &FilterValues::default()).unwrap_or_else(|e| panic!("{}", e.1.message));
    let sent = sent.to_string();
    let doc = PlayerDoc::freeze(&typed, &catalog).unwrap();
    assert!(cobolt_insight::cross::ready(v, doc.fields_of(v)).is_ok());
    assert!(sent.contains("SUM(") && sent.contains("GROUP BY"), "{sent}");

    // A second drop on the same source shares the query; a KPI is a third of a column's width.
    let k = drop(&insight, "overview", "kpi");
    let ops: Vec<&str> = k["patch"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["test", "add"], "the default query is reused: {k}");
    assert_eq!(k["patch"][1]["value"]["query"], "q-ledger");
    assert_eq!(k["title"], "Revenue");
    assert_eq!(k["patch"][1]["value"]["layout"]["desktop"]["w"], 3);
    apply(&mut insight, &k["patch"]);
    let again = drop(&insight, "overview", "column");
    assert_eq!(again["visual"], "v-column-2", "ids stay unique");
}

#[test]
fn a_blank_insight_gets_its_first_query_and_visual_in_any_language() {
    let blank = json!({"format": 1, "id": "board", "name": "Board", "model": "insights/models/sales.csem", "pages": [{"id": "page-1", "name": "Page 1", "visuals": []}]});
    let canvas: Value = serde_json::from_str(&canvas_doc(&request("en", &blank, None).to_string()).unwrap()).unwrap();
    assert_eq!(canvas["empty"], json!(["page-1"]));
    assert!(canvas["emptyText"].as_str().unwrap().contains("Visuals pane"));
    let d: Value = serde_json::from_str(&drop_visual(&with(request("pt", &blank, None), json!({"kind": "donut"}))).unwrap()).unwrap();
    assert_eq!(d["title"], "Revenue por Month", "the title in the Studio's language, the labels the model's");
    assert_eq!(d["added"], "“Revenue por Month” adicionado.");
    assert_eq!(d["patch"][0]["path"], "/queries", "the blank insight has no queries member: the first adds it");
    assert_eq!(d["patch"][2]["path"], "/pages/0/visuals", "nor its page a visual");
    let mut insight = blank.clone();
    insight["pages"][0].as_object_mut().unwrap().remove("visuals");
    apply(&mut insight, &d["patch"]);
    assert_eq!(insight["queries"][0]["id"], "q-ledger");
    let ja: Value = serde_json::from_str(&drop_visual(&with(request("ja", &blank, None), json!({"kind": "line"}))).unwrap()).unwrap();
    assert_eq!(ja["title"], "Month別のRevenue");
}

#[test]
fn nothing_is_added_to_a_read_only_insight_or_without_a_source() {
    let insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let ro = request("en", &insight, Some("A published version is read-only."));
    assert!(drop_visual(&with(ro.clone(), json!({"kind": "column"}))).unwrap_err().contains("read-only"));
    let pane = visuals_pane(&ro.to_string()).unwrap();
    assert_eq!(pane.matches(" disabled>").count(), 8, "{pane}");
    let mut none = request("en", &insight, None);
    none["catalog"]["sources"] = json!([]);
    assert!(drop_visual(&with(none.clone(), json!({"kind": "column"}))).is_err());
    assert!(visuals_pane(&none.to_string()).unwrap().contains("No data source yet"));
    assert!(drop_visual(&with(request("en", &insight, None), json!({"kind": "scatter"}))).unwrap_err().contains("eight visuals"), "Phase 1 has eight");
    let pane = visuals_pane(&request("fr", &insight, None).to_string()).unwrap();
    assert!(pane.contains("data-kind=\"donut\" draggable=\"true\" title=\"Graphique en anneau\">"), "named on the folded rail (T48): {pane}");
    // T45: the four visuals the player does not draw yet are shown as tiles, disabled, with their reason; none can be dropped.
    assert_eq!(pane.matches("class=\"tile kind\"").count(), 8, "{pane}");
    assert_eq!(pane.matches("class=\"tile later\" disabled aria-disabled=\"true\" title=\"").count(), 4, "{pane}");
    for name in ["Treemap", "Nuage de points", "Carte thermique", "Colonnes 3D"] {
        assert!(pane.contains(&format!("title=\"{name} — Pas encore dans cette version.\"")), "{name}: {pane}");
    }
    assert!(!pane.contains("data-kind=\"treemap\""), "a later tile has no kind to drop");
}

#[test]
fn the_canvas_document_keeps_the_page_when_a_query_does_not_check() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let canvas: Value = serde_json::from_str(&canvas_doc(&request("en", &insight, None).to_string()).unwrap()).unwrap();
    assert!(canvas["broken"].as_object().unwrap().is_empty(), "{}", canvas["broken"]);
    assert_eq!(canvas["pages"].as_array().unwrap().len(), 2);
    let doc = PlayerDoc::from_json(canvas["doc"].as_str().unwrap()).expect("the part reads it");
    assert_eq!(doc.fields.len(), 2);

    // One dataset broken: its visuals say why, the others still draw, and the part still opens the page.
    let i = insight["queries"].as_array().unwrap().iter().position(|q| q["id"] == "q-ledger-pg").unwrap();
    insight["queries"][i]["text"] = json!("");
    insight["queries"][i]["dataset"] = json!({"tables": [{"table": "ledger", "alias": "l"}], "fields": [{"table": "l", "column": "nps"}]});
    let canvas: Value = serde_json::from_str(&canvas_doc(&request("en", &insight, None).to_string()).unwrap()).unwrap();
    let broken = canvas["broken"].as_object().unwrap();
    assert_eq!(broken.len(), 9, "the nine visuals of LEDGER-PG: {broken:?}");
    assert!(broken["v-line"].as_str().unwrap().starts_with("The dataset “LEDGER-PG” does not check: nps is not a column of ledger"), "{broken:?}");
    PlayerDoc::from_json(canvas["doc"].as_str().unwrap()).expect("still opens");
}

/// T55: Preview's filter bar is named, and each chip's × says what it clears, in the Studio's language.
#[test]
fn the_canvas_names_preview_s_filter_bar_in_every_language() {
    let insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for lang in ["en", "es", "pt", "ja", "zh", "fr"] {
        let canvas: Value = serde_json::from_str(&canvas_doc(&request(lang, &insight, None).to_string()).unwrap()).unwrap();
        let (bar, clear) = (canvas["filtersLabel"].as_str().unwrap(), canvas["clearChip"].as_str().unwrap());
        assert!(!bar.is_empty(), "{lang}");
        assert_eq!(clear.matches("{}").count(), 1, "{lang}: the chip's text goes in once: {clear}");
        seen.insert(clear.to_string());
    }
    assert_eq!(seen.len(), 6, "each language its own: {seen:?}");
    let en: Value = serde_json::from_str(&canvas_doc(&request("en", &insight, None).to_string()).unwrap()).unwrap();
    assert_eq!((en["filtersLabel"].as_str(), en["clearChip"].as_str()), (Some("Filters"), Some("Clear {}")));
}
