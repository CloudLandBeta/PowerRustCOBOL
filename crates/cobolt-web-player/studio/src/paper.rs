// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The band designer** (spec 117 §12.3, T79): a paper report page's bands, one under the other at true size, with their
//! elements as the sheet prints them and a field's name where its value goes; the elements, fields and bands to add; and
//! the inspector of the selected elements, band or sheet. The changes are [`crate::paper_edit`]'s.

use std::fmt::Write;

use cobolt_insight::model::datasource::ColumnType;
use cobolt_insight::model::insight::{Color, Page};
use cobolt_insight::model::{Aggregation, Align, Band, BandKind, ChartKind, Element, Font, Orientation, Over, Paper, PaperFormat, RowSource, SheetSize, What};
use cobolt_insight::paper::{draw, sketch};

use crate::doc::Doc;
use crate::format::{agg_label, AGGREGATIONS};
use crate::paper_texts::word;
use crate::texts::Texts;
use crate::{esc, icons};

/// The height of the strip that names a band, above it.
pub const STRIP: f64 = 18.0;

/// The elements of the rail: the model's name of each, which is its word too, and its icon.
pub const ELEMENTS: [(&str, &str); 9] = [
    ("text", "p-text"),
    ("field", "dim"),
    ("summary", "measure"),
    ("paragraph", "p-paragraph"),
    ("line", "p-line"),
    ("box", "p-box"),
    ("image", "p-image"),
    ("barcode", "p-barcode"),
    ("chart", "column"),
];

/// A field of the page's rows, as the designer lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct RowField {
    pub name: String,
    pub label: String,
    pub measure: bool,
    pub ty: ColumnType,
}

/// The page's place, itself and its paper.
pub fn at<'a>(doc: &'a Doc, page: &str) -> Option<(usize, &'a Page, &'a Paper)> {
    doc.insight.pages.iter().enumerate().find(|(_, p)| p.id == page).and_then(|(i, p)| Some((i, p, p.paper.as_ref()?)))
}

/// The fields of a query, for a page's rows.
pub fn query_fields(doc: &Doc, query: &str) -> Result<Vec<RowField>, String> {
    let q = doc.insight.queries.iter().find(|q| q.id == query).ok_or_else(|| format!("the insight has no query {query}"))?;
    let fields = doc.fields(q, &doc.catalog()?)?;
    Ok(fields.into_iter().map(|f| RowField { measure: f.is_measure(), name: f.name, label: f.label, ty: f.ty }).collect())
}

pub fn row_fields(doc: &Doc, rows: &RowSource) -> Result<Vec<RowField>, String> {
    match rows {
        RowSource::Query(q) => query_fields(doc, q),
        RowSource::Inline(i) => Ok(i.fields.iter().map(|f| RowField { name: f.clone(), label: f.clone(), measure: false, ty: ColumnType::Text }).collect()),
    }
}

/// Where a band prints, among the others.
pub fn rank(kind: BandKind) -> (u8, usize) {
    match kind {
        BandKind::ReportHeader => (0, 0),
        BandKind::PageHeader => (1, 0),
        BandKind::GroupHeader(l) => (2, l),
        BandKind::Detail => (3, 0),
        BandKind::GroupFooter(l) => (4, usize::MAX - l),
        BandKind::ReportFooter => (5, 0),
        BandKind::PageFooter => (6, 0),
    }
}

/// The bands in the order they print, each with the top of its area on the surface, and the surface's height.
pub fn places(paper: &Paper) -> (Vec<(usize, f64)>, f64) {
    let mut order: Vec<usize> = (0..paper.bands.len()).collect();
    order.sort_by_key(|i| rank(paper.bands[*i].kind));
    let mut y = 0.0;
    let places = order
        .into_iter()
        .map(|i| {
            let top = y + STRIP;
            y = top + paper.bands[i].height;
            (i, top)
        })
        .collect();
    (places, y)
}

pub fn band_name(kind: BandKind, paper: &Paper, t: &Texts) -> String {
    let w = |k| word(t.code, k);
    let of = |k, l: usize| w_fill(w(k), paper.groups.get(l).map_or("—", |g| g.field.as_str()));
    match kind {
        BandKind::ReportHeader => w("report_header").into(),
        BandKind::PageHeader => w("page_header").into(),
        BandKind::GroupHeader(l) => of("group_header", l),
        BandKind::Detail => w("detail").into(),
        BandKind::GroupFooter(l) => of("group_footer", l),
        BandKind::ReportFooter => w("report_footer").into(),
        BandKind::PageFooter => w("page_footer").into(),
    }
}

fn w_fill(text: &str, value: &str) -> String {
    text.replacen("{}", value, 1)
}

/// The model's name of an element, one of [`ELEMENTS`].
pub fn element_key(what: &What) -> &'static str {
    match what {
        What::Text(_) => "text",
        What::Field(_) => "field",
        What::Summary(_) => "summary",
        What::Paragraph(_) => "paragraph",
        What::Line(_) => "line",
        What::Box(_) => "box",
        What::Image(_) => "image",
        What::Barcode(_) => "barcode",
        What::Chart(_) => "chart",
    }
}

/// The bands as one drawing, `picked` and `band` outlined. No style in it: the Studio's page allows none in markup.
pub fn surface(doc: &Doc, page: &str, picked: &[&str], band: Option<usize>, t: &Texts) -> Result<String, String> {
    let (_, page, paper) = at(doc, page).ok_or("the page is not a paper report page")?;
    let (width, left, inside) = (paper.sheet.px().0, paper.sheet.margins[3], paper.sheet.printable());
    let (places, height) = places(paper);
    let image = |name: &str| doc.insight.pictures.get(name).cloned();
    let mut o = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"bands\" viewBox=\"0 0 {width:.2} {height:.2}\" width=\"{width:.2}\" height=\"{height:.2}\" font-family=\"Helvetica, Arial, 'Liberation Sans', sans-serif\" role=\"group\" aria-label=\"{}\">",
        esc(&page.name)
    );
    // The bands' lower edges and the selected element's corner go over every band: each is where the next one begins.
    let (mut over, mut corner) = (String::new(), String::new());
    // Writing to a String does not fail.
    for (i, top) in places {
        let b = &paper.bands[i];
        let name = esc(&band_name(b.kind, paper, t));
        let class = format!("band{}{}", if band == Some(i) { " on" } else { "" }, if b.off { " unprinted" } else { "" });
        let _ = write!(o, "<g class=\"{class}\" data-band=\"{i}\"><rect class=\"strip\" y=\"{:.2}\" width=\"{width:.2}\" height=\"{STRIP}\"/><text class=\"strip-t\" x=\"8\" y=\"{:.2}\">{name}</text>", top - STRIP, top - 5.5);
        let _ = write!(o, "<rect class=\"area\" y=\"{top:.2}\" width=\"{width:.2}\" height=\"{:.2}\"/>", b.height);
        let _ = write!(o, "<path class=\"guide\" d=\"M{left:.2} {top:.2}v{0:.2}M{1:.2} {top:.2}v{0:.2}\"/>", b.height, left + inside);
        for e in &b.elements {
            let on = picked.contains(&e.id.as_str());
            let _ = write!(
                o,
                "<g class=\"el{}\" data-el=\"{}\" tabindex=\"0\" role=\"button\" transform=\"translate({:.2} {:.2})\"><title>{}</title>",
                if on { " on" } else { "" },
                esc(&e.id),
                left + e.x,
                top + e.y,
                esc(word(t.code, element_key(&e.what)))
            );
            draw(&sketch(e), &image, &mut o);
            if matches!(&e.what, What::Image(p) if !doc.insight.pictures.contains_key(&p.asset)) {
                let _ = write!(o, "<rect class=\"no-picture\" width=\"{:.2}\" height=\"{:.2}\"/>", e.w, e.h);
            }
            // The frame takes the pointer; a thin line has room around it to be held.
            let (px, py) = (if e.w < 8.0 { 4.0 } else { 0.0 }, if e.h < 8.0 { 4.0 } else { 0.0 });
            let _ = write!(o, "<rect class=\"frame\" x=\"-{px}\" y=\"-{py}\" width=\"{:.2}\" height=\"{:.2}\"/>", e.w + 2.0 * px, e.h + 2.0 * py);
            if on && picked.len() == 1 && doc.read_only.is_none() {
                corner = format!("<g data-el=\"{}\"><rect class=\"corner\" data-corner=\"1\" x=\"{:.2}\" y=\"{:.2}\" width=\"8\" height=\"8\"/></g>", esc(&e.id), left + e.x + e.w - 4.0, top + e.y + e.h - 4.0);
            }
            o.push_str("</g>");
        }
        o.push_str("</g>");
        let _ = write!(over, "<rect class=\"edge\" data-edge=\"{i}\" y=\"{:.2}\" width=\"{width:.2}\" height=\"6\"/>", top + b.height - 3.0);
    }
    o.push_str(&over);
    o.push_str(&corner);
    o.push_str("</svg>");
    Ok(o)
}

/// The rail beside the bands: the elements, the fields of the rows, the bands and the groups.
pub fn rail(doc: &Doc, page: &str, band: Option<usize>, t: &Texts) -> Result<String, String> {
    let (_, _, paper) = at(doc, page).ok_or("the page is not a paper report page")?;
    let w = |k| esc(word(t.code, k));
    let off = if doc.read_only.is_some() { " disabled" } else { "" };
    let mut o = format!("<div class=\"fmt look prail\"><h4 class=\"cap\">{}</h4><div class=\"tiles\">", w("elements"));
    for (key, icon) in ELEMENTS {
        let _ = write!(o, "<button type=\"button\" class=\"tile\" data-pel=\"{key}\" draggable=\"{}\"{off}>{}<span>{}</span></button>", off.is_empty(), icons::icon(icon), esc(word(t.code, key)));
    }
    let _ = write!(o, "</div><p class=\"muted hint\">{}</p><h4>{}</h4>", w("elements_hint"), w("fields"));
    match row_fields(doc, &paper.rows) {
        Ok(fields) => {
            o.push_str("<div class=\"row\">");
            for f in &fields {
                let class = if f.measure { "fchip measure" } else { "fchip" };
                let _ = write!(o, "<button type=\"button\" class=\"{class}\" data-pel=\"field\" data-pfield=\"{0}\" draggable=\"{1}\" title=\"{{{0}}}\"{off}>{2}</button>", esc(&f.name), off.is_empty(), esc(&f.label));
            }
            o.push_str("</div>");
        }
        Err(why) => {
            let _ = write!(o, "<p class=\"needs\">{}</p>", esc(&why));
        }
    }
    let _ = write!(o, "<h4>{}</h4><ul class=\"blist\">", w("bands"));
    for (i, _) in places(paper).0 {
        let on = band == Some(i);
        let _ = write!(o, "<li><button type=\"button\" class=\"bpick{}\" data-pband=\"{i}\" aria-pressed=\"{on}\">{}</button>", if on { " on" } else { "" }, esc(&band_name(paper.bands[i].kind, paper, t)));
        let _ = write!(o, "<button type=\"button\" class=\"ib\" data-pp=\"band_remove\" data-i=\"{i}\" title=\"{0}\" aria-label=\"{0}\"{off}>{1}</button></li>", w("remove"), icons::icon("close"));
    }
    o.push_str("</ul>");
    let missing: Vec<(String, String)> = kinds(paper).into_iter().filter(|k| !paper.bands.iter().any(|b| b.kind == *k)).map(|k| (kind_key(k), band_name(k, paper, t))).collect();
    if !missing.is_empty() {
        let mut list = vec![(String::new(), word(t.code, "choose").to_owned())];
        list.extend(missing);
        choice(&mut o, "band_add", word(t.code, "add_band"), &list, "", off);
    }
    o.push_str("</div>");
    Ok(o)
}

/// Every band the page can have.
pub fn kinds(paper: &Paper) -> Vec<BandKind> {
    let levels = 0..paper.groups.len();
    let mut out = vec![BandKind::ReportHeader, BandKind::PageHeader];
    out.extend(levels.clone().map(BandKind::GroupHeader));
    out.push(BandKind::Detail);
    out.extend(levels.rev().map(BandKind::GroupFooter));
    out.extend([BandKind::ReportFooter, BandKind::PageFooter]);
    out
}

/// A band's kind as an option's value: the insight file's own JSON.
pub fn kind_key(kind: BandKind) -> String {
    serde_json::to_string(&kind).unwrap_or_default()
}

// ── the inspector ─────────────────────────────────────────────────────────────────────────────────

/// A setting is one control with `data-pp`, the change's name, and `data-i`, which one of several.
fn control(o: &mut String, what: &str, label: &str, inner: &str) {
    let _ = write!(o, "<div class=\"row\"><label>{} {}</label></div>", esc(label), inner.replacen("data-pp", &format!("aria-label=\"{}\" data-pp=\"{what}\"", esc(label)), 1));
}

fn text(o: &mut String, what: &str, label: &str, value: &str, off: &str) {
    control(o, what, label, &format!("<input type=\"text\" data-pp value=\"{}\"{off}>", esc(value)));
}

fn area(o: &mut String, what: &str, label: &str, value: &str, off: &str) {
    control(o, what, label, &format!("<textarea rows=\"4\" data-pp{off}>{}</textarea>", esc(value)));
}

/// Two decimals at most: px of a sheet in millimetres are not whole.
pub fn px(v: f64) -> String {
    let t = format!("{v:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Numbers side by side.
fn numbers(o: &mut String, list: &[(&str, &str, f64)], off: &str) {
    o.push_str("<div class=\"place\">");
    for (what, label, v) in list {
        let _ = write!(o, "<label>{0} <input type=\"number\" min=\"0\" step=\"any\" data-pp=\"{what}\" aria-label=\"{0}\" value=\"{1}\"{off}></label>", esc(label), px(*v));
    }
    o.push_str("</div>");
}

fn choice(o: &mut String, what: &str, label: &str, options: &[(String, String)], chosen: &str, off: &str) {
    let mut list = String::new();
    for (value, name) in options {
        let _ = write!(list, "<option value=\"{}\"{}>{}</option>", esc(value), if value == chosen { " selected" } else { "" }, esc(name));
    }
    control(o, what, label, &format!("<select data-pp{off}>{list}</select>"));
}

fn check(o: &mut String, what: &str, i: usize, label: &str, on: bool, off: &str) {
    let _ = write!(o, "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-pp=\"{what}\" data-i=\"{i}\"{}{off}> {}</label></div>", if on { " checked" } else { "" }, esc(label));
}

/// A color, and the button that takes it away when it is set.
fn color(o: &mut String, what: &str, label: &str, value: Option<&Color>, usual: &str, clear: &str, off: &str) {
    let shown = value.map_or_else(|| usual.to_owned(), ToString::to_string);
    let _ = write!(o, "<div class=\"row\"><label>{0} <input type=\"color\" data-pp=\"{what}\" aria-label=\"{0}\" value=\"{1}\"{off}></label>", esc(label), esc(&shown));
    if value.is_some() {
        let _ = write!(o, "<button type=\"button\" class=\"reset\" data-pp=\"{what}\" data-value=\"\"{off}>{}</button>", esc(clear));
    }
    o.push_str("</div>");
}

/// The inspector: the elements `picked`, else the band `band`, else the sheet and the page.
pub fn inspector(doc: &Doc, page: &str, picked: &[&str], band: Option<usize>, t: &Texts) -> Result<String, String> {
    let (_, page, paper) = at(doc, page).ok_or("the page is not a paper report page")?;
    let off = if doc.read_only.is_some() { " disabled" } else { "" };
    let mut o = String::from("<div class=\"fmt look\">");
    let elements: Vec<&Element> = paper.bands.iter().flat_map(|b| &b.elements).filter(|e| picked.contains(&e.id.as_str())).collect();
    match (elements.as_slice(), band.and_then(|i| paper.bands.get(i))) {
        ([one], _) => element(&mut o, doc, paper, one, t, off),
        ([first, ..], _) => {
            let _ = write!(o, "<h3>{}</h3>", esc(&w_fill(word(t.code, "selected"), &elements.len().to_string())));
            if let Some(f) = elements.iter().find_map(|e| font_of(&e.what)).or_else(|| font_of(&first.what)) {
                font(&mut o, f, true, t, off);
            }
        }
        ([], Some(b)) => band_settings(&mut o, paper, b, t, off),
        ([], None) => sheet(&mut o, doc, page, paper, t, off),
    }
    o.push_str("</div>");
    Ok(o)
}

pub fn font_of(what: &What) -> Option<&Font> {
    match what {
        What::Text(x) | What::Paragraph(x) => Some(&x.font),
        What::Field(x) => Some(&x.font),
        What::Summary(x) => Some(&x.font),
        What::Chart(x) => Some(&x.font),
        _ => None,
    }
}

/// The settings of a text's font. A chart's texts are not `placed` by them.
fn font(o: &mut String, f: &Font, placed: bool, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    numbers(o, &[("font_size", w("text_size"), f.size)], off);
    let align = match f.align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    };
    if placed {
        choice(o, "font_align", w("align"), &["left", "center", "right"].map(|k| (k.to_owned(), word(t.code, k).to_owned())), align, off);
    }
    check(o, "font_bold", 0, w("bold"), f.bold, off);
    if placed {
        check(o, "font_upper", 0, w("upper"), f.upper, off);
    }
    color(o, "font_color", w("color"), f.color.as_ref(), "#1a1a1a", t.f_auto, off);
}

pub const FORMATS: [(&str, PaperFormat); 7] = [
    ("f_money", PaperFormat::Money),
    ("f_cents", PaperFormat::Cents),
    ("f_int", PaperFormat::Int),
    ("f_dec", PaperFormat::Dec),
    ("f_percent", PaperFormat::Percent),
    ("f_date", PaperFormat::Date),
    ("text", PaperFormat::Text),
];

fn format_choice(o: &mut String, f: Option<PaperFormat>, t: &Texts, off: &str) {
    let mut list = vec![(String::new(), word(t.code, "auto").to_owned())];
    list.extend(FORMATS.iter().map(|(k, _)| ((*k).to_owned(), word(t.code, k).to_owned())));
    let chosen = f.and_then(|f| FORMATS.iter().find(|(_, x)| *x == f)).map_or("", |(k, _)| *k);
    choice(o, "format", word(t.code, "format"), &list, chosen, off);
}

/// The fields to choose from. One the rows no longer have stays in the list, so the element shows what it names.
fn field_list(doc: &Doc, paper: &Paper, chosen: &str) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = row_fields(doc, &paper.rows).unwrap_or_default().into_iter().map(|f| (f.name, f.label)).collect();
    if !chosen.is_empty() && !list.iter().any(|(n, _)| n == chosen) {
        list.insert(0, (chosen.to_owned(), chosen.to_owned()));
    }
    list
}

/// The model's name of a choice.
fn key_of(k: impl serde::Serialize) -> String {
    serde_json::to_value(k).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// How a field is added up, and over which rows.
fn added(o: &mut String, agg: Aggregation, over: Over, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    choice(o, "agg", w("adds"), &AGGREGATIONS.map(|a| (a.sql().to_owned(), agg_label(a, t).to_owned())), agg.sql(), off);
    let over = if over == Over::Group { "over_group" } else { "over_report" };
    choice(o, "over", w("over"), &["over_group", "over_report"].map(|k| (k.to_owned(), word(t.code, k).to_owned())), over, off);
}

fn element(o: &mut String, doc: &Doc, paper: &Paper, e: &Element, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    let _ = write!(o, "<h3>{}</h3>", esc(word(t.code, element_key(&e.what))));
    match &e.what {
        What::Text(x) => text(o, "text", w("text"), &x.text, off),
        What::Paragraph(x) => area(o, "text", w("text"), &x.text, off),
        What::Field(x) => {
            choice(o, "field", w("field"), &field_list(doc, paper, &x.field), &x.field, off);
            format_choice(o, x.format, t, off);
        }
        What::Summary(x) => {
            choice(o, "field", w("field"), &field_list(doc, paper, &x.field), &x.field, off);
            added(o, x.agg, x.over, t, off);
            text(o, "times", w("times"), x.times.as_deref().unwrap_or(""), off);
            format_choice(o, x.format, t, off);
        }
        What::Chart(x) => {
            let kinds = [t.kind_column, t.kind_bar, t.kind_line, t.kind_area, t.kind_donut];
            choice(o, "chart", w("type"), &std::array::from_fn::<_, 5, _>(|i| (key_of(ChartKind::ALL[i]), kinds[i].to_owned())), &key_of(x.kind), off);
            choice(o, "field", w("field"), &field_list(doc, paper, &x.field), &x.field, off);
            choice(o, "by", w("for_each"), &field_list(doc, paper, &x.by), &x.by, off);
            added(o, x.agg, x.over, t, off);
            choice(o, "chart_sort", w("sorted"), &["natural", "asc", "desc"].map(|k| (k.to_owned(), word(t.code, k).to_owned())), &key_of(x.sort), off);
            format_choice(o, x.format, t, off);
            check(o, "labels", 0, w("labels"), x.labels, off);
            // A donut has a color for each slice.
            if x.kind != ChartKind::Donut {
                color(o, "marks", w("marks"), x.color.as_ref(), "#2563eb", t.f_auto, off);
            }
        }
        What::Line(s) => {
            numbers(o, &[("weight", w("weight"), s.weight)], off);
            color(o, "line_color", w("color"), s.color.as_ref(), "#1a1a1a", t.f_auto, off);
        }
        What::Box(b) => {
            color(o, "fill", w("fill"), b.fill.as_ref(), "#ffffff", w("none"), off);
            check(o, "outline", 0, w("outline"), b.stroke.is_some(), off);
            if let Some(s) = &b.stroke {
                numbers(o, &[("weight", w("weight"), s.weight)], off);
                color(o, "line_color", w("color"), s.color.as_ref(), "#1a1a1a", t.f_auto, off);
            }
        }
        What::Image(i) => {
            let mut list = vec![(String::new(), w("choose").to_owned())];
            list.extend(doc.insight.pictures.keys().map(|k| (k.clone(), k.clone())));
            choice(o, "asset", w("image"), &list, &i.asset, off);
            let _ = write!(o, "<div class=\"row\"><label class=\"btn sm file\">{}<input type=\"file\" accept=\"image/png,image/jpeg\" data-ppicture=\"1\" aria-label=\"{0}\"{off}></label></div>", esc(w("upload")));
        }
        What::Barcode(b) => {
            choice(o, "barcode", w("type"), &cobolt_insight::barcode::BarcodeType::ALL.map(|k| (key_of(k), k.label().to_owned())), &key_of(b.kind), off);
            text(o, "value", w("value"), &b.value, off);
            match b.kind {
                cobolt_insight::barcode::BarcodeType::Qr => {
                    choice(o, "qr", w("correction"), &["L", "M", "Q", "H"].map(|l| (l.to_owned(), l.to_owned())), &key_of(b.qr.unwrap_or_default()), off);
                }
                cobolt_insight::barcode::BarcodeType::Pdf417 => {
                    let mut list = vec![(String::new(), w("by_length").to_owned())];
                    list.extend((0..=8).map(|n| (n.to_string(), n.to_string())));
                    choice(o, "pdf417", w("correction"), &list, &b.pdf417.map_or(String::new(), |n| n.to_string()), off);
                }
                _ => {}
            }
            if b.kind.is_linear() {
                check(o, "readable", 0, w("readable"), b.readable, off);
            }
            color(o, "dark", w("dark"), b.dark.as_ref(), "#000000", t.f_auto, off);
            color(o, "light", w("light"), b.light.as_ref(), "#ffffff", t.f_auto, off);
        }
    }
    if let Some(f) = font_of(&e.what) {
        font(o, f, !matches!(e.what, What::Chart(_)), t, off);
    }
    let _ = write!(o, "<h3>{} · px</h3>", esc(w("place")));
    numbers(o, &[("x", "X", e.x), ("y", "Y", e.y), ("w", w("width"), e.w), ("h", w("height"), e.h)], off);
    if matches!(e.what, What::Text(_) | What::Paragraph(_) | What::Barcode(_)) {
        let _ = write!(o, "<p class=\"muted hint\">{}</p>", esc(w("tokens")));
    }
}

fn band_settings(o: &mut String, paper: &Paper, b: &Band, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    let _ = write!(o, "<h3>{}</h3>", esc(&band_name(b.kind, paper, t)));
    numbers(o, &[("band_height", w("height"), b.height)], off);
    if b.kind == BandKind::Detail {
        check(o, "zebra", 0, w("zebra"), b.zebra, off);
    }
    if matches!(b.kind, BandKind::Detail | BandKind::GroupHeader(_) | BandKind::GroupFooter(_)) {
        check(o, "grow", 0, w("grow"), b.grow, off);
    }
    check(o, "collapse", 0, w("collapse"), b.collapse, off);
    check(o, "off", 0, w("off"), b.off, off);
    if let BandKind::GroupHeader(l) | BandKind::GroupFooter(l) = b.kind {
        group_settings(o, paper, l, t, off);
    }
}

fn group_settings(o: &mut String, paper: &Paper, l: usize, t: &Texts, off: &str) {
    let Some(g) = paper.groups.get(l) else { return };
    let w = |k| word(t.code, k);
    check(o, "group_desc", l, &format!("{} — {}", g.field, w("descending")), g.desc, off);
    check(o, "group_new_page", l, w("new_page"), g.new_page, off);
    check(o, "group_repeat", l, w("repeat"), g.repeat, off);
}

fn sheet(o: &mut String, doc: &Doc, page: &Page, paper: &Paper, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    let _ = write!(o, "<p class=\"muted hint\">{}</p>", esc(w("sheet_hint")));
    page_settings(o, page, t, off);
    let s = &paper.sheet;
    let _ = write!(o, "<h3>{}</h3>", esc(w("sheet")));
    let own = if let SheetSize::Custom(c) = s.size { Some(c) } else { None };
    let size = if own.is_some() { "custom".to_owned() } else { s.size.name() };
    let mut sizes = ["A4", "Letter", "Legal"].map(|k| (k.to_owned(), k.to_owned())).to_vec();
    sizes.push(("custom".into(), w("custom_size").to_owned()));
    choice(o, "sheet_size", w("size"), &sizes, &size, off);
    if let Some(c) = own {
        numbers(o, &[("sheet_width", w("width"), c.width), ("sheet_height", w("height"), c.height)], off);
        choice(o, "sheet_unit", w("unit"), &["mm", "in"].map(|k| (k.to_owned(), k.to_owned())), c.unit.name(), off);
    } else {
        let way = if s.orientation == Orientation::Portrait { "portrait" } else { "landscape" };
        choice(o, "orientation", w("orientation"), &["portrait", "landscape"].map(|k| (k.to_owned(), word(t.code, k).to_owned())), way, off);
    }
    let _ = write!(o, "<h4>{}</h4>", esc(w("margins")));
    numbers(o, &[("margin_top", w("top"), s.margins[0]), ("margin_right", w("right"), s.margins[1]), ("margin_bottom", w("bottom"), s.margins[2]), ("margin_left", w("left"), s.margins[3])], off);
    text(o, "money", w("money"), paper.money.as_deref().unwrap_or("{}"), off);

    let _ = write!(o, "<h3>{}</h3>", esc(w("rows")));
    let mut from: Vec<(String, String)> = doc.insight.queries.iter().map(|q| (format!("q:{}", q.id), q.name.clone())).collect();
    from.push(("inline".into(), w("kept").to_owned()));
    let chosen = match &paper.rows {
        RowSource::Query(q) => format!("q:{q}"),
        RowSource::Inline(_) => "inline".into(),
    };
    choice(o, "rows", w("rows_from"), &from, &chosen, off);
    if let RowSource::Inline(rows) = &paper.rows {
        text(o, "inline_fields", w("kept_fields"), &rows.fields.join(", "), off);
        for (r, cells) in rows.rows.iter().enumerate() {
            let _ = write!(o, "<fieldset class=\"grad\"><legend>{}</legend>", r + 1);
            for (c, cell) in cells.iter().enumerate() {
                let label = esc(rows.fields.get(c).map_or("", String::as_str));
                let _ = write!(o, "<div class=\"row\"><label>{label} <textarea rows=\"{}\" data-pp=\"inline_cell\" data-i=\"{r}:{c}\" aria-label=\"{label} {}\"{off}>{}</textarea></label></div>", if cell.chars().count() > 40 { 4 } else { 1 }, r + 1, esc(cell));
            }
            let _ = write!(o, "<div class=\"row\"><button type=\"button\" class=\"reset\" data-pp=\"inline_remove\" data-i=\"{r}\"{off}>{}</button></div></fieldset>", esc(w("remove")));
        }
        let _ = write!(o, "<div class=\"row\"><button type=\"button\" class=\"btn sm\" data-pp=\"inline_add\"{off}>{}</button></div>", esc(w("add_row")));
    }

    let _ = write!(o, "<h3>{}</h3>", esc(w("groups")));
    for (l, g) in paper.groups.iter().enumerate() {
        let _ = write!(o, "<fieldset class=\"grad\"><legend>{}</legend>", esc(&g.field));
        group_settings(o, paper, l, t, off);
        let _ = write!(o, "<div class=\"row\"><button type=\"button\" class=\"reset\" data-pp=\"group_remove\" data-i=\"{l}\"{off}>{}</button></div></fieldset>", esc(w("remove")));
    }
    let free = |taken: &dyn Fn(&str) -> bool, first: &str| {
        let mut list = vec![(String::new(), first.to_owned())];
        list.extend(field_list(doc, paper, "").into_iter().filter(|(n, _)| !taken(n)));
        list
    };
    let grouped = |n: &str| paper.groups.iter().any(|g| g.field == n);
    choice(o, "group_add", w("add_group"), &free(&grouped, w("choose")), "", off);
    let sort = paper.sort.first();
    let chosen = sort.map_or("", |s| s.field.as_str());
    let mut list = free(&grouped, w("as_come"));
    if !chosen.is_empty() && !list.iter().any(|(n, _)| n == chosen) {
        list.push((chosen.to_owned(), chosen.to_owned()));
    }
    choice(o, "sort", w("order"), &list, chosen, off);
    if let Some(s) = sort {
        check(o, "sort_desc", 0, w("descending"), s.desc, off);
    }
}

/// The page's name, and its removal: for either kind of page.
pub fn page_settings(o: &mut String, page: &Page, t: &Texts, off: &str) {
    let w = |k| word(t.code, k);
    let _ = write!(o, "<h3>{}</h3>", esc(w("page")));
    text(o, "page_name", w("name"), &page.name, off);
    let _ = write!(o, "<div class=\"row\"><button type=\"button\" class=\"reset\" data-pp=\"page_remove\"{off}>{}</button></div>", esc(w("remove_page")));
}

/// The templates (§12.8), as tiles: a click adds the page.
pub fn templates(doc: &Doc, t: &Texts) -> String {
    let w = |k| esc(word(t.code, k));
    let off = if doc.read_only.is_some() { " disabled" } else { "" };
    let mut o = format!("<h4 class=\"cap\">{}</h4><div class=\"tiles\">", w("templates"));
    for key in crate::paper_templates::TEMPLATES {
        let _ = write!(o, "<button type=\"button\" class=\"tile\" data-ptemplate=\"{key}\"{off}>{}<span>{}</span></button>", icons::icon("paper"), esc(word(t.code, key)));
    }
    let _ = write!(o, "</div><p class=\"muted hint\">{}</p>", w("templates_hint"));
    o
}
