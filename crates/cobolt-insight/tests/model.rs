// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `insight.cins` (spec 117 T4): strict reading with the path of a bad member, and canonical
//! writing, so a version's bytes are reproducible. The fixture is the approved prototype's
//! sample insight in format 1, written by an independent canonical writer (Python's
//! `json.dumps(sort_keys=True, indent=2, ensure_ascii=False)`), so the round trip checks this
//! crate's writer against another one, not against itself.

use cobolt_insight::model::{CanvasKind, Color, FormFactor, Insight, Lang, VisualKind, FORMAT};
use cobolt_insight::sql;

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");

fn err(text: &str) -> cobolt_insight::model::ModelError {
    Insight::from_json(text).expect_err("the text must be refused")
}

#[test]
fn model_the_sample_round_trips_byte_for_byte() {
    let ins = Insight::from_json(SAMPLE).expect("the sample reads");
    assert_eq!(ins.format, FORMAT);
    assert_eq!(ins.id, "sales-performance-2026");
    assert_eq!(ins.pages.len(), 2);
    assert_eq!(ins.pages.iter().map(|p| p.visuals.len()).sum::<usize>(), 15);
    assert_eq!(ins.queries.len(), 2);
    let heat = &ins.pages[0].visuals[7];
    assert_eq!((heat.id.as_str(), heat.kind, heat.title_auto), ("v-heat", VisualKind::Heatmap, false));
    assert_eq!(heat.layout[&FormFactor::Desktop].w, 6);
    assert_eq!(ins.theme.canvas.kind, CanvasKind::Color);

    assert_eq!(ins.to_json(), SAMPLE, "the canonical writer must give the fixture's bytes back");
    assert_eq!(Insight::from_json(&ins.to_json()).unwrap(), ins);

    // Every visual names a query of the insight, and every query is in the grammar of §7.4.
    for p in &ins.pages {
        for v in &p.visuals {
            assert!(ins.queries.iter().any(|q| q.id == v.query), "{} reads {}", v.id, v.query);
        }
    }
    for q in &ins.queries {
        assert_eq!(q.lang, Lang::Sql);
        sql::parse(&q.text, q.lang.into()).unwrap_or_else(|e| panic!("{}: {e}", q.id));
    }
}

#[test]
fn model_an_unknown_field_is_an_error_naming_its_path() {
    let text = SAMPLE.replacen("\"id\": \"v-line\",", "\"colour\": \"red\",\n          \"id\": \"v-line\",", 1);
    let e = err(&text);
    assert_eq!(e.path, "pages[0].visuals[4].colour", "{e}");
    assert!(e.message.starts_with("unknown field `colour`"), "{e}");
    assert!(e.line > 0, "an unknown field has a line: {e}");

    // The prototype's own header fields are not format 1.
    let text = SAMPLE.replacen("{\n  \"format\": 1,", "{\n  \"$schema\": \"powerrustcobol://schemas/insight/2.0\",\n  \"format\": 1,", 1);
    assert_eq!(err(&text).path, "$schema");

    // Inside the theme, and inside a query.
    let text = SAMPLE.replacen("\"kind\": \"color\"", "\"kind\": \"color\",\n      \"blur\": 4", 1);
    assert_eq!(err(&text).path, "theme.canvas.blur");
    let text = SAMPLE.replacen("\"lang\": \"sql\",", "\"lang\": \"sql\",\n      \"cache\": true,", 1);
    assert_eq!(err(&text).path, "queries[0].cache");
}

#[test]
fn model_a_wrong_value_names_its_path() {
    let text = SAMPLE.replacen("\"sort\": \"desc\"", "\"sort\": \"sideways\"", 1);
    let e = err(&text);
    assert_eq!(e.path, "pages[0].visuals[5].sort", "{e}");
    assert!(e.message.contains("unknown variant `sideways`"), "{e}");

    let text = SAMPLE.replacen("\"type\": \"donut\"", "\"type\": \"pie\"", 1);
    assert_eq!(err(&text).path, "pages[0].visuals[5].type");

    let text = SAMPLE.replacen("\"kind\": \"color\"", "\"kind\": \"color\"\n    },\n    \"card\": \"beige\",\n    \"x\": {", 1);
    let e = err(&text);
    assert_eq!(e.path, "theme.card", "{e}");
    assert!(e.message.contains("`beige` is not a color; write #rrggbb"), "{e}");

    let text = SAMPLE.replacen("\"w\": 8,", "\"w\": -8,", 1);
    assert_eq!(err(&text).path, "pages[0].visuals[4].layout.desktop.w");
}

#[test]
fn model_a_missing_field_names_its_object() {
    let text = SAMPLE.replacen("          \"query\": \"q-sales-all-sources\",\n", "", 1);
    let e = err(&text);
    assert_eq!(e.path, "pages[0].visuals[0]", "{e}");
    assert_eq!(e.message, "missing field `query`");
}

#[test]
fn model_a_newer_or_missing_format_is_refused_first() {
    let newer = SAMPLE.replacen("\"format\": 1,", "\"format\": 2,\n  \"widgets\": [],", 1);
    let e = err(&newer);
    assert_eq!(e.path, "format");
    assert!(e.message.starts_with("format 2 is not one this version reads"), "{e}");

    let none = SAMPLE.replacen("  \"format\": 1,\n", "", 1);
    assert_eq!(err(&none).path, "format");

    let no_pages = r#"{"format": 1, "id": "a", "name": "A", "model": "m.csem", "pages": []}"#;
    assert_eq!(err(no_pages).path, "pages");
}

#[test]
fn model_null_reads_as_unset_and_is_left_out() {
    // As the prototype writes a visual: every slot present, unset ones as null.
    let text = r##"{
      "format": 1, "id": "a", "name": "A", "model": "insights/models/sales.csem",
      "pages": [{"id": "p", "name": "P", "where": null, "visuals": [
        {"id": "v", "type": "kpi", "title": "Revenue", "titleAuto": true, "dim": null, "dim2": null,
         "measure": "revenue", "measure2": null, "measure3": null, "sort": "natural", "limit": 0,
         "scheme": "spectrum", "labels": true, "anim": true, "where": null, "hide": {},
         "layout": {"desktop": {"x": 0, "y": 0, "w": 3, "h": 2}, "phone": {"x": 0, "y": 0, "w": 4, "h": 2}},
         "style": {"bg": "#FDF6E3", "ink": null}, "query": "q"}]}],
      "queries": [{"id": "q", "name": "Q", "source": "tickets", "lang": "partiql", "text": "SELECT * FROM tickets"}],
      "theme": {"canvas": {"kind": "color", "color": null, "anim": "aurora", "image": null}, "card": "#fdf6e3", "ink": null}
    }"##;
    let ins = Insight::from_json(text).unwrap();
    let v = &ins.pages[0].visuals[0];
    assert_eq!(v.dim, None);
    assert_eq!(v.style.as_ref().unwrap().bg.as_ref().unwrap().rgb(), (0xfd, 0xf6, 0xe3));
    assert_eq!(ins.queries[0].lang, Lang::Partiql);
    let out = ins.to_json();
    assert!(!out.contains("null"), "{out}");
    assert!(!out.contains("\"hide\""), "an empty hide is left out: {out}");
    assert!(out.contains("\"bg\": \"#FDF6E3\""), "a color keeps its case: {out}");
    // Desktop before phone: form factors sort by name in the file.
    assert!(out.find("\"desktop\"").unwrap() < out.find("\"phone\"").unwrap());
    assert_eq!(Insight::from_json(&out).unwrap().to_json(), out, "the canonical form is a fixed point");
}

#[test]
fn model_an_svg_background_round_trips_with_its_escapes() {
    let ins = Insight::from_json(SAMPLE).unwrap();
    let mut with_image = ins.clone();
    with_image.theme.canvas.kind = CanvasKind::Image;
    with_image.theme.canvas.color = Color::parse("#101830");
    with_image.theme.canvas.image = Some(cobolt_insight::model::CanvasImage {
        name: "contours.svg".into(),
        svg: "<svg xmlns=\"http://www.w3.org/2000/svg\">\n\t<path d=\"M0 0\"/> \\ café \u{1}</svg>".into(),
        fit: cobolt_insight::model::Fit::Tile,
        opacity: 0.6,
    });
    let out = with_image.to_json();
    assert!(out.contains(r#""svg": "<svg xmlns=\"http://www.w3.org/2000/svg\">\n\t<path d=\"M0 0\"/> \\ café \u0001</svg>""#), "{out}");
    assert!(out.contains("\"opacity\": 0.6"), "{out}");
    let back = Insight::from_json(&out).unwrap();
    assert_eq!(back, with_image);
    assert_eq!(back.to_json(), out);
}
