// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Paper report pages (spec 117 §12): the pagination rules of §12.6, the tokens, the totals and the checks (A11, A13).

use cobolt_insight::model::{ColumnType, InlineRows, Paper};
use cobolt_insight::paper::{lay_out, metrics, pdf, problems, svg, Data, Document, Item, Locale, Run};
use serde_json::{json, Value};

fn paper(v: Value) -> Paper {
    serde_json::from_value(v).unwrap()
}

fn run() -> Run {
    Run { locale: Locale::of("en-US"), printed: "12/24/2026 09:00".into(), user: "Bruno Costa".into(), access: "region = South".into(), insight: "Invoices".into(), ..Run::default() }
}

fn el(id: &str, x: f64, y: f64, w: f64, h: f64, what: Value) -> Value {
    json!({ "id": id, "x": x, "y": y, "w": w, "h": h, "what": what })
}

fn text(id: &str, t: &str) -> Value {
    el(id, 0.0, 0.0, 400.0, 20.0, json!({ "text": { "text": t } }))
}

/// Every line of text of a sheet.
fn lines(d: &Document, sheet: usize) -> Vec<String> {
    d.sheets[sheet].iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect()
}

/// Invoice lines: `(invoice, item, amount)`.
fn invoices(rows: &[(&str, &str, &str)]) -> Data {
    Data {
        fields: vec![("invoice".into(), ColumnType::Text), ("item".into(), ColumnType::Text), ("amount".into(), ColumnType::Decimal)],
        rows: rows.iter().map(|(a, b, c)| vec![Some((*a).to_owned()), Some((*b).to_owned()), Some((*c).to_owned())]).collect(),
    }
}

/// Sheets of 1056 px with margins of 48: 960 px, of which the page header and footer take 40.
fn invoice_page(new_page: bool, detail: f64) -> Paper {
    paper(json!({
        "sheet": { "size": "letter" },
        "rows": { "query": "lines" },
        "groups": [{ "field": "invoice", "newPage": new_page, "repeat": true }],
        "money": "$ {}",
        "bands": [
            { "kind": "pageHeader", "height": 20.0, "elements": [text("ph", "Invoice {invoice} page {gpage} of {gpages}")] },
            { "kind": { "groupHeader": 0 }, "height": 40.0, "elements": [text("gh", "HEAD {invoice}")] },
            { "kind": "detail", "height": detail, "zebra": true, "elements": [
                el("item", 0.0, 0.0, 200.0, 20.0, json!({ "field": { "field": "item" } })),
                el("amount", 300.0, 0.0, 100.0, 20.0, json!({ "field": { "field": "amount", "format": "cents", "font": { "align": "right" } } })),
            ] },
            { "kind": { "groupFooter": 0 }, "height": 60.0, "elements": [
                el("total", 200.0, 0.0, 200.0, 20.0, json!({ "summary": { "field": "amount", "agg": "sum", "format": "cents" } })),
                el("tax", 200.0, 20.0, 200.0, 20.0, json!({ "summary": { "field": "amount", "agg": "sum", "times": "0.1", "format": "cents" } })),
            ] },
            { "kind": "pageFooter", "height": 20.0, "elements": [text("pf", "Sheet {page}/{pages} by {user} ({access})")] },
        ]
    }))
}

#[test]
fn each_group_starts_a_sheet_and_counts_its_own() {
    // 100 px a row: a sheet has 920 px, so 8 rows and the header, and the footer goes with a row.
    let mut rows: Vec<(&str, String, &str)> = (1..=12).map(|i| ("A-1", format!("a{i}"), "10")).collect();
    rows.extend((1..=2).map(|i| ("B-2", format!("b{i}"), "2.5")));
    let rows: Vec<(&str, &str, &str)> = rows.iter().map(|(a, b, c)| (*a, b.as_str(), *c)).collect();
    let d = lay_out(&invoice_page(true, 100.0), &invoices(&rows), &run());
    assert_eq!(d.sheets.len(), 3);
    let first: Vec<String> = (0..3).map(|s| lines(&d, s)[0].clone()).collect();
    assert_eq!(first, ["Invoice A-1 page 1 of 2", "Invoice A-1 page 2 of 2", "Invoice B-2 page 1 of 1"]);
    let last: Vec<String> = (0..3).map(|s| lines(&d, s).pop().unwrap()).collect();
    assert_eq!(last, ["Sheet 1/3 by Bruno Costa (region = South)", "Sheet 2/3 by Bruno Costa (region = South)", "Sheet 3/3 by Bruno Costa (region = South)"]);
    // The header is repeated on the sheet that continues the group.
    assert!(lines(&d, 1).contains(&"HEAD A-1".to_owned()));
    // The totals are the group's, and a tax is its multiple.
    assert!(lines(&d, 1).ends_with(&["$ 120.00".into(), "$ 12.00".into(), last[1].clone()]), "{:?}", lines(&d, 1));
    assert!(lines(&d, 2).ends_with(&["$ 5.00".into(), "$ 0.50".into(), last[2].clone()]));
    assert_eq!(d.problems, []);
}

#[test]
fn a_total_never_stands_without_a_row_of_its_group() {
    // Eight rows fill 800 of 880 px under the header: the 60 px of the total fit, or, with taller rows, do not.
    for (n, detail) in [(8, 100.0), (8, 105.0), (8, 110.0), (17, 50.0), (43, 20.0), (44, 20.0), (1, 880.0)] {
        let rows: Vec<(&str, &str, &str)> = (0..n).map(|_| ("A", "row", "1")).collect();
        let d = lay_out(&invoice_page(false, detail), &invoices(&rows), &run());
        let last = lines(&d, d.sheets.len() - 1);
        let total = last.iter().position(|l| *l == format!("$ {n}.00")).expect("the total");
        if n > 1 {
            assert!(last[..total].contains(&"row".to_owned()), "{n} rows of {detail}: {last:?}");
        }
        assert_eq!((0..d.sheets.len()).map(|s| lines(&d, s).iter().filter(|l| *l == "row").count()).sum::<usize>(), n, "every row once");
    }
}

#[test]
fn rows_print_in_the_groups_order_whatever_order_they_came_in() {
    let d = lay_out(&invoice_page(false, 20.0), &invoices(&[("B", "b1", "1"), ("A", "a1", "1"), ("B", "b2", "1"), ("A", "a2", "1")]), &run());
    let got: Vec<String> = lines(&d, 0).into_iter().filter(|l| l.len() == 2 || l.starts_with("HEAD")).collect();
    assert_eq!(got, ["HEAD A", "a1", "a2", "HEAD B", "b1", "b2"]);
    let mut p = invoice_page(false, 20.0);
    p.groups[0].desc = true;
    assert_eq!(lines(&lay_out(&p, &invoices(&[("A", "a1", "1"), ("B", "b1", "1")]), &run()), 0)[1], "HEAD B");
}

fn terms(rows: Vec<Vec<String>>, grow: bool) -> (Paper, Data) {
    let inline = InlineRows { fields: vec!["n".into(), "clause".into()], rows };
    let p = paper(json!({
        "rows": { "inline": inline },
        "bands": [
            { "kind": "reportHeader", "height": 60.0, "elements": [text("title", "Terms")] },
            { "kind": "detail", "height": 30.0, "grow": grow, "elements": [
                el("n", 0.0, 4.0, 30.0, 20.0, json!({ "text": { "text": "{n}." } })),
                el("clause", 40.0, 4.0, 500.0, 20.0, json!({ "paragraph": { "text": "{clause}" } })),
            ] },
            { "kind": "pageFooter", "height": 20.0, "elements": [text("pf", "{page} of {pages}")] },
        ]
    }));
    let data = Data::inline(&inline);
    (p, data)
}

#[test]
fn a_paragraph_grows_its_band_and_goes_on_between_its_lines() {
    let words: Vec<String> = (0..2500).map(|i| format!("word{i}")).collect();
    let (p, data) = terms(vec![vec!["1".into(), "short".into()], vec!["2".into(), words.join(" ")], vec!["3".into(), "last".into()]], true);
    let d = lay_out(&p, &data, &run());
    assert!(d.sheets.len() >= 3, "{} sheets", d.sheets.len());
    let mut all = Vec::new();
    for s in 0..d.sheets.len() {
        let of: Vec<String> = lines(&d, s).into_iter().filter(|l| l.starts_with("word")).collect();
        assert!(of.is_empty() || of.len() >= 2, "sheet {s} has a line alone");
        all.extend(of);
        assert_eq!(lines(&d, s).iter().filter(|l| *l == "2.").count(), usize::from(s == 0), "the number stands once, where the clause starts");
    }
    assert_eq!(all.join(" "), words.join(" "), "no word is lost or printed twice");
    assert!(lines(&d, d.sheets.len() - 1).contains(&"last".to_owned()));
    // Without *can grow* the frame has one line, cut.
    let (p, data) = terms(vec![vec!["1".into(), words.join(" ")]], false);
    let d = lay_out(&p, &data, &run());
    let clause = lines(&d, 0).into_iter().find(|l| l.starts_with("word")).unwrap();
    assert!(d.sheets.len() == 1 && clause.ends_with('…'), "{clause}");
}

/// The rules of §12.6 on pages and rows of many shapes: each row once and in order, everything inside the margins and
/// above the footer, no header last on a sheet, no total alone, and the same sheets each time.
#[test]
fn the_rules_hold_on_pages_of_many_shapes() {
    let mut seed = 20_261_224u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for case in 0..400 {
        let long = next(3) == 0;
        let n = next(60) as usize;
        let rows: Vec<Vec<Option<String>>> = (0..n)
            .map(|i| {
                let words = if long { next(400) } else { next(8) };
                vec![Some(format!("g{}", next(4))), Some(format!("h{}", next(3))), Some(format!("#{i} {}", "lorem ".repeat(words as usize))), Some(next(1000).to_string())]
            })
            .collect();
        let total: u64 = rows.iter().map(|r| r[3].as_ref().unwrap().parse::<u64>().unwrap()).sum();
        let data = Data { fields: [("g", ColumnType::Text), ("h", ColumnType::Text), ("t", ColumnType::Text), ("v", ColumnType::Integer)].map(|(a, b)| (a.to_owned(), b)).to_vec(), rows };
        let h = |a: u64, b: u64, next: &mut dyn FnMut(u64) -> u64| (a + next(b)) as f64;
        let p = paper(json!({
            "sheet": { "size": (["a4", "letter", "legal"][next(3) as usize]), "orientation": (["portrait", "landscape"][next(2) as usize]) },
            "rows": { "query": "q" },
            "groups": [{ "field": "g", "newPage": (next(2) == 0), "repeat": (next(2) == 0) }, { "field": "h", "newPage": (next(4) == 0), "repeat": (next(2) == 0) }],
            "bands": [
                { "kind": "reportHeader", "height": (h(20, 80, &mut next)), "elements": [text("rh", "RH")] },
                { "kind": "pageHeader", "height": (h(20, 40, &mut next)), "elements": [text("ph", "PH")] },
                { "kind": { "groupHeader": 0 }, "height": (h(20, 40, &mut next)), "elements": [text("g0", "GH0 {g}")] },
                { "kind": { "groupHeader": 1 }, "height": (h(20, 40, &mut next)), "elements": [text("g1", "GH1 {g} {h}")] },
                { "kind": "detail", "height": (h(20, 60, &mut next)), "grow": true, "elements": [el("d", 0.0, 0.0, 400.0, 20.0, json!({ "paragraph": { "text": "{t}" } }))] },
                { "kind": { "groupFooter": 1 }, "height": (h(20, 40, &mut next)), "elements": [text("f1", "GF1 {g} {h}")] },
                { "kind": { "groupFooter": 0 }, "height": (h(20, 40, &mut next)), "elements": [text("f0", "GF0 {g}")] },
                { "kind": "reportFooter", "height": (h(20, 80, &mut next)), "elements": [el("rf", 0.0, 0.0, 300.0, 20.0, json!({ "summary": { "field": "v", "agg": "sum", "over": "report" } }))] },
                { "kind": "pageFooter", "height": (h(20, 40, &mut next)), "elements": [text("pf", "PF {page}/{pages}")] },
            ]
        }));
        assert_eq!(problems(&p, &data.fields), []);
        let d = lay_out(&p, &data, &run());
        assert_eq!(d, lay_out(&p, &data, &run()), "case {case}: the same sheets");
        let mut printed = Vec::new();
        for (s, items) in d.sheets.iter().enumerate() {
            let of = lines(&d, s);
            let context = || format!("case {case}, sheet {s} of {}: {of:?}", d.sheets.len());
            assert_eq!(of.last().unwrap(), &format!("PF {}/{}", s + 1, d.sheets.len()), "{}", context());
            assert_eq!(of.iter().filter(|l| *l == "PH").count(), 1, "{}", context());
            // The lines, top to bottom, stay in the printable area and do not run into the footer.
            let ys: Vec<f64> = items.iter().filter_map(|i| if let Item::Text { y, .. } = i { Some(*y) } else { None }).collect();
            assert!(ys.windows(2).all(|w| w[0] < w[1]), "{}", context());
            assert!(ys[0] >= 48.0 && *ys.last().unwrap() <= d.height - 48.0, "{}", context());
            let body = &of[..of.len() - 1];
            assert!(!body.last().unwrap().starts_with("GH"), "a header last: {}", context());
            // A footer on a sheet has text of a row above it.
            if let Some(f) = body.iter().position(|l| l.starts_with("GF")) {
                assert!(body[..f].iter().any(|l| l.starts_with('#') || l.starts_with("lorem")), "a total alone: {}", context());
            }
            printed.extend(body.iter().filter_map(|l| l.strip_prefix('#')?.split(' ').next()?.parse::<usize>().ok()));
        }
        let mut want: Vec<usize> = (0..n).collect();
        want.sort_by_key(|&i| (data.rows[i][0].clone(), data.rows[i][1].clone()));
        assert_eq!(printed, want, "case {case}: every row once, in the groups' order");
        let grand = Locale::of("en-US").number(cobolt_insight::decimal::Dec::from_i64(total as i64), Some(0));
        assert!(n == 0 || lines(&d, d.sheets.len() - 1).contains(&grand), "case {case}: the report's total {grand}");
    }
}

/// A13: a masked column prints blank, and the totals and the count of rows are of the rows that came.
#[test]
fn a_masked_value_prints_blank() {
    let mut data = invoices(&[("A", "x", "10"), ("A", "y", "20")]);
    data.rows.iter_mut().for_each(|r| r[2] = None);
    let d = lay_out(&invoice_page(false, 20.0), &data, &run());
    assert!(lines(&d, 0).iter().all(|l| !l.contains('$')), "{:?}", lines(&d, 0));
}

#[test]
fn a_number_that_does_not_fit_is_not_cut() {
    let mut p = invoice_page(false, 20.0);
    p.bands[2].elements[1].w = 40.0;
    let d = lay_out(&p, &invoices(&[("A", "x", "1234567.89")]), &run());
    assert_eq!(lines(&d, 0)[2..4], ["x".to_owned(), "#####".to_owned()]);
    assert_eq!((d.problems[0].row, d.problems[0].element.as_str()), (Some(1), "amount"));
}

#[test]
fn a_barcode_prints_or_says_why() {
    let p = paper(json!({
        "rows": { "query": "q" },
        "bands": [{ "kind": "detail", "height": 80.0, "elements": [el("code", 0.0, 0.0, 200.0, 80.0, json!({ "barcode": { "value": "{invoice}", "type": "ean13" } }))] }]
    }));
    let d = lay_out(&p, &invoices(&[("789100031550", "", "1"), ("4006381333932", "", "1"), ("not digits", "", "1")]), &run());
    let codes = d.sheets[0].iter().filter(|i| matches!(i, Item::Barcode { .. })).count();
    assert_eq!(codes, 1, "only the value the type can carry");
    let of = lines(&d, 0);
    assert_eq!(of[0], "7891000315507");
    assert!(of[1..].join(" ").contains("The check digit is 2, and the other digits give 1."), "{of:?}");
    assert_eq!(d.problems.iter().map(|p| p.row).collect::<Vec<_>>(), [Some(2), Some(3)]);
}

/// Sales by region over months, and a page with a chart of them in the report footer.
fn charted(chart: Value, w: f64, h: f64, rows: &[(&str, &str)]) -> Document {
    let page = paper(json!({ "sheet": { "size": "letter" }, "rows": { "query": "q" }, "money": "$ {}", "bands": [
        { "kind": "detail", "height": 0.5 }, { "kind": "reportFooter", "height": 400.0, "elements": [el("c", 0.0, 0.0, w, h, json!({ "chart": chart }))] }] }));
    let data = Data {
        fields: vec![("k".into(), ColumnType::Text), ("v".into(), ColumnType::Decimal)],
        rows: rows.iter().map(|(k, v)| vec![Some((*k).to_owned()), Some((*v).to_owned())]).collect(),
    };
    assert_eq!(problems(&page, &data.fields), [], "a page that checks");
    lay_out(&page, &data, &run())
}

#[test]
fn a_chart_adds_up_its_rows_and_stays_in_its_frame() {
    let rows = [("Mar", "300"), ("Jan", "100.50"), ("Jan", "99.50"), ("Feb", "-50")];
    for kind in ["column", "bar", "line", "area"] {
        let d = charted(json!({ "type": kind, "by": "k", "field": "v", "agg": "sum", "over": "report", "format": "money" }), 400.0, 200.0, &rows);
        assert_eq!(d.problems, [], "{kind}");
        let said = lines(&d, 0);
        let names: Vec<&String> = said.iter().filter(|t| ["Jan", "Feb", "Mar"].contains(&t.as_str())).collect();
        assert_eq!(names, ["Jan", "Feb", "Mar"], "{kind}: the months by the calendar");
        for value in ["$ 200", "$ -50", "$ 300"] {
            assert!(said.iter().any(|t| t == value), "{kind}: {value} in {said:?}");
        }
        for i in &d.sheets[0] {
            let (x1, y1, x2, y2) = match i {
                Item::Text { x, y, w, size, .. } => (*x, y - size, x + w, y + size * 0.3),
                Item::Rect { x, y, w, h, .. } => (*x, *y, x + w, y + h),
                Item::Line { x1, y1, x2, y2, .. } => (*x1, *y1, *x2, *y2),
                Item::Path { points, .. } => points.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, p| (a.0.min(p.0), a.1.min(p.1), a.2.max(p.0), a.3.max(p.1))),
                other => panic!("{other:?}"),
            };
            assert!(x1 >= 47.9 && y1 >= 48.0 && x2 <= 448.1 && y2 <= 251.5, "{kind}: {i:?} leaves the frame");
        }
    }
    // Columns are as high as their values say, on both sides of zero.
    let d = charted(json!({ "by": "k", "field": "v", "agg": "sum", "over": "report" }), 400.0, 200.0, &rows);
    let heights: Vec<f64> = d.sheets[0].iter().filter_map(|i| if let Item::Rect { h, .. } = i { Some(*h) } else { None }).collect();
    assert!((heights[0] / heights[1] - 4.0).abs() < 1e-6 && (heights[2] / heights[1] - 6.0).abs() < 1e-6, "{heights:?}");
    let sorted = charted(json!({ "type": "bar", "by": "k", "field": "v", "agg": "count", "over": "report", "sort": "desc" }), 400.0, 200.0, &rows);
    assert_eq!(lines(&sorted, 0), ["Jan", "2", "Mar", "1", "Feb", "1"]);
}

#[test]
fn a_chart_that_would_lack_a_value_is_refused() {
    let many: Vec<(String, String)> = (0..120).map(|i| (format!("C{i}"), "1".to_owned())).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let said = |kind: &str, w: f64, rows: &[(&str, &str)]| {
        let d = charted(json!({ "type": kind, "by": "k", "field": "v", "agg": "sum", "over": "report" }), w, 200.0, rows);
        assert!(!d.sheets[0].iter().any(|i| matches!(i, Item::Path { .. } | Item::Rect { .. })), "{kind}: nothing of it is drawn");
        assert_eq!(d.problems.len(), 1, "{kind}");
        d.problems[0].message.clone()
    };
    assert!(said("bar", 400.0, &many).starts_with("The chart has 120 values and room for "));
    assert!(said("column", 400.0, &many).starts_with("The chart has 120 values and room for "));
    assert!(said("column", 300.0, &many[..12]).starts_with("The chart has 12 names and room for "), "a column has its name");
    assert_eq!(said("donut", 400.0, &many[..9]), "A donut shows 8 values at most, and this one has 9. Use bars.");
    assert_eq!(said("donut", 400.0, &[("a", "1"), ("b", "-1")]), "A donut cannot show a value below zero. Use bars.");
    assert_eq!(said("donut", 400.0, &[("a", "0")]), "The values of the donut add up to zero.");
    // No rows, no chart, and nothing to say about it.
    let none = charted(json!({ "by": "k", "field": "v", "agg": "sum", "over": "report" }), 400.0, 200.0, &[]);
    assert_eq!((none.sheets[0].len(), none.problems.len()), (0, 0));
}

#[test]
fn a_group_s_chart_has_its_rows_only() {
    let mut page = invoice_page(false, 20.0);
    let chart = el("c", 0.0, 0.0, 300.0, 100.0, json!({ "chart": { "type": "donut", "by": "item", "field": "amount", "agg": "sum", "format": "cents" } }));
    page.bands[3].height = 100.0;
    page.bands[3].elements = vec![serde_json::from_value(chart).unwrap()];
    let data = invoices(&[("A", "Pen", "30"), ("A", "Ink", "10"), ("B", "Cap", "7")]);
    assert_eq!(problems(&page, &data.fields), []);
    let d = lay_out(&page, &data, &run());
    let said = lines(&d, 0);
    for t in ["75%", "25%", "100%"] {
        assert!(said.iter().any(|s| s == t), "{t}: {said:?}");
    }
    assert_eq!(cobolt_insight::paper::used(&page).into_iter().collect::<Vec<_>>(), ["amount", "invoice", "item"], "the rows are asked for them");
    // The same shapes in the PDF.
    let paths = d.sheets[0].iter().filter(|i| matches!(i, Item::Path { .. })).count();
    assert_eq!(paths, 3);
    assert_eq!(svg(&d, 0, &|_| None).matches("stroke-linejoin").count(), 3);
}

#[test]
fn numbers_and_dates_follow_the_language() {
    use cobolt_insight::decimal::Dec;
    use cobolt_insight::model::PaperFormat::*;
    use cobolt_insight::paper::format::value;
    let v = |tag: &str, text: &str, f| value(text, f, Locale::of(tag), None);
    assert_eq!((v("en", "1234567.5", Cents), v("pt-BR", "1234567.5", Cents), v("fr", "1234567.5", Cents)), ("1,234,567.50".into(), "1.234.567,50".into(), "1\u{a0}234\u{a0}567,50".into()));
    assert_eq!((v("en", "2026-12-24", Date), v("pt", "2026-12-24", Date), v("ja", "2026-12-24", Date)), ("12/24/2026".into(), "24/12/2026".into(), "2026/12/24".into()));
    assert_eq!((v("en", "-1999.995", Cents), v("en", "0.0825", Percent), v("en", "999", Int), v("en", "n/a", Int)), ("-2,000.00".into(), "8.3%".into(), "999".into(), "n/a".into()));
    assert_eq!(value("12", Cents, Locale::of("pt"), Some("R$ {}")), "R$ 12,00");
    assert_eq!(Locale::of("en").number(Dec::parse("12.5").unwrap(), None), "12.5");
}

#[test]
fn check_says_what_is_wrong_and_where() {
    let fields = [("invoice".to_owned(), ColumnType::Text), ("item".to_owned(), ColumnType::Text), ("amount".to_owned(), ColumnType::Decimal)];
    assert_eq!(problems(&invoice_page(true, 100.0), &fields), []);
    let said = |change: &dyn Fn(&mut Value)| {
        let mut v = serde_json::to_value(invoice_page(true, 100.0)).unwrap();
        change(&mut v);
        problems(&paper(v), &fields).into_iter().map(|(at, m)| format!("{at}: {m}")).collect::<Vec<_>>()
    };
    let one = |change: &dyn Fn(&mut Value), want: &str| {
        let s = said(change);
        assert!(s.len() == 1 && s[0].starts_with(want), "{want}\n{s:?}");
    };
    one(&|v| v["groups"][0]["field"] = json!("nope"), "groups[0].field: \"nope\" is not a field of the page's rows (fields: invoice, item, amount).");
    one(&|v| v["bands"][2]["elements"][0]["what"]["field"]["field"] = json!("nope"), "bands[2].elements[0].what.field.field: \"nope\"");
    one(&|v| v["bands"][0]["elements"][0]["what"]["text"]["text"] = json!("{nope}"), "bands[0].elements[0].what.text.text: {nope} is not a token");
    one(&|v| v["bands"][0]["elements"][0]["what"]["text"]["text"] = json!("{page"), "bands[0].elements[0].what.text.text: A { opens");
    one(&|v| v["bands"][0]["elements"][0]["w"] = json!(900.0), "bands[0].elements[0]: The element is not inside");
    one(&|v| v["bands"][2]["height"] = json!(950.0), "bands: The page header, one row and the page footer take 990 px");
    one(&|v| v["bands"][3]["elements"][0]["what"]["summary"]["field"] = json!("item"), "bands[3].elements[0].what.summary.agg: \"item\" is not a number");
    one(&|v| v["money"] = json!("$"), "money: Money holds {} once");
    one(&|v| v["bands"][4]["elements"] = json!([el("s", 0.0, 0.0, 50.0, 20.0, json!({ "summary": { "field": "amount", "agg": "sum" } }))]), "bands[4].elements[0].what.summary.over: This band is in no group");
    one(&|v| v["bands"][0]["elements"][0]["what"] = json!({ "paragraph": { "text": "{page}" } }), "bands[0].elements[0].what.paragraph.text: A paragraph cannot hold a sheet number");
    let code = |b: Value| move |v: &mut Value| v["bands"][2]["elements"][0]["what"] = json!({ "barcode": b.clone() });
    one(&code(json!({ "value": "123", "type": "itf" })), "bands[2].elements[0].what.barcode.value: ITF takes an even number");
    one(&code(json!({ "value": "A" })), "bands[2].elements[0].what.barcode: Too small");
    one(&code(json!({ "value": "{invoice}", "type": "qr", "dark": "#ff2020" })), "bands[2].elements[0].what.barcode.dark: A scanner cannot");
}

#[test]
fn a_sheet_draws_as_svg_at_its_true_size() {
    let d = lay_out(&invoice_page(false, 20.0), &invoices(&[("A&B", "<x>", "10")]), &run());
    let s = svg(&d, 0, &|_| None);
    assert!(s.starts_with("<svg ") && s.contains("viewBox=\"0 0 816 1056\"") && s.ends_with("</svg>"));
    assert!(s.contains("&lt;x&gt;") && s.contains("A&amp;B") && !s.contains("<x>"));
}

/// A host with one picture, and one glyph for every character but `✗`.
struct Host;
impl pdf::PdfHost for Host {
    fn picture(&self, asset: &str) -> Option<pdf::Picture> {
        (asset == "logo").then(|| pdf::Picture { width: 1, height: 1, pixels: pdf::Pixels::Rgb { color: vec![1, 2, 3], alpha: Some(vec![9]) } })
    }
    fn glyph(&self, c: char, _: bool) -> Option<pdf::Glyph> {
        let path = vec![pdf::Segment::Move(0.0, 0.0), pdf::Segment::Line(500.0, 700.0), pdf::Segment::Line(500.0, 0.0), pdf::Segment::Close];
        (c != '✗').then_some(pdf::Glyph { advance: 500.0, path })
    }
    fn deflate(&self, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// A12: the PDF has the document's sheets, with each line of text at the same place.
#[test]
fn a_pdf_has_the_same_sheets_and_the_same_places() {
    let mut p = invoice_page(true, 20.0);
    p.bands[1].elements[0].h = 20.0;
    p.bands[1].elements.push(serde_json::from_value(el("logo", 0.0, 20.0, 40.0, 20.0, json!({ "image": { "asset": "logo" } }))).unwrap());
    let d = lay_out(&p, &invoices(&[("A-1", "Café €", "10"), ("A-1", "日本", "10"), ("B-2", "No ✗", "2")]), &run());
    let (bytes, missing) = pdf::pdf(&d, "Fatura nº 1", &Host);
    assert_eq!(bytes, pdf::pdf(&d, "Fatura nº 1", &Host).0, "the same bytes each time");
    // One character for each byte, so a place in the text is a place in the file.
    let text: String = bytes.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    // The cross-reference table says where each object is.
    let at: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
    let places: Vec<usize> = text[at..].lines().skip(3).map_while(|l| l.strip_suffix(" 00000 n ")?.parse().ok()).collect();
    assert!(places.len() > 10 && places.iter().enumerate().all(|(i, p)| text[*p..].starts_with(&format!("{} 0 obj\n", i + 1))));
    assert_eq!(text.matches("/Type/Page/").count(), d.sheets.len());
    // Each stream is as long as it says.
    for s in text.split("/Length ").skip(1) {
        let n: usize = s.split('>').next().unwrap().parse().unwrap();
        assert!(s[s.find("stream\n").unwrap() + 7 + n..].starts_with("\nendstream"));
    }
    let hex = |t: &str| t.chars().map(|c| format!("{:02X}", metrics::code(c).unwrap())).collect::<String>();
    for i in d.sheets.iter().flatten() {
        if let Item::Text { x, y, text: t, .. } = i {
            if t.chars().all(|c| metrics::code(c).is_some()) {
                let places = format!("Tm <{}> Tj", hex(t));
                let near = text.match_indices(&places).any(|(at, _)| {
                    let mut place = text[..at].trim_end().rsplit(' ').map(|v| v.parse::<f64>().unwrap());
                    let (py, px) = (place.next().unwrap(), place.next().unwrap());
                    (px - x).abs() < 0.001 && (py - y).abs() < 0.001
                });
                assert!(near, "{t} at {x}, {y}");
            }
        }
    }
    // The outlines say which characters they are, and the picture has its opacity.
    assert!(text.contains("<00> <65E5>\n<01> <672C>") && text.contains("/Subtype/Type3") && text.contains("/SMask"));
    assert_eq!(missing.iter().map(|p| p.message.as_str()).collect::<Vec<_>>(), ["No font of this computer has the character ✗ (U+2717)."]);
}

/// The file keeps what was written, and refuses a name it does not know.
#[test]
fn the_page_is_read_strictly_and_written_back_the_same() {
    let p = invoice_page(true, 100.0);
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(paper(v.clone()), p);
    let mut bad = v;
    bad["bands"][0]["colour"] = json!("red");
    assert!(serde_json::from_value::<Paper>(bad).unwrap_err().to_string().contains("colour"));
}

#[test]
fn a_sheet_of_its_own_size_prints_at_that_size() {
    let label = |sheet: Value| {
        paper(json!({ "sheet": sheet, "rows": { "inline": { "fields": ["sku"], "rows": [["A-1"], ["A-2"]] } },
            "groups": [{ "field": "sku", "newPage": true }],
            "bands": [{ "kind": "detail", "height": 20.0, "elements": [el("s", 0.0, 0.0, 200.0, 20.0, json!({ "field": { "field": "sku" } }))] }] }))
    };
    let fields = [("sku".to_owned(), ColumnType::Text)];
    let data = Data { fields: fields.to_vec(), rows: [["A-1"], ["A-2"]].iter().map(|r| vec![Some(r[0].to_owned())]).collect() };
    let custom = |w: f64, h: f64, unit: &str| json!({ "size": { "custom": { "width": w, "height": h, "unit": unit } }, "orientation": "landscape", "margins": [8, 8, 8, 8] });

    let p = label(custom(4.0, 6.0, "in"));
    assert!(problems(&p, &fields).is_empty(), "{:?}", problems(&p, &fields));
    let d = lay_out(&p, &data, &run());
    assert_eq!((d.width, d.height, d.sheets.len()), (384.0, 576.0, 2), "as wide and high as it says, whatever the orientation");
    let p = label(custom(100.0, 50.0, "mm"));
    let d = lay_out(&p, &data, &run());
    assert!((d.width - 377.95).abs() < 0.01 && (d.height - 188.98).abs() < 0.01 && d.sheets.len() == 2);

    // Written back the same, in millimetres when it names no unit, and refused with an unknown word.
    assert_eq!(serde_json::to_value(&p).unwrap()["sheet"]["size"], json!({ "custom": { "width": 100.0, "height": 50.0, "unit": "mm" } }));
    assert_eq!(label(json!({ "size": { "custom": { "width": 100, "height": 50 } } })).sheet.px(), p.sheet.px());
    assert!(serde_json::from_value::<Paper>(json!({ "sheet": { "size": { "custom": { "width": 1, "height": 1, "unit": "cm" } } }, "rows": { "query": "q" }, "bands": [] })).is_err());

    // Too small, too large, or a side that is no length: said, and the sheet stays one that can be laid out.
    for (w, h) in [(0.0, 50.0), (-3.0, 50.0), (9.0, 50.0), (100.0, 9000.0)] {
        let p = label(custom(w, h, "mm"));
        assert!(problems(&p, &fields).iter().any(|(at, m)| at == "sheet.size" && m.contains("10 mm")), "{w} {h}");
        let (w, h) = p.sheet.px();
        assert!(w >= 37.0 && h <= 19_200.0);
    }
    assert!(problems(&label(custom(200.0, 200.0, "in")), &fields).is_empty(), "the largest there is");
}

/// The page on the screen and the PDF say when they were printed in the same words, the reader's.
#[test]
fn when_it_was_printed_is_written_as_the_reader_does() {
    use cobolt_insight::paper::printed_at;
    assert_eq!(printed_at("2026-12-25T07:30:00", "en-US"), "12/25/2026 07:30");
    assert_eq!(printed_at("2026-12-25T07:30:00", "pt-BR"), "25/12/2026 07:30");
    assert_eq!(printed_at("24/12/2026, 12:00", "en-US"), "24/12/2026, 12:00");
    assert_eq!(printed_at("", "en-US"), "");
}

/// `{param:…}` prints what a parameter holds, a list with commas; one the insight has not is a problem of the draft.
#[test]
fn a_text_prints_the_parameters_the_page_was_given() {
    let p = paper(json!({ "rows": { "inline": { "fields": ["sku"], "rows": [["A-1"]] } },
        "bands": [{ "kind": "detail", "height": 20.0, "elements": [el("s", 0.0, 0.0, 400.0, 20.0, json!({ "text": { "text": "{sku} of {param:region} since {param:since}{param:none}" } }))] }] }));
    let data = Data { fields: vec![("sku".to_owned(), ColumnType::Text)], rows: vec![vec![Some("A-1".to_owned())]] };
    let given = |n: &str, v: &[&str]| (n.to_string(), v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    let d = lay_out(&p, &data, &Run { parameters: [given("region", &["North", "South"]), given("since", &["1/31/2026"])].into(), ..run() });
    assert!(serde_json::to_string(&d.sheets).unwrap().contains("A-1 of North, South since 1/31/2026\""), "{:?}", d.sheets);
    assert!(problems(&p, &data.fields).is_empty(), "a page alone does not know the insight's parameters");
    let mut insight = cobolt_insight::model::Insight::from_json(&json!({ "format": 1, "id": "i", "name": "I", "pages": [{ "id": "p", "name": "P", "visuals": [], "paper": p }],
        "parameters": [{ "name": "region", "type": "text", "list": true }, { "name": "since", "type": "date" }] }).to_string()).unwrap();
    let said = |i: &cobolt_insight::model::Insight| cobolt_insight::validate::validate(i, &cobolt_insight::fields::Catalog::new(&[], None).unwrap()).into_iter().map(|i| i.message).collect::<Vec<_>>();
    assert_eq!(said(&insight), ["{param:none} is not a parameter of the insight."]);
    insight.parameters[0].name = "none".into();
    assert_eq!(said(&insight), ["{param:region} is not a parameter of the insight."]);
}
