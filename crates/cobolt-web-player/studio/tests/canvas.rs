// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T35: the Visuals card, a visual dropped on the canvas, and the canvas's player document, on the
//! example's insight, model and data sources.

use std::path::{Path, PathBuf};

use cobolt_insight::cross::FilterValues;
use cobolt_insight::fields::{default_query_text, Catalog};
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::{FormFactor, Insight};
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight::player::PlayerDoc;
use cobolt_insight::validate::validate;
use cobolt_insight_studio::{asked_visual, canvas_doc, copy_visual, drop_visual, paste_visual, remove_visual, visuals_pane};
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

/// The patch's `add`, `remove` and `test` operations, as the draft API applies them (T33).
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
            "remove" => {
                doc.pointer_mut(parent).unwrap().as_array_mut().unwrap().remove(last.parse().unwrap());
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
    assert!(canvas["emptyText"].as_str().unwrap().contains("Data"));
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
    assert_eq!(pane.matches(" disabled>").count(), 16, "{pane}");
    let mut none = request("en", &insight, None);
    none["catalog"]["sources"] = json!([]);
    assert!(drop_visual(&with(none.clone(), json!({"kind": "column"}))).is_err());
    assert!(visuals_pane(&none.to_string()).unwrap().contains("No data source yet"));
    assert!(drop_visual(&with(request("en", &insight, None), json!({"kind": "pyramid"}))).unwrap_err().contains("one of the visuals"));
    let pane = visuals_pane(&request("fr", &insight, None).to_string()).unwrap();
    assert!(pane.contains("data-kind=\"donut\" draggable=\"true\" title=\"Graphique en anneau\">"), "{pane}");
    // M15: every visual the player draws can be added.
    assert_eq!(pane.matches("class=\"tile kind\"").count(), 16, "{pane}");
    assert!(!pane.contains("tile later"), "{pane}");
    for (kind, name) in [("treemap", "Treemap"), ("scatter", "Nuage de points"), ("heatmap", "Carte thermique"), ("bar3d", "Colonnes 3D"), ("cloud", "Nuage de mots"), ("pivot", "Tableau croisé")] {
        assert!(pane.contains(&format!("data-kind=\"{kind}\" draggable=\"true\" title=\"{name}\">")), "{name}: {pane}");
    }
}

/// M15 and the pivot table: a visual is added whole: the fields they cannot be drawn without, from the source's
/// default query, and a title that names what they show.
#[test]
fn the_kinds_with_more_than_two_fields_are_added_whole() {
    let insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    for (kind, slots) in [("treemap", &["dim", "measure"][..]), ("scatter", &["dim", "measure", "measure2"]), ("heatmap", &["dim", "dim2", "measure"]), ("bar3d", &["dim", "dim2", "measure"]), ("pivot", &["dim", "measure"])] {
        let d: Value = serde_json::from_str(&drop_visual(&with(request("en", &insight, None), json!({"kind": kind}))).unwrap()).unwrap();
        assert!(d["needs"].is_null(), "{kind}: {d}");
        let v = d["patch"].as_array().unwrap().iter().map(|p| &p["value"]).find(|v| v["type"] == *kind).unwrap_or_else(|| panic!("{kind}: {d}"));
        for slot in ["dim", "dim2", "measure", "measure2", "measure3"] {
            assert_eq!(v[slot].is_string(), slots.contains(&slot), "{kind} {slot}: {v}");
        }
        let title = v["title"].as_str().unwrap();
        match kind {
            "scatter" => assert!(title.contains(" vs ") && title.contains(" by "), "{title}"),
            "treemap" | "pivot" => assert!(title.contains(" by ") && !title.contains(" and "), "{title}"),
            _ => assert!(title.contains(" by ") && title.contains(" and "), "{title}"),
        }
    }
}

#[test]
fn the_canvas_document_keeps_the_page_when_a_query_does_not_check() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let canvas: Value = serde_json::from_str(&canvas_doc(&request("en", &insight, None).to_string()).unwrap()).unwrap();
    assert!(canvas["broken"].as_object().unwrap().is_empty(), "{}", canvas["broken"]);
    assert_eq!(canvas["pages"].as_array().unwrap().len(), 2);
    let doc = PlayerDoc::from_json(canvas["doc"].as_str().unwrap()).expect("the part reads it");
    assert_eq!(doc.fields.len(), 2);

    // One query broken: its visuals say why, the others still draw, and the part still opens the page.
    let i = insight["queries"].as_array().unwrap().iter().position(|q| q["id"] == "q-ledger-pg").unwrap();
    insight["queries"][i]["text"] = json!("");
    insight["queries"][i]["dataset"] = json!({"tables": [{"table": "ledger", "alias": "l"}], "fields": [{"table": "l", "column": "nps"}]});
    let canvas: Value = serde_json::from_str(&canvas_doc(&request("en", &insight, None).to_string()).unwrap()).unwrap();
    let broken = canvas["broken"].as_object().unwrap();
    assert_eq!(broken.len(), 9, "the nine visuals of LEDGER-PG: {broken:?}");
    assert!(broken["v-line"].as_str().unwrap().starts_with("The query “LEDGER-PG” does not check: nps is not a column of ledger"), "{broken:?}");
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

/// Operator, 2026-12-19: Delete removes the selected visual, ⌘X cuts it, ⌘C copies it, ⌘V pastes it. The draft's undo
/// is the IDE's; what is tested here is what each key sends.
#[test]
fn a_visual_is_removed_cut_copied_and_pasted_back() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let first = insight["pages"][0]["visuals"][0].clone();
    let id = first["id"].as_str().unwrap().to_string();
    let title = first["title"].as_str().unwrap().to_string();
    let count = insight["pages"][0]["visuals"].as_array().unwrap().len();
    let queries = insight["queries"].clone();

    // Removed: the page and the visual are tested first, so a stale page removes nothing; the dataset stays.
    let r: Value = serde_json::from_str(&remove_visual(&with(request("en", &insight, None), json!({"visual": id}))).unwrap()).unwrap();
    let ops: Vec<&str> = r["patch"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["test", "test", "remove"], "{r}");
    assert_eq!(r["removed"], format!("Removed “{title}”. Undo (⌘Z or Ctrl+Z) brings it back."));
    assert_eq!(r["cut"], format!("Cut “{title}”. Paste it with ⌘V or Ctrl+V."));
    let mut cut = insight.clone();
    apply(&mut cut, &r["patch"]);
    assert_eq!(cut["pages"][0]["visuals"].as_array().unwrap().len(), count - 1);
    assert!(!cut["pages"][0]["visuals"].as_array().unwrap().iter().any(|v| v["id"] == json!(id)));
    assert_eq!(cut["queries"], queries, "removing a visual keeps the datasets");

    // A cut pasted back keeps its id, its place and its form factors.
    let clip = r["clip"].as_str().unwrap();
    let p: Value = serde_json::from_str(&paste_visual(&with(request("en", &cut, None), json!({"page": "overview", "clip": clip}))).unwrap()).unwrap();
    assert_eq!((p["visual"].as_str(), p["pasted"].as_str()), (Some(id.as_str()), Some(format!("Pasted “{title}”.").as_str())), "{p}");
    apply(&mut cut, &p["patch"]);
    let back = cut["pages"][0]["visuals"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(back, first, "the same visual, as it was");
    let typed = Insight::from_json(&cut.to_string()).unwrap();
    let (sources, model) = (sources(), model());
    let catalog = Catalog::new(&sources, Some(&model)).unwrap();
    assert!(validate(&typed, &catalog).is_empty(), "the insight with the pasted visual validates");

    // Copied and pasted while the original is there: a new id, and the first free place on Desktop.
    let c: Value = serde_json::from_str(&copy_visual(&with(request("en", &insight, None), json!({"visual": id}))).unwrap()).unwrap();
    assert_eq!(c["copied"], format!("Copied “{title}”. Paste it with ⌘V or Ctrl+V."));
    let p: Value = serde_json::from_str(&paste_visual(&with(request("en", &insight, None), json!({"page": "overview", "clip": c["clip"]}))).unwrap()).unwrap();
    assert_eq!(p["visual"], format!("{id}-copy"));
    apply(&mut insight, &p["patch"]);
    let twin = insight["pages"][0]["visuals"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(twin["layout"].as_object().unwrap().len(), 1, "moved: its other form factors flow from Desktop: {twin}");
    let typed = Insight::from_json(&insight.to_string()).unwrap();
    let page = &typed.pages[0];
    let cell = page.visuals.last().unwrap().layout[&FormFactor::Desktop];
    let others: Vec<_> = cobolt_insight::layout::cards(page, FormFactor::Desktop).into_iter().filter(|x| x.visual.id != format!("{id}-copy")).map(|x| x.cell).collect();
    assert!(others.iter().all(|o| cell.x + cell.w <= o.x || o.x + o.w <= cell.x || cell.y + cell.h <= o.y || o.y + o.h <= cell.y), "{cell:?} overlaps");
    let again: Value = serde_json::from_str(&paste_visual(&with(request("en", &insight, None), json!({"page": "overview", "clip": c["clip"]}))).unwrap()).unwrap();
    assert_eq!(again["visual"], format!("{id}-copy-2"), "ids stay unique");

    // Refused, in the reader's language: text that is not a visual, a visual whose dataset this insight lacks, and a
    // read-only insight.
    let pt = |extra: Value| with(request("pt", &insight, None), extra);
    assert_eq!(paste_visual(&pt(json!({"clip": "hello"}))).unwrap_err(), "A área de transferência não tem nenhum visual para colar.");
    let mut foreign: Value = serde_json::from_str(c["clip"].as_str().unwrap()).unwrap();
    foreign["visual"]["query"] = json!("q-elsewhere");
    let refused = paste_visual(&pt(json!({"clip": foreign.to_string()}))).unwrap_err();
    assert!(refused.contains(&title) && refused.contains("não pode ser colado"), "{refused}");
    let ro = with(request("en", &insight, Some("This insight is read-only.")), json!({"visual": id}));
    assert!(remove_visual(&ro).unwrap_err().contains("read-only"));
    assert!(remove_visual(&with(request("en", &insight, None), json!({"visual": "v-nowhere"}))).is_err());
}

/// Spec 117 T78: a paper report page is not an empty one; its document carries its query's fields, and a query that
/// does not check is said on its card.
#[test]
fn a_paper_page_is_shown_with_its_query() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let query = insight["queries"][0]["id"].clone();
    let page = |id: &str, query: &Value| json!({ "id": id, "name": id, "visuals": [], "paper": { "rows": { "query": query }, "bands": [] } });
    insight["pages"].as_array_mut().unwrap().extend([page("print", &query), page("lost", &json!("nowhere"))]);
    let doc: Value = serde_json::from_str(&canvas_doc(&request("pt", &insight, None).to_string()).unwrap()).unwrap();
    assert_eq!(doc["empty"], json!([]));
    assert!(doc["broken"]["@rows/lost"].as_str().unwrap().contains("nowhere"), "{}", doc["broken"]);
    assert!(doc["broken"].get("@rows/print").is_none(), "{}", doc["broken"]);
    assert_eq!(doc["paperWords"]["print"], "Imprimir ou salvar como PDF");
    assert!(PlayerDoc::from_json(doc["doc"].as_str().unwrap()).is_ok());
}

/// T86: the visual a model planned is added where nothing is, with an id of its own and its title in words.
#[test]
fn an_asked_visual_is_added_to_the_page_as_planned() {
    let mut insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let query = insight["queries"].as_array().unwrap().iter().find(|q| q["id"] == "q-ledger-pg").unwrap()["id"].clone();
    let plan = json!({"type": "bar", "query": query, "title": "Revenue by channel", "dim": "channel", "measure": "revenue", "sort": "desc", "limit": 5});
    let ask = |insight: &Value, plan: &Value| asked_visual(&with(request("en", insight, None), json!({"page": "overview", "plan": plan}))).map(|t| serde_json::from_str::<Value>(&t).unwrap());
    let first = ask(&insight, &plan).unwrap();
    assert_eq!(first["added"], "Added “Revenue by channel”.");
    let ops: Vec<&str> = first["patch"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["test", "add"], "no query is added: {first}");
    apply(&mut insight, &first["patch"]);
    let second = ask(&insight, &plan).unwrap();
    assert_ne!(first["visual"], second["visual"], "ids stay unique");
    apply(&mut insight, &second["patch"]);

    let typed = Insight::from_json(&insight.to_string()).unwrap();
    let cards = cobolt_insight::layout::cards(&typed.pages[0], FormFactor::Desktop);
    let cell = |id: &Value| cards.iter().find(|c| c.visual.id == id.as_str().unwrap()).unwrap().cell;
    let (a, b) = (cell(&first["visual"]), cell(&second["visual"]));
    assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, "{a:?} {b:?}");
    let v = typed.pages[0].visuals.iter().find(|v| v.id == first["visual"].as_str().unwrap()).unwrap();
    assert_eq!((v.dim.as_deref(), v.measure.as_deref(), v.limit, v.title_auto), (Some("channel"), Some("revenue"), 5, false));

    assert!(ask(&insight, &json!({"type": "bar", "query": "q-none", "title": "None"})).is_err(), "a query the insight has not");
    let served = with(request("en", &insight, Some("archived")), json!({"page": "overview", "plan": plan}));
    assert_eq!(asked_visual(&served).unwrap_err(), "archived");
}
