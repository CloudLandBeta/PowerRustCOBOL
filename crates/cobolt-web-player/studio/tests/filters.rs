// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 T7: the Queries step's filters editor. Each change's patch is applied as the IDE applies it, and the insight it
//! leaves is checked by the engine.

use cobolt_insight::model::DataSource;
use cobolt_insight_studio::doc::Doc;
use cobolt_insight_studio::filters::{self, FilterTexts, LANGS};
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

/// The editor's patches: one operation on `/filters`, `/filters/-` or `/filters/<n>`.
fn apply(insight: &Value, made: &Value) -> Value {
    let mut out = insight.clone();
    for op in made["patch"].as_array().unwrap() {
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

#[test]
fn a_filter_is_added_changed_and_removed() {
    let t = FilterTexts::of("en");
    let none = insight();
    let html = filters::pane(&request(&none, None), None, t);
    assert!(html.contains("data-filteradd") && html.contains("<option value=\"revenue\">"), "{html}");

    // A number starts as a range, and is not offered twice.
    let made = filters::add(&request(&none, None), "revenue").unwrap();
    let one = apply(&none, &made);
    assert_eq!((made["filter"].as_str(), one["filters"][0]["kind"].as_str()), (Some("f-revenue"), Some("range")));
    let html = filters::pane(&request(&one, None), Some("f-revenue"), t);
    assert!(html.contains("data-filterbox=\"f-revenue\" open") && html.contains("data-filterset=\"from\"") && !html.contains("<option value=\"revenue\">"), "{html}");
    assert!(!html.contains("value=\"period\""), "a number has no period: {html}");
    assert!(filters::add(&request(&one, None), "revenue").unwrap_err().contains("has a filter already"));

    // Its name, and where it starts; an end that is not a number, or after the other, changes nothing.
    let set = |v: &Value, what: &str, value: &str| filters::set(&request(v, None), "f-revenue", what, value);
    let named = apply(&one, &set(&one, "label", "Amount <1>").unwrap());
    assert!(filters::pane(&request(&named, None), None, t).contains("<b>Amount &lt;1&gt;</b>"));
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
    let html = filters::pane(&request(&list, None), None, t);
    assert!(html.contains(">10\n20</textarea>"), "{html}");

    let gone = apply(&list, &filters::remove(&request(&list, None), "f-revenue").unwrap());
    assert_eq!(gone["filters"], json!([]));
    assert!(filters::remove(&request(&gone, None), "f-revenue").is_err());
}

#[test]
fn a_read_only_insight_shows_its_filters_and_changes_none_and_every_language_has_its_words() {
    let mut v = insight();
    v["filters"] = json!([{ "id": "f", "field": "revenue", "label": "Revenue", "kind": "range" }]);
    let html = filters::pane(&request(&v, Some("Archived")), Some("f"), FilterTexts::of("en"));
    assert_eq!(html.matches(" disabled").count(), html.matches("<input").count() + html.matches("<select").count() + html.matches("<button").count(), "{html}");
    v["queries"] = json!([]);
    v["filters"] = json!([]);
    assert!(filters::pane(&request(&v, None), None, FilterTexts::of("en")).contains("Use a query first"));
    for t in LANGS {
        assert!(t.all_words().iter().all(|s| !s.trim().is_empty()), "{}", t.code);
        assert!(t.clear.contains("{}"), "{}", t.code);
        assert!(t.code == "en" || t.hint != FilterTexts::of("en").hint);
        let words: Vec<String> = t.bar().as_object().unwrap().keys().cloned().collect();
        assert_eq!(words.len(), 8, "{}", t.code);
    }
}
