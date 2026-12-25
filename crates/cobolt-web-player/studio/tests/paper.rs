// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T79: the band designer. Every change is a patch of the draft that leaves a valid insight, on the insight,
//! model and data sources `cobolt-insight` is tested with.

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::Insight;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight::model::{Aggregation, BandKind, ChartKind, ColumnType, Over, Paper, RowSource, What};
use cobolt_insight::paper::{lay_out, Data, Item, Locale, Run};
use cobolt_insight::validate::validate;
use cobolt_insight_studio::{format_pane, page_add, paper_change, paper_copy, paper_view, templates_pane};
use serde_json::{json, Value};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../cobolt-insight/tests/fixtures/", $name))
    };
}

fn model() -> SemanticModel {
    SemanticModel::from_toml(fixture!("sales.csem")).unwrap()
}

fn sources() -> Vec<DataSource> {
    [fixture!("LEDGER-PG.cdsrc"), fixture!("CUSTMAST.cdsrc"), fixture!("TARGETS.cdsrc"), fixture!("TICKETS.cdsrc")].iter().map(|t| DataSource::from_toml(t).unwrap()).collect()
}

/// The Studio with an insight open: what is selected, and the draft each change goes to.
struct Studio {
    lang: &'static str,
    insight: Value,
    read_only: Option<&'static str>,
    page: String,
    picked: Vec<String>,
    band: Option<u64>,
}

impl Studio {
    fn new(lang: &'static str) -> Studio {
        let mut insight: Value = serde_json::from_str(fixture!("sales-performance-2026.cins")).unwrap();
        insight["queries"].as_array_mut().unwrap().push(json!({ "id": "lines", "name": "Lines", "source": "ledger", "lang": "sql",
            "text": "SELECT c.region, c.segment, l.month, l.channel, l.revenue, l.cost\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id" }));
        Studio { lang, insight, read_only: None, page: String::new(), picked: Vec::new(), band: None }
    }

    fn request(&self, extra: Value) -> String {
        let sources: Vec<Value> = sources().into_iter().map(|s| json!({"rel": "", "source": s})).collect();
        let mut v = json!({
            "lang": self.lang,
            "opened": {"id": self.insight["id"], "insight": self.insight, "state": "created", "readOnly": self.read_only, "errors": [], "warnings": []},
            "catalog": {"model": model(), "sources": sources, "problems": [], "maxRows": 50000},
            "page": self.page, "picked": self.picked, "band": self.band,
        });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v.to_string()
    }

    /// The draft API's `add`, `remove` and `test`.
    fn patch(&mut self, patch: &Value) {
        for op in patch.as_array().unwrap() {
            let (parent, last) = op["path"].as_str().unwrap().rsplit_once('/').unwrap();
            let last = last.replace("~1", "/").replace("~0", "~");
            match op["op"].as_str().unwrap() {
                "test" => assert_eq!(self.insight.pointer(op["path"].as_str().unwrap()), Some(&op["value"])),
                "add" => match self.insight.pointer_mut(parent).unwrap() {
                    Value::Array(a) => a.insert(if last == "-" { a.len() } else { last.parse().unwrap() }, op["value"].clone()),
                    o => o[last] = op["value"].clone(),
                },
                _ => {
                    self.insight.pointer_mut(parent).unwrap().as_array_mut().unwrap().remove(last.parse().unwrap());
                }
            }
        }
        let read: Insight = Insight::from_json(&self.insight.to_string()).expect("the insight reads back");
        let model = model();
        let sources = sources();
        let catalog = Catalog::new(&sources, Some(&model)).unwrap();
        let errors: Vec<String> = validate(&read, &catalog).iter().map(|i| format!("{i:?}")).filter(|i| i.contains("Error")).collect();
        assert!(errors.is_empty(), "{errors:#?}");
    }

    fn add(&mut self, kind: &str) -> Value {
        let made: Value = serde_json::from_str(&page_add(&self.request(json!({ "kind": kind, "query": "lines" }))).unwrap()).unwrap();
        self.patch(&made["patch"]);
        self.page = made["page"].as_str().unwrap().into();
        (self.picked, self.band) = (Vec::new(), None);
        made
    }

    fn try_change(&self, what: &str, value: &str, i: &str) -> Result<Value, String> {
        paper_change(&self.request(json!({ "what": what, "value": value, "i": i }))).map(|t| serde_json::from_str(&t).unwrap())
    }

    fn change(&mut self, what: &str, value: &str, i: &str) -> Value {
        let made = self.try_change(what, value, i).unwrap_or_else(|e| panic!("{what} = {value}: {e}"));
        self.patch(&made["patch"]);
        self.picked = made["picked"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_owned()).collect();
        self.band = made["band"].as_u64();
        made
    }

    fn paper(&self) -> Paper {
        let read = Insight::from_json(&self.insight.to_string()).unwrap();
        read.pages.into_iter().find(|p| p.id == self.page).unwrap().paper.unwrap()
    }

    fn view(&self) -> Value {
        serde_json::from_str(&paper_view(&self.request(json!({}))).unwrap()).unwrap()
    }

    fn band(&self, kind: BandKind) -> usize {
        self.paper().bands.iter().position(|b| b.kind == kind).unwrap()
    }

    /// The one element selected.
    fn picked(&self) -> cobolt_insight::model::Element {
        self.paper().bands.into_iter().flat_map(|b| b.elements).find(|e| e.id == self.picked[0]).unwrap()
    }
}

#[test]
fn every_template_is_a_valid_page_in_every_language() {
    for lang in ["en", "es", "pt", "ja", "zh", "fr"] {
        let mut s = Studio::new(lang);
        for (n, kind) in ["dashboard", "tpl_blank", "tpl_invoice", "tpl_listing", "tpl_terms", "tpl_listing"].into_iter().enumerate() {
            let before = s.insight["pages"].as_array().unwrap().len();
            s.add(kind);
            assert_eq!(s.insight["pages"].as_array().unwrap().len(), before + 1, "{lang} {n}");
            if kind != "dashboard" {
                let view = s.view();
                assert_eq!(view["surface"].as_str().unwrap().matches("data-band=").count(), s.paper().bands.len());
                for part in ["surface", "rail", "inspector"] {
                    assert!(!view[part].as_str().unwrap().contains("style="), "{part}: the Studio's page allows no style in markup");
                }
            }
        }
        assert_eq!(s.page, "listing-2", "a second one has a name of its own");
        assert!(templates_pane(&s.request(json!({}))).unwrap().contains("data-ptemplate=\"tpl_invoice\""));
    }
    let mut s = Studio::new("en");
    s.add("tpl_invoice");
    let p = s.paper();
    assert_eq!(p.groups[0].field, "region");
    assert!(p.groups[0].new_page && p.groups[0].repeat);
    assert!(matches!(&p.rows, RowSource::Query(q) if q == "lines"));
    s.add("tpl_terms");
    assert!(matches!(&s.paper().rows, RowSource::Inline(r) if r.rows.len() == 4));
}

#[test]
fn elements_are_added_moved_resized_copied_and_removed() {
    let mut s = Studio::new("en");
    s.add("tpl_blank");
    for kind in ["text", "field", "summary", "paragraph", "line", "box", "image", "barcode"] {
        if kind == "image" {
            // A picture element needs its picture.
            let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
            s.change("picture", &json!({ "name": "logo/1", "data": png }).to_string(), "");
            s.change("picture", &json!({ "name": "again", "data": png }).to_string(), "");
            assert_eq!(s.insight["pictures"].as_object().unwrap().len(), 1, "the same file is one picture");
        }
        s.change("add", &json!({ "kind": kind }).to_string(), "");
        assert_eq!(s.picked.len(), 1, "{kind}");
        assert!(!s.view()["inspector"].as_str().unwrap().contains("<h3></h3>"));
    }
    assert!(s.try_change("picture", r#"{"name":"x","data":"data:image/png;base64,AAAA"}"#, "").is_err());

    // Dropped on the page header: the strip above it is part of it.
    s.change("add", &json!({ "kind": "field", "field": "channel", "x": 200.0, "y": 30.0 }).to_string(), "");
    let header = s.band(BandKind::PageHeader);
    assert_eq!(s.paper().bands[header].elements.len(), 1);
    let e = s.picked();
    assert!(matches!(&e.what, What::Field(f) if f.field == "channel"));

    // Nudged inside its band, then dragged down into the detail.
    s.change("nudge", r#"{"dx":2,"dy":-500}"#, "");
    assert_eq!((s.picked().x, s.picked().y), (e.x + 2.0, 0.0));
    s.change("move", r#"{"dx":0,"dy":70}"#, "");
    assert!(s.paper().bands[header].elements.is_empty());
    s.change("move", r#"{"dx":100000,"dy":0}"#, "");
    let e = s.picked();
    assert!(e.x + e.w <= s.paper().sheet.printable() && e.x > 400.0);
    s.change("resize", r#"{"dx":-40,"dy":-1000}"#, "");
    assert_eq!((s.picked().w, s.picked().h), (e.w - 40.0, 4.0));

    // Copied, and pasted beside itself.
    let copied: Value = serde_json::from_str(&paper_copy(&s.request(json!({}))).unwrap()).unwrap();
    let was = s.picked.clone();
    s.change("paste", copied["clip"].as_str().unwrap(), "");
    assert_ne!(s.picked, was);
    assert!(s.try_change("paste", r#"{"kind":"powerrustcobol/insight-visual"}"#, "").is_err());
    let count = |s: &Studio| s.paper().bands.iter().map(|b| b.elements.len()).sum::<usize>();
    let before = count(&s);
    let made = s.change("remove", "", "");
    assert_eq!((count(&s), made["message"].as_str().unwrap()), (before - 1, "Removed 1."));
    assert!(s.picked.is_empty());
}

/// A11: the templates as they come, printed with rows for several sheets.
#[test]
fn the_templates_paginate_by_the_rules() {
    let print = |p: &Paper, groups: usize, each: usize| {
        let names = ["month", "quarter", "channel", "revenue", "cost", "margin", "orders", "region", "segment"];
        let numbers = ["revenue", "cost", "margin", "orders"];
        let fields = names.map(|n| (n.to_owned(), if numbers.contains(&n) { ColumnType::Decimal } else { ColumnType::Text })).to_vec();
        let rows = (0..groups * each).map(|i| names.map(|n| Some(if numbers.contains(&n) { "10.50".to_owned() } else if n == p.groups[0].field { format!("G{}", i / each) } else { "x".to_owned() })).to_vec()).collect();
        let run = Run { locale: Locale::of("en-US"), printed: "now".into(), user: "Ana".into(), access: String::new(), insight: "Sales".into() };
        let d = lay_out(p, &Data { fields, rows }, &run);
        assert!(d.problems.is_empty(), "{:?}", d.problems);
        d.sheets.iter().map(|s| s.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let has = |sheet: &[String], t: &str| sheet.iter().any(|l| l == t);

    let mut s = Studio::new("en");
    s.add("tpl_invoice");
    let sheets = print(&s.paper(), 2, 50);
    assert_eq!(sheets.len(), 4);
    for (i, sheet) in sheets.iter().enumerate() {
        // Its header and its own count on each sheet; its totals on its last, with a row above them.
        assert!(has(sheet, "INVOICE") && has(sheet, &format!("Page {} of 2", i % 2 + 1)), "{i}: {sheet:?}");
        assert_eq!(has(sheet, "Subtotal"), i % 2 == 1);
        assert!(has(sheet, "x"), "a sheet of an invoice has a row of it");
    }
    assert!(has(&sheets[1], "525.00") && has(&sheets[1], "52.50") && has(&sheets[1], "577.50"), "{:?}", sheets[1]);

    s.add("tpl_listing");
    let sheets = print(&s.paper(), 3, 40);
    let last = sheets.len();
    assert!(last > 2);
    for (i, sheet) in sheets.iter().enumerate() {
        assert!(has(sheet, "Sales") && has(sheet, "Revenue") && has(sheet, &format!("Page {} of {last}", i + 1)), "{i}: {sheet:?}");
        assert!(!has(sheet, "Subtotal") || has(sheet, "x"), "no total without a row");
    }
    // The totals, then the chart of the three groups.
    assert!(has(&sheets[last - 1], "Total") && has(&sheets[last - 1], "1,260.00") && ["G0", "G1", "G2"].iter().all(|g| has(&sheets[last - 1], g)), "{:?}", sheets[last - 1]);

    s.add("tpl_terms");
    let mut p = s.paper();
    let RowSource::Inline(rows) = &mut p.rows else { panic!() };
    for r in &mut rows.rows {
        r[2] = "A clause of several lines, which goes on. ".repeat(60);
    }
    let run = Run { locale: Locale::of("en-US"), printed: String::new(), user: String::new(), access: String::new(), insight: String::new() };
    let data = Data::inline(rows);
    let d = lay_out(&p, &data, &run);
    let long: usize = d.sheets.iter().flatten().filter(|i| matches!(i, Item::Text { text, .. } if text.starts_with("A clause") || text.contains("goes on"))).count();
    assert!(d.sheets.len() > 1 && d.problems.is_empty() && long > 40, "{} sheets, {long} lines", d.sheets.len());
}

#[test]
fn settings_bands_groups_and_rows_change() {
    let mut s = Studio::new("en");
    s.add("tpl_listing");
    s.change("add", r#"{"kind":"summary","field":"revenue"}"#, "");
    for (what, value) in [("agg", "AVG"), ("over", "over_report"), ("times", "0,10"), ("format", "f_cents"), ("font_size", "18"), ("font_bold", "true"), ("font_align", "center"), ("font_color", "#ff0000"), ("w", "90"), ("field", "cost")] {
        s.change(what, value, "");
    }
    let e = s.picked();
    let What::Summary(sum) = &e.what else { panic!("{e:?}") };
    assert_eq!((sum.field.as_str(), sum.times.as_deref(), sum.font.size, sum.font.bold, e.w), ("cost", Some("0.10"), 18.0, true, 90.0));
    assert!(s.try_change("font_size", "big", "").is_err());

    s.change("add", r#"{"kind":"barcode"}"#, "");
    s.change("barcode", "qr", "");
    s.change("qr", "H", "");
    s.change("barcode", "pdf417", "");
    s.change("pdf417", "4", "");
    assert!(matches!(&s.picked().what, What::Barcode(b) if b.qr.is_none() && b.pdf417 == Some(4)));

    // A chart: in a group, for each value of another field than the group's; over the rows of the band it is in.
    let footer = s.band(BandKind::GroupFooter(0));
    (s.picked, s.band) = (Vec::new(), Some(footer as u64));
    s.change("add", r#"{"kind":"chart"}"#, "");
    let What::Chart(c) = s.picked().what else { panic!() };
    assert_eq!((c.field.as_str(), c.agg, c.over), ("revenue", Aggregation::Sum, Over::Group));
    assert_ne!(c.by, s.paper().groups[0].field);
    let view = s.view();
    assert!(view["inspector"].as_str().unwrap().contains("data-pp=\"marks\"") && !view["inspector"].as_str().unwrap().contains("font_align"));
    for (what, value) in [("chart", "donut"), ("by", "region"), ("over", "over_report"), ("chart_sort", "desc"), ("labels", "false"), ("format", "f_money"), ("marks", "#0d9488"), ("agg", "COUNT")] {
        s.change(what, value, "");
    }
    let What::Chart(c) = s.picked().what else { panic!() };
    assert_eq!((c.kind, c.by.as_str(), c.over, c.labels, c.agg), (ChartKind::Donut, "region", Over::Report, false, Aggregation::Count));
    assert!(!s.view()["inspector"].as_str().unwrap().contains("data-pp=\"marks\""), "a donut has its own colors");
    assert!(s.try_change("chart", "radar", "").is_err());

    // A second group inside the first, then the first taken away: the second moves out.
    s.change("group_add", "channel", "");
    assert_eq!(s.paper().groups.len(), 2);
    s.change("group_new_page", "true", "1");
    s.change("group_remove", "", "0");
    let p = s.paper();
    assert_eq!((p.groups.len(), p.groups[0].field.as_str(), p.groups[0].new_page), (1, "channel", true));
    assert!(p.bands.iter().all(|b| b.kind != BandKind::GroupHeader(1)));

    let footer = s.band(BandKind::GroupFooter(0));
    s.change("band_remove", "", &footer.to_string());
    assert!(s.view()["rail"].as_str().unwrap().contains("data-pp=\"band_add\""));
    s.change("band_add", r#"{"groupFooter":0}"#, "");
    s.change("band_height", "2", "");
    assert_eq!(s.paper().bands[s.band(BandKind::GroupFooter(0))].height, 4.0);
    let header = s.band(BandKind::PageHeader);
    s.change("band_height", "1", &header.to_string());
    assert!(s.paper().bands[header].height > 40.0, "never lower than what it holds");

    for (what, value) in [("orientation", "landscape"), ("sheet_size", "Legal"), ("margin_left", "60"), ("money", "R$ {}"), ("sort", "month"), ("sort_desc", "true")] {
        s.change(what, value, "");
    }
    let p = s.paper();
    assert!((p.sheet.margins[3], p.sort[0].desc, p.money.as_deref()) == (60.0, true, Some("R$ {}")));

    // A sheet of its own size starts as the one it was, and its unit changes without changing the sheet.
    assert!(s.try_change("sheet_width", "100", "").is_err(), "Legal has no width to change");
    let legal = s.paper().sheet.px();
    s.change("sheet_size", "custom", "");
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5;
    assert!(near(s.paper().sheet.px(), legal), "{:?} {legal:?}", s.paper().sheet);
    for (what, value) in [("sheet_width", "101.6"), ("sheet_height", "152.4"), ("sheet_unit", "in")] {
        s.change(what, value, "");
    }
    assert_eq!((s.paper().sheet.size.name(), s.paper().sheet.px()), ("4 × 6 in".to_owned(), (384.0, 576.0)), "whatever the orientation was");
    (s.picked, s.band) = (vec![], None);
    let shown = s.view()["inspector"].as_str().unwrap().to_owned();
    assert!(shown.contains("data-pp=\"sheet_width\"") && !shown.contains("data-pp=\"orientation\""), "{shown}");
    s.change("sheet_size", "Legal", "");
    assert_eq!(s.paper().sheet.px(), legal, "landscape still");
}

/// A sheet too narrow for what is on it closes the elements up, columns in their order, and leaves them alone otherwise.
#[test]
fn a_narrower_sheet_keeps_every_element_on_it() {
    let mut s = Studio::new("en");
    s.add("tpl_listing");
    let places = |s: &Studio| -> Vec<(f64, f64)> { s.paper().bands.iter().flat_map(|b| &b.elements).map(|e| (e.x, e.w)).collect() };
    let was = places(&s);
    s.change("sheet_size", "custom", "");
    s.change("sheet_height", "150", "");
    assert_eq!(places(&s), was, "a sheet as wide as it was");
    s.change("sheet_width", "100", "");
    let (now, whole) = (places(&s), s.paper().sheet.printable());
    let reach = |p: &[(f64, f64)]| p.iter().map(|(x, w)| x + w).fold(0.0, f64::max);
    assert!(reach(&now) <= whole && reach(&now) > whole - 0.1, "{now:?} in {whole}");
    let by = whole / reach(&was);
    assert!(was.iter().zip(&now).all(|(a, b)| (a.0 * by - b.0).abs() < 0.02 && (a.1 * by - b.1).abs() < 0.02), "all by as much: {was:?} {now:?}");
    s.change("sheet_width", "200", "");
    assert_eq!(places(&s), now, "a wider one moves nothing");
    s.change("margin_left", "600", "");
    assert!(reach(&places(&s)) <= s.paper().sheet.printable(), "a margin does as the sheet does");
}

#[test]
fn kept_rows_and_pages_change_and_a_published_page_does_not() {
    let mut s = Studio::new("pt");
    s.add("tpl_terms");
    s.change("inline_add", "", "");
    s.change("inline_cell", "Último", "4:1");
    s.change("inline_remove", "", "0");
    s.change("page_name", " Condições ", "");
    let RowSource::Inline(r) = s.paper().rows else { panic!() };
    assert_eq!((r.rows.len(), r.rows[3][1].as_str()), (4, "Último"));
    assert!(s.view()["inspector"].as_str().unwrap().contains("value=\"Condições\""));
    s.change("page_remove", "", "");
    assert!(!s.insight["pages"].as_array().unwrap().iter().any(|p| p["id"] == "terms"));

    // A dashboard page has its name and removal under the theme's settings.
    s.page = s.insight["pages"][0]["id"].as_str().unwrap().into();
    assert!(format_pane(&s.request(json!({}))).unwrap().contains("data-pp=\"page_name\""));
    while s.insight["pages"].as_array().unwrap().len() > 1 {
        s.page = s.insight["pages"][0]["id"].as_str().unwrap().into();
        s.change("page_remove", "", "");
    }
    s.page = s.insight["pages"][0]["id"].as_str().unwrap().into();
    assert!(s.try_change("page_remove", "", "").is_err(), "the last page stays");

    s.add("tpl_blank");
    s.read_only = Some("v1 is published.");
    assert_eq!(s.try_change("sheet_size", "A4", "").unwrap_err(), "v1 is published.");
    assert!(page_add(&s.request(json!({ "kind": "tpl_blank" }))).is_err());
}
