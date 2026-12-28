// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 T7: the filters' editor in the Design step. Each change's patch is applied as the IDE applies it, and the insight it
//! leaves is checked by the engine.

use cobolt_insight::model::DataSource;
use cobolt_insight_studio::doc::Doc;
use cobolt_insight_studio::filters::{self, FilterTexts, Shown, LANGS};
use serde_json::{json, Value};

fn request(insight: &Value, read_only: Option<&str>) -> Doc {
    let ds = DataSource::from_toml(include_str!("../../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc")).unwrap();
    Doc::from_value(&json!({ "opened": { "insight": insight, "readOnly": read_only }, "catalog": { "model": null, "sources": [{ "source": ds }] } })).unwrap()
}

fn insight() -> Value {
    let table = DataSource::from_toml(include_str!("../../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc")).unwrap().table.name;
    json!({ "format": 1, "id": "i", "name": "I", "pages": [{ "id": "p", "name": "P", "visuals": [] }],
        "queries": [{ "id": "q", "name": "Ledger", "source": "LEDGER", "lang": "sql", "text": format!("SELECT *\nFROM {table}") }] })
}

/// The editor's patches: operations on `/filters`, `/filters/-`, `/filters/<n>` and `/filters_at`.
fn apply(insight: &Value, made: &Value) -> Value {
    let mut out = insight.clone();
    for op in made["patch"].as_array().unwrap() {
        if op["path"] == "/filters_at" {
            out["filters_at"] = op["value"].clone();
            continue;
        }
        let at = op["path"].as_str().unwrap().strip_prefix("/filters").unwrap().trim_start_matches('/').to_string();
        match (op["op"].as_str().unwrap(), at.as_str()) {
            ("add", "") => out["filters"] = op["value"].clone(),
            ("add", "-") => out["filters"].as_array_mut().unwrap().push(op["value"].clone()),
            ("replace", n) => out["filters"][n.parse::<usize>().unwrap()] = op["value"].clone(),
            ("remove", n) => {
                out["filters"].as_array_mut().unwrap().remove(n.parse().unwrap());
            }
            other => panic!("{other:?}"),
        }
    }
    let d = request(&out, None);
    let issues = cobolt_insight::validate::validate(&d.insight, &d.catalog().unwrap());
    assert!(issues.is_empty(), "{issues:?}");
    out
}

fn shown(v: Value) -> Shown {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_filter_is_added_changed_and_removed() {
    let t = FilterTexts::of("en");
    let pane = |v: &Value, s: Value| filters::pane(&request(v, None), &shown(s), t);
    let none = insight();
    let html = pane(&none, json!({}));
    assert!(html.contains("data-filteradd=\"revenue\"") && html.contains(t.empty) && !html.contains("data-filtersat"), "{html}");

    // A number starts as a range, and is not offered twice.
    let made = filters::add(&request(&none, None), "revenue", t).unwrap();
    let one = apply(&none, &made);
    assert_eq!((made["filter"].as_str(), one["filters"][0]["kind"].as_str()), (Some("f-revenue"), Some("range")));
    assert_eq!((one["filters_at"].as_str(), made["message"].as_str()), (Some("panel"), Some("revenue added to the filters.")));
    let html = pane(&one, json!({ "open": ["f-revenue"] }));
    assert!(html.contains("data-filterbox=\"f-revenue\"><details open>") && html.contains("data-filterset=\"from\"") && !html.contains("data-filteradd=\"revenue\""), "{html}");
    assert!(!html.contains("value=\"period\""), "a number has no period: {html}");
    // Asked for again, the filter it has is the answer: its funnel opens it.
    assert_eq!(filters::add(&request(&one, None), "revenue", t).unwrap(), json!({ "patch": [], "filter": "f-revenue" }));

    // Its name, and where it starts; an end that is not a number, or after the other, changes nothing.
    let set = |v: &Value, what: &str, value: &str| filters::set(&request(v, None), "f-revenue", what, value);
    let named = apply(&one, &set(&one, "label", "Amount <1>").unwrap());
    assert!(pane(&named, json!({})).contains("<b>Amount &lt;1&gt;</b>"));
    let from = apply(&named, &set(&named, "from", "100").unwrap());
    assert_eq!(from["filters"][0]["default"], json!({ "from": "100" }));
    assert!(set(&from, "to", "much").unwrap_err().contains("is not a number"));
    assert!(set(&from, "to", "50").unwrap_err().contains("is after"));
    assert_eq!(set(&from, "from", "100").unwrap()["patch"], json!([]), "nothing changed, nothing written");
    let label = apply(&from, &set(&from, "label", " ").unwrap());
    assert_ne!(label["filters"][0]["label"], json!(" "), "a filter always has a name");

    // Another kind forgets what the first started with; a list starts with one value a line.
    let list = apply(&from, &set(&from, "kind", "values").unwrap());
    assert!(list["filters"][0].get("default").is_none());
    let list = apply(&list, &set(&list, "values", "10\n\n 20 \n").unwrap());
    assert_eq!(list["filters"][0]["default"], json!({ "values": ["10", "20"] }));
    // The values are ticked among those the Backend offers; a box adds one only where the list is not whole.
    let html = pane(&list, json!({ "offers": { "f-revenue": { "values": ["5", "10", "<b>"], "cut": false } } }));
    let ticks: Vec<&str> = html.split("data-filtertick").skip(1).map(|s| s.split('>').next().unwrap().split(" value=").nth(1).unwrap()).collect();
    assert_eq!(ticks, ["\"20\" checked", "\"5\"", "\"10\" checked", "\"&lt;b&gt;\""], "what is ticked and not offered first; escaped");
    assert!(!html.contains("data-filtervalue"), "{html}");
    let html = pane(&list, json!({ "offers": { "f-revenue": { "values": [], "problem": "The Backend is not running." } } }));
    assert!(html.contains("data-filtervalue") && html.contains("<p>The Backend is not running.</p>"), "{html}");

    // A second one: moved up, it is the first readers see; at the end already, nothing changes.
    let field = html.split("data-filteradd=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let added = filters::add(&request(&list, None), &field, t).unwrap();
    let id = added["filter"].as_str().unwrap().to_string();
    let two = apply(&list, &added);
    let moved = apply(&two, &filters::moved(&request(&two, None), &id, true).unwrap());
    assert_eq!((moved["filters"][0]["id"].as_str(), moved["filters"][1]["id"].as_str()), (Some(id.as_str()), Some("f-revenue")));
    assert_eq!(filters::moved(&request(&moved, None), &id, true).unwrap()["patch"], json!([]));

    // Where readers get them; an insight that never said is a bar, and stays one.
    let bar = apply(&two, &filters::place(&request(&two, None), "bar").unwrap());
    assert_eq!(bar["filters_at"], json!("bar"));
    assert!(pane(&bar, json!({})).contains("<option value=\"bar\" selected>"));
    assert!(filters::place(&request(&two, None), "ceiling").is_err());

    let gone = apply(&list, &filters::remove(&request(&list, None), "f-revenue", t).unwrap());
    assert_eq!(gone["filters"], json!([]));
    assert!(filters::remove(&request(&gone, None), "f-revenue", t).is_err());
}

#[test]
fn a_read_only_insight_shows_its_filters_and_changes_none_and_every_language_has_its_words() {
    let mut v = insight();
    v["filters"] = json!([{ "id": "f", "field": "revenue", "label": "Revenue", "kind": "range" }]);
    let html = filters::pane(&request(&v, Some("Archived")), &shown(json!({ "open": ["f"], "adding": true })), FilterTexts::of("en"));
    assert_eq!(html.matches(" disabled").count(), html.matches("<input").count() + html.matches("<select").count(), "{html}");
    // Its buttons only fold the panel, unfold it, and open the filter.
    assert_eq!(html.matches("<button").count(), 3, "{html}");
    v["queries"] = json!([]);
    v["filters"] = json!([]);
    assert!(filters::pane(&request(&v, None), &Shown::default(), FilterTexts::of("en")).contains("Use a query first"));
    for t in LANGS {
        assert!(t.all_words().iter().all(|s| !s.trim().is_empty()), "{}", t.code);
        assert!(t.clear.contains("{}"), "{}", t.code);
        assert!(t.code == "en" || t.hint != FilterTexts::of("en").hint);
        let words: Vec<String> = t.bar().as_object().unwrap().keys().cloned().collect();
        assert_eq!(words.len(), 19, "{}", t.code);
        for w in [t.chosen, t.only_this, t.filter_on, t.has_filter, t.added, t.removed] {
            assert_eq!(w.matches("{}").count(), 1, "{}: {w}", t.code);
        }
    }
}

/// A period starts with the month it is, which leaves nothing to write; the days are written when they are chosen.
#[test]
fn a_period_starts_with_the_current_month_or_with_the_days_written() {
    let t = FilterTexts::of("en");
    let mut v = insight();
    v["filters"] = json!([{ "id": "f", "field": "month", "label": "Month", "kind": "period", "default": { "during": "current-month" } }]);
    let pane = |v: &Value| filters::pane(&request(v, None), &shown(json!({ "open": ["f"] })), t);
    let html = pane(&v);
    assert!(html.contains("<option value=\"current-month\" selected>This month</option>") && html.contains(">This month</span>"), "{html}");
    assert!(!html.contains("type=\"date\"") && !html.contains(t.every_row), "{html}");
    // The patch is read as it is: the example's month is a text, which a period is not for.
    let set = |v: &Value, what: &str, value: &str| filters::set(&request(v, None), "f", what, value).map(|c| c["patch"][0]["value"].clone());
    let days = set(&v, "during", "").unwrap();
    assert!(days.get("default").is_none(), "{days}");
    v["filters"][0] = days;
    let html = pane(&v);
    assert!(html.matches("type=\"date\"").count() == 2 && html.contains(t.every_row) && html.contains("<option value=\"\" selected>"), "{html}");
    v["filters"][0] = set(&v, "from", "2026-12-24").unwrap();
    assert_eq!(v["filters"][0]["default"], json!({ "from": "2026-12-24" }));
    assert_eq!(set(&v, "during", "current-month").unwrap()["default"], json!({ "during": "current-month" }));
    // Any period of the calendar's list, and nothing else.
    assert_eq!(html.matches("<option value=\"last-").count(), 6);
    assert_eq!(set(&v, "during", "last-30-days").unwrap()["default"], json!({ "during": "last-30-days" }));
    assert!(set(&v, "during", "next-month").unwrap_err().contains("next-month is not a period"));
    // A list turned into a period starts as a new one does.
    v["filters"][0] = json!({ "id": "f", "field": "month", "label": "Month", "kind": "values", "default": { "values": ["2026-01"] } });
    assert_eq!(set(&v, "kind", "period").unwrap()["default"], json!({ "during": "current-month" }));
}
