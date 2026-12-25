// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the band designer changes (spec 117 §12.3, T79). Every change is one patch of the draft, so one undo: the page
//! tested by its id, then its paper written whole.

use std::collections::BTreeSet;

use cobolt_insight::barcode::BarcodeType;
use cobolt_insight::model::insight::{Color, Page, Sort};
use cobolt_insight::model::semantic::Aggregation;
use cobolt_insight::model::{picture_file, Align, Band, BandKind, BarcodeElement, BoxElement, ChartElement, ChartKind, CustomSheet, Element, FieldElement, Font, Group, ImageElement, InlineRows, Orientation, Over, Paper, RowSort, RowSource, SheetSize, SheetUnit, Stroke, SummaryElement, TextElement, What};
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::paper::{at, font_of, places, query_fields, row_fields, RowField, FORMATS, STRIP};
use crate::paper_texts::word;
use crate::texts::Texts;

/// The clipboard's marker for elements of a paper page.
pub const CLIP_KIND: &str = "powerrustcobol/insight-paper";

/// The designer's grid, in px.
const SNAP: f64 = 2.0;

/// What the designer has selected.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub picked: Vec<String>,
    pub band: Option<usize>,
}

/// What a change makes: the patch, what to say, and what is selected then.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub patch: Value,
    pub message: String,
    pub picked: Vec<String>,
    pub band: Option<usize>,
}

impl Made {
    pub fn json(&self) -> Value {
        json!({ "patch": self.patch, "message": self.message, "picked": self.picked, "band": self.band })
    }
}

fn round(v: f64) -> f64 {
    (v / SNAP).round() * SNAP
}

fn hundredth(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn number(value: &str) -> Result<f64, String> {
    value.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && (0.0..=5000.0).contains(v)).ok_or_else(|| format!("\"{value}\" is not a number from 0 to 5000."))
}

fn colored(value: &str) -> Result<Option<Color>, String> {
    if value.is_empty() { Ok(None) } else { Color::parse(value).map(Some).ok_or_else(|| format!("\"{value}\" is not a color.")) }
}

/// The value of an enum by the word the insight file has for it.
fn named<T: serde::de::DeserializeOwned>(value: &str) -> Result<T, String> {
    serde_json::from_value(value.into()).map_err(|_| format!("\"{value}\" is not a choice here."))
}

fn locate(paper: &Paper, id: &str) -> Option<(usize, usize)> {
    paper.bands.iter().enumerate().find_map(|(b, band)| band.elements.iter().position(|e| e.id == id).map(|e| (b, e)))
}

/// Applies the change `what` = `value` of page `page`. `i` says which, where a setting is one of several.
pub fn change(doc: &Doc, page: &str, sel: &Selection, what: &str, value: &str, i: &str, t: &Texts) -> Result<Made, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    if what == "page_name" || what == "page_remove" {
        return change_page(doc, page, what, value, t);
    }
    let (pi, _, paper) = at(doc, page).ok_or("the page is not a paper report page")?;
    let mut e = Edit { doc, paper: paper.clone(), sel: sel.clone(), pictures: Vec::new(), message: word(t.code, "changed").into(), t };
    e.sel.picked.retain(|id| locate(paper, id).is_some());
    e.sel.band = sel.band.filter(|b| *b < paper.bands.len());
    e.apply(what, value, i)?;
    if what.starts_with("sheet_") || what.starts_with("margin_") || what == "orientation" {
        e.keep_on_the_sheet();
    }
    let mut patch = vec![json!({ "op": "test", "path": format!("/pages/{pi}/id"), "value": page })];
    // A file may leave the empty map out, and a member needs its map.
    if doc.insight.pictures.is_empty() && !e.pictures.is_empty() {
        patch.push(json!({ "op": "add", "path": "/pictures", "value": {} }));
    }
    for (name, address) in &e.pictures {
        patch.push(json!({ "op": "add", "path": format!("/pictures/{}", name.replace('~', "~0").replace('/', "~1")), "value": address }));
    }
    patch.push(json!({ "op": "add", "path": format!("/pages/{pi}/paper"), "value": e.paper }));
    Ok(Made { patch: Value::Array(patch), message: e.message, picked: e.sel.picked, band: e.sel.band })
}

fn change_page(doc: &Doc, page: &str, what: &str, value: &str, t: &Texts) -> Result<Made, String> {
    let (pi, p) = doc.insight.pages.iter().enumerate().find(|(_, p)| p.id == page).ok_or("the insight has no such page")?;
    let test = json!({ "op": "test", "path": format!("/pages/{pi}/id"), "value": page });
    let (op, message) = if what == "page_remove" {
        if doc.insight.pages.len() == 1 {
            return Err(word(t.code, "last_page").into());
        }
        (json!({ "op": "remove", "path": format!("/pages/{pi}") }), word(t.code, "page_removed").replacen("{}", &p.name, 1))
    } else {
        let name = value.trim();
        if name.is_empty() {
            return Err("A page has a name.".into());
        }
        (json!({ "op": "add", "path": format!("/pages/{pi}/name"), "value": name }), word(t.code, "changed").into())
    };
    Ok(Made { patch: json!([test, op]), message, picked: Vec::new(), band: None })
}

/// Adds a page: `dashboard`, or one of the paper templates. Its rows are those of `query`, else of the first query.
pub fn add_page(doc: &Doc, kind: &str, query: Option<&str>, t: &Texts) -> Result<(Made, String), String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let query = query.filter(|q| doc.insight.queries.iter().any(|x| x.id == *q)).or_else(|| doc.insight.queries.first().map(|q| q.id.as_str()));
    let (base, name, paper) = if kind == "dashboard" {
        ("page", word(t.code, "page"), None)
    } else {
        let key = crate::paper_templates::TEMPLATES.into_iter().find(|k| *k == kind).ok_or("there is no such template")?;
        let fields = query.map(|q| query_fields(doc, q)).transpose()?.unwrap_or_default();
        let name = if key == "tpl_blank" { "paper_page" } else { key };
        (key.trim_start_matches("tpl_"), word(t.code, name), Some(crate::paper_templates::make(key, query, &fields, t)?))
    };
    let taken = |id: &str| doc.insight.pages.iter().any(|p| p.id == id);
    let named = |name: &str| doc.insight.pages.iter().any(|p| p.name == name);
    let id = first_free(base, "-", &taken);
    let name = first_free(name, " ", &named);
    let made = Page { id: id.clone(), name: name.clone(), filter: None, visuals: Vec::new(), paper };
    let patch = json!([{ "op": "add", "path": "/pages/-", "value": made }]);
    Ok((Made { patch, message: word(t.code, "page_added").replacen("{}", &name, 1), picked: Vec::new(), band: None }, id))
}

/// `base`, or `base` and the first number from 2 that nothing has.
fn first_free(base: &str, join: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    (2..).map(|n| format!("{base}{join}{n}")).find(|s| !taken(s)).unwrap_or_default()
}

/// The elements `picked` as the clipboard carries them, and how many.
pub fn clip(doc: &Doc, page: &str, picked: &[String]) -> Result<(usize, Value), String> {
    let (_, _, paper) = at(doc, page).ok_or("the page is not a paper report page")?;
    let list: Vec<&Element> = paper.bands.iter().flat_map(|b| &b.elements).filter(|e| picked.contains(&e.id)).collect();
    Ok((list.len(), json!({ "kind": CLIP_KIND, "elements": list })))
}

struct Edit<'a> {
    doc: &'a Doc,
    paper: Paper,
    sel: Selection,
    /// Pictures added, by name.
    pictures: Vec<(String, String)>,
    message: String,
    t: &'a Texts,
}

impl Edit<'_> {
    fn w(&self, key: &'static str) -> &'static str {
        word(self.t.code, key)
    }

    fn apply(&mut self, what: &str, value: &str, i: &str) -> Result<(), String> {
        let at = i.parse::<usize>().ok();
        let on = value == "true";
        match what {
            "add" => self.add(value),
            "remove" => self.remove(),
            "paste" => self.paste(value),
            "move" | "nudge" => self.shift(value, what == "move"),
            "resize" => self.resize(value),
            "picture" => self.picture(value),

            "band_add" => self.add_band(named_kind(value)?),
            "band_remove" => self.remove_band(at.ok_or("no band")?),
            "band_height" => self.band_height(at, number(value)?),
            "zebra" | "grow" | "collapse" | "off" => {
                let b = self.band()?;
                *match what {
                    "zebra" => &mut b.zebra,
                    "grow" => &mut b.grow,
                    "collapse" => &mut b.collapse,
                    _ => &mut b.off,
                } = on;
                Ok(())
            }

            "group_add" => self.add_group(value),
            "group_remove" => self.remove_group(at.ok_or("no group")?),
            "group_desc" | "group_new_page" | "group_repeat" => {
                let g = at.and_then(|l| self.paper.groups.get_mut(l)).ok_or("no group")?;
                *match what {
                    "group_desc" => &mut g.desc,
                    "group_new_page" => &mut g.new_page,
                    _ => &mut g.repeat,
                } = on;
                Ok(())
            }

            "sheet_size" => {
                let sheet = &mut self.paper.sheet;
                sheet.size = match value {
                    "Letter" => SheetSize::Letter,
                    "Legal" => SheetSize::Legal,
                    // It starts as the sheet it was.
                    "custom" => SheetSize::Custom(CustomSheet::of_px(sheet.px(), SheetUnit::Mm)),
                    _ => SheetSize::A4,
                };
                Ok(())
            }
            "sheet_width" | "sheet_height" | "sheet_unit" => {
                let SheetSize::Custom(c) = &mut self.paper.sheet.size else { return Err("the sheet has a standard size".into()) };
                match what {
                    "sheet_width" => c.width = number(value)?,
                    "sheet_height" => c.height = number(value)?,
                    _ => {
                        let unit = if value == "in" { SheetUnit::In } else { SheetUnit::Mm };
                        *c = CustomSheet::of_px((c.width * c.unit.px(), c.height * c.unit.px()), unit);
                    }
                }
                Ok(())
            }
            "orientation" => {
                self.paper.sheet.orientation = if value == "landscape" { Orientation::Landscape } else { Orientation::Portrait };
                Ok(())
            }
            "margin_top" | "margin_right" | "margin_bottom" | "margin_left" => {
                let side = ["margin_top", "margin_right", "margin_bottom", "margin_left"].iter().position(|m| *m == what).unwrap_or(0);
                self.paper.sheet.margins[side] = number(value)?;
                Ok(())
            }
            "money" => {
                self.paper.money = Some(value.trim().to_owned()).filter(|m| !m.is_empty() && m != "{}");
                Ok(())
            }
            "sort" => {
                if value.is_empty() {
                    self.paper.sort.clear();
                } else {
                    let desc = self.paper.sort.first().is_some_and(|s| s.desc);
                    self.paper.sort = vec![RowSort { field: value.into(), desc }];
                }
                Ok(())
            }
            "sort_desc" => {
                self.paper.sort.first_mut().ok_or("the rows have no order")?.desc = on;
                Ok(())
            }
            "rows" => {
                self.paper.rows = match value.strip_prefix("q:") {
                    Some(q) => RowSource::Query(q.into()),
                    None => RowSource::Inline(InlineRows { fields: vec!["text".into()], rows: vec![vec![String::new()]] }),
                };
                Ok(())
            }
            "inline_fields" | "inline_cell" | "inline_add" | "inline_remove" => self.inline(what, value, i),

            _ => {
                if self.sel.picked.is_empty() {
                    return Err("Select an element first.".into());
                }
                let picked: BTreeSet<String> = self.sel.picked.iter().cloned().collect();
                let whole = self.paper.sheet.printable();
                for b in &mut self.paper.bands {
                    let height = b.height;
                    for e in b.elements.iter_mut().filter(|e| picked.contains(&e.id)) {
                        set(e, what, value, whole, height)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// Closes the elements up sideways, all by as much, when the sheet became too narrow for one of them: a table's
    /// columns keep their order and their proportions, and none is left where the page may not have it.
    fn keep_on_the_sheet(&mut self) {
        let whole = self.paper.sheet.printable();
        let reach = self.paper.bands.iter().flat_map(|b| &b.elements).map(|e| e.x + e.w).fold(0.0, f64::max);
        if whole < 1.0 || reach <= whole {
            return;
        }
        let down = |v: f64| (v * whole / reach * 100.0).floor() / 100.0;
        for e in self.paper.bands.iter_mut().flat_map(|b| &mut b.elements) {
            (e.x, e.w) = (down(e.x), down(e.w));
        }
        self.message = self.w("closed_up").into();
    }

    fn fields(&self) -> Vec<RowField> {
        row_fields(self.doc, &self.paper.rows).unwrap_or_default()
    }

    /// The band a new element goes to: the selected one, the selected element's, the detail, or the first.
    fn target(&self) -> Result<usize, String> {
        self.sel
            .band
            .or_else(|| self.sel.picked.last().and_then(|id| locate(&self.paper, id)).map(|(b, _)| b))
            .or_else(|| self.paper.bands.iter().position(|b| b.kind == BandKind::Detail))
            .or(if self.paper.bands.is_empty() { None } else { Some(0) })
            .ok_or_else(|| self.w("add_band").to_owned())
    }

    fn band(&mut self) -> Result<&mut Band, String> {
        let b = self.sel.band.ok_or("Select a band first.")?;
        Ok(&mut self.paper.bands[b])
    }

    /// The band whose area or strip has the height `y` of the surface, and the top of its area.
    fn band_at(&self, y: f64) -> Option<(usize, f64)> {
        let (places, _) = places(&self.paper);
        places.iter().copied().filter(|(_, top)| top - STRIP <= y).last().or(places.first().copied())
    }

    fn new_id(&self, base: &str) -> String {
        first_free(base, "-", &|id| locate(&self.paper, id).is_some())
    }

    /// A new element: `{"kind", "field"?, "x"?, "y"?}`, where `x` and `y` are on the surface.
    fn add(&mut self, value: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
        let kind = v["kind"].as_str().unwrap_or_default();
        let dropped = v["x"].as_f64().zip(v["y"].as_f64());
        let (band, top) = match dropped.and_then(|(_, y)| self.band_at(y)) {
            Some(b) => b,
            None => (self.target()?, 0.0),
        };
        let fields = self.fields();
        let of = |name: Option<&str>| name.and_then(|n| fields.iter().find(|f| f.name == n));
        let asked = of(v["field"].as_str());
        let band_kind = self.paper.bands[band].kind;
        let in_group = matches!(band_kind, BandKind::GroupHeader(_) | BandKind::GroupFooter(_)) || (band_kind == BandKind::Detail && !self.paper.groups.is_empty());
        let agg = |f: &RowField| if f.measure || matches!(f.ty, cobolt_insight::model::ColumnType::Integer | cobolt_insight::model::ColumnType::Decimal) { Aggregation::Sum } else { Aggregation::Count };
        let summary = |f: &RowField| {
            What::Summary(SummaryElement {
                field: f.name.clone(),
                agg: agg(f),
                over: if in_group { Over::Group } else { Over::Report },
                times: None,
                format: None,
                font: Font { align: Align::Right, ..Font::default() },
            })
        };
        let none = || self.w("needs_group").to_owned();
        let text = || TextElement { text: self.w("c_new").into(), font: Font::default() };
        let (what, w, h): (What, f64, f64) = match kind {
            "text" => (What::Text(text()), 160.0, 20.0),
            "paragraph" => (What::Paragraph(text()), 300.0, 60.0),
            "field" => {
                let f = asked.or(fields.first()).ok_or_else(none)?;
                // A value dropped where a total goes is that total.
                if f.measure && !matches!(band_kind, BandKind::Detail) {
                    (summary(f), 120.0, 20.0)
                } else {
                    let align = if f.measure { Align::Right } else { Align::Left };
                    (What::Field(FieldElement { field: f.name.clone(), format: None, font: Font { align, ..Font::default() } }), 120.0, 20.0)
                }
            }
            "summary" => (summary(asked.or(fields.iter().find(|f| f.measure)).or(fields.first()).ok_or_else(none)?), 120.0, 20.0),
            "line" => (What::Line(Stroke { weight: 1.0, color: None }), 200.0, 0.0),
            "box" => (What::Box(BoxElement { fill: None, stroke: Some(Stroke { weight: 1.0, color: None }) }), 200.0, 60.0),
            "image" => (What::Image(ImageElement { asset: self.doc.insight.pictures.keys().next().cloned().unwrap_or_default() }), 120.0, 60.0),
            "barcode" => {
                let value = asked.or(fields.first()).map_or_else(|| "1234567890".to_owned(), |f| format!("{{{}}}", f.name));
                (What::Barcode(BarcodeElement { value, kind: BarcodeType::Code128, qr: None, pdf417: None, readable: true, dark: None, light: None }), 200.0, 56.0)
            }
            "chart" => {
                // The first value for each first word: in a group, not the word that has one value there.
                let group = self.paper.groups.last().map(|g| g.field.as_str()).filter(|_| in_group);
                let words = || fields.iter().filter(|f| !f.measure);
                let by = words().find(|f| Some(f.name.as_str()) != group).or(words().next()).or(fields.first()).ok_or_else(none)?;
                let f = asked.or(fields.iter().find(|f| f.measure)).unwrap_or(by);
                let over = if in_group { Over::Group } else { Over::Report };
                let chart = ChartElement { kind: ChartKind::Column, by: by.name.clone(), field: f.name.clone(), agg: agg(f), over, sort: Sort::Natural, format: None, labels: true, color: None, font: Font { size: 11.0, ..Font::default() } };
                (What::Chart(chart), 360.0, 180.0)
            }
            _ => return Err(format!("\"{kind}\" is not an element.")),
        };
        let whole = self.paper.sheet.printable();
        let w = w.min(whole);
        let (x, y) = match dropped {
            Some((x, y)) => (round(x - self.paper.sheet.margins[3]).clamp(0.0, (whole - w).max(0.0)), round((y - top).max(0.0))),
            None => free_place(&self.paper.bands[band], w, h, whole),
        };
        let id = self.new_id(kind);
        self.put(band, Element { id: id.clone(), x, y, w, h, what });
        self.sel = Selection { picked: vec![id], band: None };
        Ok(())
    }

    /// Puts an element in a band, which grows to hold it.
    fn put(&mut self, band: usize, e: Element) {
        let b = &mut self.paper.bands[band];
        b.height = b.height.max(e.y + e.h);
        b.elements.push(e);
    }

    fn remove(&mut self) -> Result<(), String> {
        let picked = std::mem::take(&mut self.sel.picked);
        for b in &mut self.paper.bands {
            b.elements.retain(|e| !picked.contains(&e.id));
        }
        self.message = self.w("removed").replacen("{}", &picked.len().to_string(), 1);
        Ok(())
    }

    fn paste(&mut self, value: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(value).unwrap_or(Value::Null);
        if v["kind"] != CLIP_KIND {
            return Err(self.t.paste_nothing.into());
        }
        let list: Vec<Element> = serde_json::from_value(v["elements"].clone()).map_err(|_| self.t.paste_nothing)?;
        let band = self.target()?;
        let whole = self.paper.sheet.printable();
        let mut ids = Vec::new();
        for mut e in list {
            e.id = self.new_id(&e.id);
            let covered = self.paper.bands[band].elements.iter().any(|o| o.x == e.x && o.y == e.y);
            let by = if covered { 8.0 } else { 0.0 };
            e.x = (e.x + by).min((whole - e.w).max(0.0));
            e.y += by;
            ids.push(e.id.clone());
            self.put(band, e);
        }
        self.sel = Selection { picked: ids, band: None };
        Ok(())
    }

    /// Moves the selected elements by `{"dx", "dy"}`. A drag may take them to another band, where the last one picked lands.
    fn shift(&mut self, value: &str, across: bool) -> Result<(), String> {
        let (dx, dy) = pair(value, "dx", "dy")?;
        let lead = self.sel.picked.last().and_then(|id| locate(&self.paper, id)).ok_or("Select an element first.")?;
        let (places, _) = places(&self.paper);
        let top = |b: usize| places.iter().find(|(i, _)| *i == b).map_or(0.0, |(_, y)| *y);
        let whole = self.paper.sheet.printable();
        let held = &self.paper.bands[lead.0].elements[lead.1];
        // The middle of the element held says the band, so a small move out of the edge stays.
        let to = if across { self.band_at(top(lead.0) + held.y + dy + held.h / 2.0).map_or(lead.0, |(b, _)| b) } else { lead.0 };
        let (from_top, to_top) = (top(lead.0), top(to));
        for id in self.sel.picked.clone() {
            let Some((b, k)) = locate(&self.paper, &id) else { continue };
            let height = self.paper.bands[b].height;
            let e = &mut self.paper.bands[b].elements[k];
            let x = round(e.x + dx).clamp(0.0, (whole - e.w).max(0.0));
            if to == lead.0 || b != lead.0 {
                let y = round(e.y + dy).clamp(0.0, (height - e.h).max(0.0));
                (e.x, e.y) = (if dx == 0.0 { e.x } else { x }, if dy == 0.0 { e.y } else { y });
            } else {
                let mut e = self.paper.bands[b].elements.remove(k);
                let room = (self.paper.bands[to].height - e.h).max(0.0);
                (e.x, e.y) = (x, round(from_top + e.y + dy - to_top).clamp(0.0, room));
                self.put(to, e);
            }
        }
        Ok(())
    }

    /// The selected element's corner moved by `{"dx", "dy"}`.
    fn resize(&mut self, value: &str) -> Result<(), String> {
        let (dx, dy) = pair(value, "dx", "dy")?;
        let (b, k) = self.sel.picked.last().and_then(|id| locate(&self.paper, id)).ok_or("Select an element first.")?;
        let whole = self.paper.sheet.printable();
        let height = self.paper.bands[b].height;
        let e = &mut self.paper.bands[b].elements[k];
        let line = matches!(e.what, What::Line(_));
        let least = if line { 0.0 } else { 4.0 };
        e.w = round(e.w + dx).clamp(least, (whole - e.x).max(least));
        e.h = round(e.h + dy).clamp(least, (height - e.y).max(least));
        if line && e.w == 0.0 && e.h == 0.0 {
            e.w = SNAP;
        }
        Ok(())
    }

    fn picture(&mut self, value: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
        let address = v["data"].as_str().unwrap_or_default();
        picture_file(address)?;
        let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("picture");
        let known = &self.doc.insight.pictures;
        // The same file again is the same picture.
        let name = match known.iter().find(|(_, a)| *a == address) {
            Some((n, _)) => n.clone(),
            None => first_free(name, " ", &|n| known.contains_key(n)),
        };
        if !known.contains_key(&name) {
            self.pictures.push((name.clone(), address.to_owned()));
        }
        for b in &mut self.paper.bands {
            for e in b.elements.iter_mut().filter(|e| self.sel.picked.contains(&e.id)) {
                if let What::Image(i) = &mut e.what {
                    i.asset = name.clone();
                }
            }
        }
        Ok(())
    }

    fn add_band(&mut self, kind: BandKind) -> Result<(), String> {
        if self.paper.bands.iter().any(|b| b.kind == kind) || !crate::paper::kinds(&self.paper).contains(&kind) {
            return Err("The page has this band already.".into());
        }
        self.paper.bands.push(new_band(kind, 32.0));
        self.sel = Selection { picked: Vec::new(), band: Some(self.paper.bands.len() - 1) };
        Ok(())
    }

    fn remove_band(&mut self, band: usize) -> Result<(), String> {
        if band >= self.paper.bands.len() {
            return Err("The page has no such band.".into());
        }
        self.paper.bands.remove(band);
        self.sel = Selection::default();
        Ok(())
    }

    /// A band is never lower than its elements.
    fn band_height(&mut self, band: Option<usize>, height: f64) -> Result<(), String> {
        let at = band.or(self.sel.band).filter(|b| *b < self.paper.bands.len()).ok_or("Select a band first.")?;
        let b = &mut self.paper.bands[at];
        let least = b.elements.iter().map(|e| e.y + e.h).fold(4.0, f64::max);
        b.height = hundredth(height.max(least));
        self.sel = Selection { picked: Vec::new(), band: Some(at) };
        Ok(())
    }

    /// Groups the rows by a field, inside the groups there are, with a header that names it and a footer.
    fn add_group(&mut self, field: &str) -> Result<(), String> {
        if field.is_empty() || self.paper.groups.iter().any(|g| g.field == field) {
            return Err("Choose a field the rows are not grouped by yet.".into());
        }
        let level = self.paper.groups.len();
        self.paper.groups.push(Group { field: field.into(), desc: false, new_page: false, repeat: false });
        self.paper.sort.retain(|s| s.field != field);
        let mut header = new_band(BandKind::GroupHeader(level), 24.0);
        let id = self.new_id("group");
        header.elements.push(Element { id, x: 0.0, y: 2.0, w: 300.0_f64.min(self.paper.sheet.printable()), h: 20.0, what: What::Text(TextElement { text: format!("{{{field}}}"), font: Font { bold: true, ..Font::default() } }) });
        self.paper.bands.push(header);
        self.paper.bands.push(new_band(BandKind::GroupFooter(level), 24.0));
        self.sel = Selection { picked: Vec::new(), band: Some(self.paper.bands.len() - 2) };
        Ok(())
    }

    /// Takes a group away with its bands; the groups inside it move out one level.
    fn remove_group(&mut self, level: usize) -> Result<(), String> {
        if level >= self.paper.groups.len() {
            return Err("The page has no such group.".into());
        }
        self.paper.groups.remove(level);
        self.paper.bands.retain(|b| b.kind != BandKind::GroupHeader(level) && b.kind != BandKind::GroupFooter(level));
        for b in &mut self.paper.bands {
            if let BandKind::GroupHeader(l) | BandKind::GroupFooter(l) = &mut b.kind {
                if *l > level {
                    *l -= 1;
                }
            }
        }
        self.sel = Selection::default();
        Ok(())
    }

    fn inline(&mut self, what: &str, value: &str, i: &str) -> Result<(), String> {
        let RowSource::Inline(rows) = &mut self.paper.rows else { return Err("the rows come from a query".into()) };
        match what {
            "inline_fields" => {
                let names: Vec<String> = value.split(',').map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect();
                if names.is_empty() {
                    return Err("The rows have at least one field.".into());
                }
                for r in &mut rows.rows {
                    r.resize(names.len(), String::new());
                }
                rows.fields = names;
            }
            "inline_add" => rows.rows.push(vec![String::new(); rows.fields.len()]),
            "inline_remove" => {
                let r = i.parse::<usize>().ok().filter(|r| *r < rows.rows.len()).ok_or("no such row")?;
                rows.rows.remove(r);
            }
            _ => {
                let cell = i.split_once(':').and_then(|(r, c)| rows.rows.get_mut(r.parse::<usize>().ok()?)?.get_mut(c.parse::<usize>().ok()?)).ok_or("no such row")?;
                *cell = value.to_owned();
            }
        }
        Ok(())
    }
}

fn named_kind(value: &str) -> Result<BandKind, String> {
    serde_json::from_str(value).map_err(|_| format!("\"{value}\" is not a band."))
}

pub fn new_band(kind: BandKind, height: f64) -> Band {
    Band { kind, height, zebra: false, grow: false, collapse: false, off: false, elements: Vec::new() }
}

fn pair(value: &str, a: &str, b: &str) -> Result<(f64, f64), String> {
    let v: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
    let n = |k: &str| v[k].as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("\"{k}\" is not a number"));
    Ok((n(a)?, n(b)?))
}

/// The first place of a band, by rows of 4 px, that covers nothing; else its corner.
fn free_place(b: &Band, w: f64, h: f64, whole: f64) -> (f64, f64) {
    let covers = |x: f64, y: f64| b.elements.iter().any(|e| x < e.x + e.w.max(1.0) && e.x < x + w && y < e.y + e.h.max(1.0) && e.y < y + h.max(1.0));
    let steps = |to: f64, by: f64| (0..=(to.max(0.0) / by) as usize).map(move |n| n as f64 * by);
    let place = steps(b.height - h, 4.0).find_map(|y| steps(whole - w, 8.0).find(|x| !covers(*x, y)).map(|x| (x, y)));
    place.unwrap_or((0.0, if b.elements.is_empty() { 0.0 } else { b.elements.iter().map(|e| e.y + e.h).fold(0.0, f64::max).ceil() }))
}

/// One setting of an element. A setting its kind does not have is left alone, for several may be selected.
fn set(e: &mut Element, what: &str, value: &str, whole: f64, height: f64) -> Result<(), String> {
    let on = value == "true";
    if let Some(name) = what.strip_prefix("font_") {
        let Some(font) = font_mut(&mut e.what) else { return Ok(()) };
        match name {
            "size" => font.size = number(value)?.clamp(4.0, 200.0),
            "bold" => font.bold = on,
            "upper" => font.upper = on,
            "align" => font.align = named(value)?,
            "color" => font.color = colored(value)?,
            _ => return Err(format!("\"{what}\" is not a setting.")),
        }
        return Ok(());
    }
    let format = || FORMATS.iter().find(|(k, _)| *k == value).map(|(_, f)| *f);
    match (what, &mut e.what) {
        ("x", _) => e.x = number(value)?.min((whole - e.w).max(0.0)),
        ("y", _) => e.y = number(value)?.min((height - e.h).max(0.0)),
        ("w", _) => e.w = number(value)?.min((whole - e.x).max(0.0)),
        ("h", _) => e.h = number(value)?.min((height - e.y).max(0.0)),
        ("text", What::Text(t) | What::Paragraph(t)) => t.text = value.into(),
        ("field", What::Field(f)) => f.field = value.into(),
        ("field", What::Summary(s)) => s.field = value.into(),
        ("field", What::Chart(c)) => c.field = value.into(),
        ("by", What::Chart(c)) => c.by = value.into(),
        ("chart", What::Chart(c)) => c.kind = named(value)?,
        ("chart_sort", What::Chart(c)) => c.sort = named(value)?,
        ("labels", What::Chart(c)) => c.labels = on,
        ("marks", What::Chart(c)) => c.color = colored(value)?,
        ("format", What::Chart(c)) => c.format = format(),
        ("agg", What::Chart(c)) => c.agg = named(&value.to_lowercase())?,
        ("over", What::Chart(c)) => c.over = if value == "over_report" { Over::Report } else { Over::Group },
        ("format", What::Field(f)) => f.format = format(),
        ("format", What::Summary(s)) => s.format = format(),
        ("agg", What::Summary(s)) => s.agg = named(&value.to_lowercase())?,
        ("over", What::Summary(s)) => s.over = if value == "over_report" { Over::Report } else { Over::Group },
        ("times", What::Summary(s)) => s.times = Some(value.trim().replace(',', ".")).filter(|t| !t.is_empty()),
        ("weight", What::Line(s)) => s.weight = number(value)?.clamp(0.1, 50.0),
        ("weight", What::Box(BoxElement { stroke: Some(s), .. })) => s.weight = number(value)?.clamp(0.1, 50.0),
        ("line_color", What::Line(s)) => s.color = colored(value)?,
        ("line_color", What::Box(BoxElement { stroke: Some(s), .. })) => s.color = colored(value)?,
        ("fill", What::Box(b)) => b.fill = colored(value)?,
        ("outline", What::Box(b)) => b.stroke = on.then_some(Stroke { weight: 1.0, color: None }),
        ("asset", What::Image(i)) => i.asset = value.into(),
        ("barcode", What::Barcode(b)) => {
            b.kind = named(value)?;
            // The settings of a type go with it.
            (b.qr, b.pdf417) = (None, None);
        }
        ("value", What::Barcode(b)) => b.value = value.into(),
        ("qr", What::Barcode(b)) => b.qr = Some(named(value)?),
        ("pdf417", What::Barcode(b)) => b.pdf417 = value.parse().ok(),
        ("readable", What::Barcode(b)) => b.readable = on,
        ("dark", What::Barcode(b)) => b.dark = colored(value)?,
        ("light", What::Barcode(b)) => b.light = colored(value)?,
        ("text" | "field" | "format" | "agg" | "over" | "times" | "weight" | "line_color" | "fill" | "outline" | "asset" | "barcode" | "value" | "qr" | "pdf417" | "readable" | "dark" | "light" | "by" | "chart" | "chart_sort" | "labels" | "marks", _) => {}
        _ => return Err(format!("\"{what}\" is not a setting.")),
    }
    Ok(())
}

fn font_mut(what: &mut What) -> Option<&mut Font> {
    font_of(what)?;
    match what {
        What::Text(x) | What::Paragraph(x) => Some(&mut x.font),
        What::Field(x) => Some(&mut x.font),
        What::Summary(x) => Some(&mut x.font),
        What::Chart(x) => Some(&mut x.font),
        _ => None,
    }
}
