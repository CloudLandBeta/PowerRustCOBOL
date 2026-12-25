// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The paper templates (spec 117 §12.8): pages made of the fields of a query, for the developer to change.

use cobolt_insight::barcode::BarcodeType;
use cobolt_insight::model::insight::Sort;
use cobolt_insight::model::semantic::Aggregation;
use cobolt_insight::model::{Align, Band, BandKind, BarcodeElement, ChartElement, ChartKind, ColumnType, Element, FieldElement, Font, Group, InlineRows, Over, Paper, PaperFormat, RowSource, SheetSetup, SheetSize, Stroke, SummaryElement, TextElement, What};

use crate::paper::RowField;
use crate::paper_edit::new_band;
use crate::paper_texts::word;
use crate::texts::Texts;

pub const TEMPLATES: [&str; 4] = ["tpl_blank", "tpl_invoice", "tpl_listing", "tpl_terms"];

/// The bands being written: each element gets the next id.
struct Page {
    bands: Vec<Band>,
    n: usize,
}

type Frame = (f64, f64, f64, f64);

impl Page {
    fn band(&mut self, kind: BandKind, height: f64) -> &mut Band {
        self.bands.push(new_band(kind, height));
        self.bands.last_mut().expect("just added")
    }

    fn put(&mut self, (x, y, w, h): Frame, what: What) {
        self.n += 1;
        let id = format!("e{}", self.n);
        self.bands.last_mut().expect("a band").elements.push(Element { id, x, y, w, h, what });
    }

    fn text(&mut self, at: Frame, text: &str, font: Font) {
        self.put(at, What::Text(TextElement { text: text.into(), font }));
    }

    fn rule(&mut self, y: f64, w: f64) {
        self.put((0.0, y, w, 0.0), What::Line(Stroke { weight: 1.0, color: None }));
    }

    fn sum(&mut self, at: Frame, f: &RowField, over: Over, times: Option<&str>, bold: bool) {
        let font = Font { bold, align: Align::Right, ..Font::default() };
        self.put(at, What::Summary(SummaryElement { field: f.name.clone(), agg: Aggregation::Sum, over, times: times.map(str::to_owned), format: money(f), font }));
    }
}

/// A value with decimals is written with two.
fn money(f: &RowField) -> Option<PaperFormat> {
    (f.measure && f.ty == ColumnType::Decimal).then_some(PaperFormat::Cents)
}

fn right() -> Font {
    Font { align: Align::Right, ..Font::default() }
}

fn bold(size: f64) -> Font {
    Font { size, bold: true, ..Font::default() }
}

fn small(align: Align) -> Font {
    Font { size: 11.0, align, ..Font::default() }
}

/// The columns of the detail: at most four fields and three values, the values narrow and at the right.
fn columns<'a>(fields: &'a [RowField], but: Option<&str>, width: f64) -> Vec<(&'a RowField, f64, f64)> {
    let words: Vec<&RowField> = fields.iter().filter(|f| !f.measure && Some(f.name.as_str()) != but).take(4).collect();
    let values: Vec<&RowField> = fields.iter().filter(|f| f.measure).take(3).collect();
    let value = 110.0;
    let rest = width - value * values.len() as f64;
    let word = (rest / words.len().max(1) as f64 / 2.0).floor() * 2.0;
    let mut out: Vec<(&RowField, f64, f64)> = words.iter().enumerate().map(|(i, f)| (*f, i as f64 * word, word - 8.0)).collect();
    out.extend(values.iter().enumerate().map(|(i, f)| (*f, rest + i as f64 * value, value - 4.0)));
    out
}

pub fn make(key: &str, query: Option<&str>, fields: &[RowField], t: &Texts) -> Result<Paper, String> {
    let w = |k| word(t.code, k);
    let mut p = Page { bands: Vec::new(), n: 0 };
    let sheet = SheetSetup { size: if key == "tpl_invoice" { SheetSize::Letter } else { SheetSize::A4 }, ..SheetSetup::default() };
    let width = sheet.printable().floor();
    let kept = |fields: &[&str], rows: Vec<Vec<String>>| RowSource::Inline(InlineRows { fields: fields.iter().map(|f| (*f).to_owned()).collect(), rows });
    let mut groups = Vec::new();
    let from_query = || query.map(|q| RowSource::Query(q.into())).ok_or_else(|| t.choose_query.to_owned());
    let rows = match key {
        "tpl_blank" => {
            p.band(BandKind::PageHeader, 48.0);
            p.band(BandKind::Detail, 24.0);
            p.band(BandKind::PageFooter, 32.0);
            p.text((0.0, 12.0, width, 20.0), w("c_sheet"), small(Align::Center));
            query.map_or_else(|| kept(&["text"], vec![vec![String::new()]]), |q| RowSource::Query(q.into()))
        }
        "tpl_terms" => {
            p.band(BandKind::ReportHeader, 56.0);
            p.text((0.0, 0.0, width, 36.0), w("c_terms"), bold(26.0));
            let detail = p.band(BandKind::Detail, 56.0);
            detail.grow = true;
            p.text((0.0, 4.0, width, 20.0), "{no}. {title}", bold(14.0));
            p.put((0.0, 26.0, width, 18.0), What::Paragraph(TextElement { text: "{clause}".into(), font: Font::default() }));
            p.band(BandKind::PageFooter, 32.0);
            p.text((0.0, 12.0, width, 20.0), w("c_sheet"), small(Align::Center));
            let clause = |n: usize| vec![n.to_string(), format!("{} {n}", w("c_clause")), w("c_clause_text").to_owned()];
            kept(&["no", "title", "clause"], (1..=4).map(clause).collect())
        }
        "tpl_invoice" => {
            let rows = from_query()?;
            let names = ["invoice", "order", "bill", "number", "document"];
            let words = || fields.iter().filter(|f| !f.measure);
            let key = words().find(|f| names.iter().any(|n| f.name.to_lowercase().contains(n))).or_else(|| words().next()).ok_or_else(|| w("needs_group").to_owned())?;
            groups.push(Group { field: key.name.clone(), desc: false, new_page: true, repeat: true });
            p.band(BandKind::GroupHeader(0), 132.0);
            p.text((0.0, 0.0, 300.0, 40.0), w("c_invoice"), bold(30.0));
            p.text((0.0, 46.0, 400.0, 20.0), &format!("{}: {{{}}}", key.label, key.name), Font::default());
            let code = BarcodeElement { value: format!("{{{}}}", key.name), kind: BarcodeType::Code128, qr: None, pdf417: None, readable: true, dark: None, light: None };
            p.put((width - 240.0, 0.0, 240.0, 56.0), What::Barcode(code));
            p.text((width - 240.0, 64.0, 240.0, 18.0), w("c_group_sheet"), small(Align::Right));
            let columns = columns(fields, Some(&key.name), width);
            heads(&mut p, &columns, 104.0, width);
            p.band(BandKind::Detail, 22.0);
            cells(&mut p, &columns);
            let amount = columns.iter().rfind(|(f, ..)| f.measure).copied();
            p.band(BandKind::GroupFooter(0), 116.0);
            p.rule(6.0, width);
            if let Some((f, x, cw)) = amount {
                for (n, (label, times, strong)) in [("c_subtotal", None, false), ("c_tax", Some("0.10"), false), ("c_total", Some("1.10"), true)].into_iter().enumerate() {
                    let y = 12.0 + n as f64 * 22.0;
                    p.text((x - 160.0, y, 150.0, 20.0), w(label), Font { bold: strong, ..right() });
                    p.sum((x, y, cw, 20.0), f, Over::Group, times, strong);
                }
            }
            p.text((0.0, 90.0, width, 20.0), w("c_due"), Font::default());
            p.band(BandKind::PageFooter, 28.0);
            p.text((0.0, 8.0, width, 18.0), w("c_printed"), small(Align::Left));
            rows
        }
        _ => {
            let rows = from_query()?;
            let words: Vec<&RowField> = fields.iter().filter(|f| !f.measure).collect();
            // With one field to tell the rows by, a group of each would have one row.
            let key = (words.len() > 1).then(|| words[0]);
            let columns = columns(fields, key.map(|k| k.name.as_str()), width);
            p.band(BandKind::PageHeader, 76.0);
            p.text((0.0, 0.0, 400.0, 30.0), "{insight}", bold(20.0));
            p.text((400.0, 6.0, width - 400.0, 20.0), "{access}", small(Align::Right));
            heads(&mut p, &columns, 46.0, width);
            if let Some(k) = key {
                groups.push(Group { field: k.name.clone(), desc: false, new_page: false, repeat: true });
                p.band(BandKind::GroupHeader(0), 28.0);
                p.text((0.0, 6.0, width, 20.0), &format!("{{{}}}", k.name), bold(14.0));
            }
            p.band(BandKind::Detail, 20.0).zebra = true;
            cells(&mut p, &columns);
            let mut totals = |kind, height, y: f64, label: &str, over| {
                p.band(kind, height);
                p.text((0.0, y, 200.0, 20.0), label, Font { bold: true, ..Font::default() });
                for (f, x, cw) in columns.iter().filter(|(f, ..)| f.measure) {
                    p.sum((*x, y, *cw, 20.0), f, over, None, true);
                }
            };
            if key.is_some() {
                totals(BandKind::GroupFooter(0), 26.0, 2.0, w("c_subtotal"), Over::Group);
            }
            totals(BandKind::ReportFooter, 36.0, 12.0, w("c_total"), Over::Report);
            p.rule(6.0, width);
            // The groups side by side, under the totals.
            if let Some((k, (f, ..))) = key.zip(columns.iter().find(|(f, ..)| f.measure)) {
                let chart = ChartElement { kind: ChartKind::Column, by: k.name.clone(), field: f.name.clone(), agg: Aggregation::Sum, over: Over::Report, sort: Sort::Natural, format: money(f), labels: true, color: None, font: Font { size: 11.0, ..Font::default() } };
                p.put((0.0, 48.0, width, 200.0), What::Chart(chart));
            }
            p.band(BandKind::PageFooter, 28.0);
            p.text((0.0, 8.0, width / 2.0, 18.0), w("c_printed"), small(Align::Left));
            p.text((width / 2.0, 8.0, width / 2.0, 18.0), w("c_sheet"), small(Align::Right));
            rows
        }
    };
    Ok(Paper { sheet, rows, groups, sort: Vec::new(), bands: p.bands, money: None })
}

/// The columns' names, over a rule.
fn heads(p: &mut Page, columns: &[(&RowField, f64, f64)], y: f64, width: f64) {
    for (f, x, w) in columns {
        let align = if f.measure { Align::Right } else { Align::Left };
        p.text((*x, y, *w, 20.0), &f.label, Font { bold: true, align, ..Font::default() });
    }
    p.rule(y + 22.0, width);
}

fn cells(p: &mut Page, columns: &[(&RowField, f64, f64)]) {
    for (f, x, w) in columns {
        let align = if f.measure { Align::Right } else { Align::Left };
        let font = Font { align, ..Font::default() };
        p.put((*x, 0.0, *w, 20.0), What::Field(FieldElement { field: f.name.clone(), format: money(f), font }));
    }
}
