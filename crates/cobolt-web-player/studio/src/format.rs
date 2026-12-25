// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Format pane** (spec 117 §4.2, §4.4, T36).
//!
//! With a visual selected it shows the visual's **Data**: its data source and its dataset (picking either rebinds the
//! visual as T11's `rebind` does: a slot whose field the new dataset has is kept, an empty required slot is filled, the
//! rest is said). Then the **field wells** (T53), one per slot the visual's kind draws, each holding its field as a chip
//! (a measure's with its aggregation), and the dataset's fields by dimension and measure: a click puts a field in the
//! first free well of its kind, a drag puts it in the well it is dropped on. A value well adds its field up, so a
//! dimension dropped there is counted (T54).
//! Then its title and its **Colors**: the card and the text over the theme's, with the contrast ratio of
//! text on card, flagged when it is below WCAG AA. With nothing selected it shows the insight's **Theme**: background,
//! card and text colors (§4.4).
//!
//! Every change is one JSON Patch for the draft (T33): the visual replaced whole after a test of its id, the theme
//! added whole, and a new default query added when a source is picked whose query the insight has not.

use cobolt_insight::contrast::{self, card_colors, AA, AAA};
use cobolt_insight::fields::{added_up, default_query, rebind, set_aggregation, tidy_aggregations, QueryField, Slot};
use cobolt_insight::model::insight::{Color, Style, Theme, Visual, VisualKind};
use cobolt_insight::model::semantic::Aggregation;
use cobolt_insight::model::View3d;
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::esc;
use crate::icons;
use crate::texts::Texts;
use crate::visuals::{auto_title, kind_label};

/// The slots a visual of `kind` draws (§15's roles: Axis `dim`, Stack by `dim2`, Value `measure`, Reference `measure2`,
/// Size `measure3`), as the player reads them: a KPI or gauge its value against a reference, a chart its axis, series,
/// value and reference rule, a donut its slices and a treemap its tiles with their values, a heatmap and 3D columns
/// their axis, rows and value, a scatter its dots with their colors, their two values and their size, a table every
/// slot as a column.
pub fn slots_of(kind: VisualKind) -> &'static [Slot] {
    match kind {
        VisualKind::Kpi | VisualKind::Gauge => &[Slot::Measure, Slot::Measure2],
        VisualKind::Column | VisualKind::Bar | VisualKind::Line | VisualKind::Area => &[Slot::Dim, Slot::Dim2, Slot::Measure, Slot::Measure2],
        VisualKind::Donut | VisualKind::Treemap => &[Slot::Dim, Slot::Measure],
        VisualKind::Heatmap | VisualKind::Bar3d => &[Slot::Dim, Slot::Dim2, Slot::Measure],
        VisualKind::Table | VisualKind::Scatter => &Slot::ALL,
    }
}

/// What people see for `slot` of a visual of `kind`: its role, said as what it does there.
pub fn slot_label(kind: VisualKind, slot: Slot, t: &Texts) -> &'static str {
    match (kind, slot) {
        (VisualKind::Heatmap | VisualKind::Bar3d, Slot::Dim2) => return t.slot_rows,
        (VisualKind::Scatter, Slot::Dim2) => return t.slot_color,
        (VisualKind::Scatter, Slot::Measure) => return t.slot_across,
        (VisualKind::Scatter, Slot::Measure2) => return t.slot_up,
        _ => {}
    }
    match slot {
        Slot::Dim => t.slot_axis,
        Slot::Dim2 => t.slot_stack,
        Slot::Measure => t.slot_value,
        Slot::Measure2 => t.slot_reference,
        Slot::Measure3 => t.slot_size,
    }
}

/// Puts `value` in `slot` of `v` (T11's own setter is the model's).
fn set_slot(v: &mut Visual, slot: Slot, value: Option<String>) {
    match slot {
        Slot::Dim => v.dim = value,
        Slot::Dim2 => v.dim2 = value,
        Slot::Measure => v.measure = value,
        Slot::Measure2 => v.measure2 = value,
        Slot::Measure3 => v.measure3 = value,
    }
}

fn slot_named(key: &str) -> Option<Slot> {
    Slot::from_key(key)
}

/// The aggregations a measure well offers, in the order its picker lists them.
pub const AGGREGATIONS: [Aggregation; 5] = [Aggregation::Sum, Aggregation::Avg, Aggregation::Min, Aggregation::Max, Aggregation::Count];

pub fn agg_label(agg: Aggregation, t: &Texts) -> &'static str {
    match agg {
        Aggregation::Sum => t.agg_sum,
        Aggregation::Avg => t.agg_avg,
        Aggregation::Min => t.agg_min,
        Aggregation::Max => t.agg_max,
        Aggregation::Count => t.agg_count,
    }
}

/// The aggregation an option's value names: the insight file's own word (`avg`), which is its SQL function's.
fn agg_named(key: &str) -> Option<Aggregation> {
    AGGREGATIONS.into_iter().find(|a| a.sql().eq_ignore_ascii_case(key))
}

fn agg_key(agg: Aggregation) -> String {
    agg.sql().to_ascii_lowercase()
}

/// Puts `f` in `slot` of `v`: a value slot adds it up by `carried` (the aggregation of the well a chip left), else by
/// its own; a dimension there is counted, the one way it can be added up (T54).
fn place(v: &mut Visual, slot: Slot, f: &QueryField, carried: Option<Aggregation>) {
    set_slot(v, slot, Some(f.name.clone()));
    v.agg.remove(slot.key());
    if slot.wants_measure() {
        let agg = if f.is_measure() { carried } else { Some(Aggregation::Count) };
        if let Some(agg) = agg {
            v.agg.insert(slot.key().to_string(), agg);
        }
    }
}

/// "Contrast 17.6:1 · passes WCAG AAA", in the Studio's language (§4.4).
pub fn contrast_text(ratio: f64, t: &Texts) -> String {
    let shown = format!("{:.1}", (ratio * 10.0).floor() / 10.0);
    let words = if ratio >= AAA {
        t.contrast_aaa
    } else if ratio >= AA {
        t.contrast_aa
    } else {
        t.contrast_low
    };
    words.replacen("{}", &shown, 1)
}

/// Where visual `id` is: its page's index and its own.
fn locate(doc: &Doc, id: &str) -> Option<(usize, usize)> {
    doc.insight.pages.iter().enumerate().find_map(|(pi, p)| p.visuals.iter().position(|v| v.id == id).map(|vi| (pi, vi)))
}

/// The fields of query `id`, or why they cannot be had.
fn fields_of(doc: &Doc, id: &str) -> Result<Vec<QueryField>, String> {
    let q = doc.insight.queries.iter().find(|q| q.id == id).ok_or_else(|| format!("the insight has no query {id}"))?;
    doc.fields(q, &doc.catalog()?)
}

fn disabled(doc: &Doc) -> &'static str {
    if doc.read_only.is_some() {
        " disabled"
    } else {
        ""
    }
}

/// The pane for visual `visual` (the theme when it is not given or not found).
pub fn pane(doc: &Doc, visual: Option<&str>, t: &Texts) -> String {
    match visual.and_then(|id| locate(doc, id)) {
        Some((pi, vi)) => visual_pane(doc, &doc.insight.pages[pi].visuals[vi], t),
        None => theme_pane(doc, t),
    }
}

fn color_row(out: &mut String, what: &str, label: &str, value: &str, set: bool, reset: &str, off: &str) {
    out.push_str(&format!(
        "<div class=\"row\"><label>{0} <input type=\"color\" data-change=\"{what}\" aria-label=\"{0}\" value=\"{1}\"{off}></label>",
        esc(label),
        esc(value)
    ));
    if set {
        out.push_str(&format!("<button type=\"button\" class=\"reset\" data-change=\"{what}\" data-value=\"\"{off}>{}</button>", esc(reset)));
    }
    out.push_str("</div>");
}

fn contrast_line(out: &mut String, ratio: f64, t: &Texts) {
    let low = if ratio < AA { " low" } else { "" };
    out.push_str(&format!("<p class=\"contrast{low}\">{}</p>", esc(&contrast_text(ratio, t))));
}

/// The swatch of a canvas nobody colored.
const AUTO_CANVAS: &str = "#0a0f1d";

fn theme_pane(doc: &Doc, t: &Texts) -> String {
    let off = disabled(doc);
    let theme = &doc.insight.theme;
    let colors = card_colors(theme, None);
    let mut out = format!("<p class=\"muted hint\">{}</p><h3>{}</h3>", esc(t.f_pick_hint), esc(t.theme));
    out.push_str("<div class=\"fmt\" data-theme=\"1\">");
    // Its own, or its theme's (spec 125).
    let canvas = cobolt_insight::look::canvas(theme).color.map(|c| c.to_string());
    // A canvas nobody colored shows what is behind it: the Studio's screen and the Spatial forms' dark glass (T45).
    color_row(&mut out, "canvas", t.f_background, canvas.as_deref().unwrap_or(AUTO_CANVAS), theme.canvas.color.is_some(), t.f_auto, off);
    color_row(&mut out, "card", t.f_card, &contrast::hex(colors.card), theme.card.is_some(), t.f_auto, off);
    color_row(&mut out, "ink", t.f_text, &contrast::hex(colors.ink), theme.ink.is_some(), t.f_auto, off);
    contrast_line(&mut out, colors.ratio, t);
    // What the insight's readers may do (M10).
    out.push_str(&format!(
        "<h3>{}</h3><div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"notes\"{}{off}> {}</label></div><p class=\"muted hint\">{}</p>",
        esc(t.f_readers),
        if doc.insight.notes { " checked" } else { "" },
        esc(t.f_notes),
        esc(t.f_notes_hint)
    ));
    out.push_str("</div>");
    out
}

/// Where a 3D chart opens: the two angles, which dragging it on the canvas sets too.
fn view_rows(out: &mut String, v: &Visual, t: &Texts, off: &str) {
    let now = v.seen_from();
    out.push_str(&format!("<h3>{}</h3><div class=\"row two\">", esc(t.view)));
    for (what, label, value, (lo, hi)) in [("turn", t.view_turn, now.turn, (-180.0, 180.0)), ("tilt", t.view_tilt, now.tilt, View3d::TILTS)] {
        out.push_str(&format!("<label>{0} <input type=\"number\" data-change=\"{what}\" aria-label=\"{0}\" value=\"{1}\" min=\"{lo}\" max=\"{hi}\" step=\"5\"{off}></label>", esc(label), value.round()));
    }
    out.push_str("</div>");
    if v.view.is_some() {
        out.push_str(&format!("<div class=\"row\"><button type=\"button\" class=\"reset\" data-change=\"view\" data-value=\"\"{off}>{}</button></div>", esc(t.view_reset)));
    }
    out.push_str(&format!("<p class=\"muted hint\">{}</p>", esc(t.view_hint)));
}

fn visual_pane(doc: &Doc, v: &Visual, t: &Texts) -> String {
    let off = disabled(doc);
    let mut out = format!("<div class=\"fmt\" data-visual=\"{}\"><h3>{}</h3>", esc(&v.id), esc(kind_label(v.kind, t)));

    // Title.
    out.push_str(&format!(
        "<div class=\"row\"><label>{0} <input type=\"text\" data-change=\"title\" aria-label=\"{0}\" value=\"{1}\"{off}></label></div>",
        esc(t.f_title),
        esc(&v.title)
    ));
    out.push_str(&format!(
        "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"title_auto\"{}{off}> {}</label></div>",
        if v.title_auto { " checked" } else { "" },
        esc(t.f_title_auto)
    ));

    if v.kind == VisualKind::Bar3d {
        view_rows(&mut out, v, t, off);
    }

    // Data: the source, the query, the slots.
    out.push_str(&format!("<h3>{}</h3>", esc(t.data)));
    let query = doc.insight.queries.iter().find(|q| q.id == v.query);
    // An insight on no model reads its queries only (spec 124 R15): no data source to choose.
    let on_model = doc.insight.model.is_some();
    if on_model {
    out.push_str(&format!("<div class=\"row\"><label>{0} <select data-change=\"source\" aria-label=\"{0}\"{off}>", esc(t.f_source)));
    for s in &doc.sources {
        let current = query.is_some_and(|q| q.source.eq_ignore_ascii_case(&s.table.name));
        out.push_str(&format!(
            "<option value=\"{}\"{}>{} · {}</option>",
            esc(&s.name),
            if current { " selected" } else { "" },
            esc(&s.table.name),
            esc(&s.name)
        ));
    }
    out.push_str("</select></label></div>");
    }
    out.push_str(&format!("<div class=\"row\"><label>{0} <select data-change=\"query\" aria-label=\"{0}\"{off}>", esc(t.query)));
    for q in &doc.insight.queries {
        out.push_str(&format!(
            "<option value=\"{}\"{}>{} — {}</option>",
            esc(&q.id),
            if q.id == v.query { " selected" } else { "" },
            esc(&q.name),
            esc(&t.used_by(doc.visuals_of(&q.id).len()))
        ));
    }
    out.push_str("</select></label></div>");
    match fields_of(doc, &v.query) {
        Ok(fields) => {
            wells(&mut out, v, &fields, t, off);
            field_list(&mut out, v, &fields, t, off);
        }
        Err(why) => {
            let name = query.map_or(v.query.as_str(), |q| q.name.as_str());
            out.push_str(&format!("<p class=\"needs\">{}</p>", esc(&t.query_broken.replacen("{}", name, 1).replacen("{}", &why, 1))));
        }
    }

    // Colors: the visual's over the theme's.
    out.push_str(&format!("<h3>{}</h3>", esc(t.f_colors)));
    let colors = card_colors(&doc.insight.theme, v.style.as_ref());
    let style = v.style.clone().unwrap_or_default();
    color_row(&mut out, "bg", t.f_card, &contrast::hex(colors.card), style.bg.is_some(), t.f_inherit, off);
    color_row(&mut out, "ink", t.f_text, &contrast::hex(colors.ink), style.ink.is_some(), t.f_inherit, off);
    contrast_line(&mut out, colors.ratio, t);
    out.push_str("</div>");
    out
}

/// The field wells (T53): one per slot `v`'s kind draws, a drop target holding its field as a chip.
fn wells(out: &mut String, v: &Visual, fields: &[QueryField], t: &Texts, off: &str) {
    out.push_str(&format!("<h4>{}</h4><div class=\"wells\">", esc(t.wells)));
    let draggable = if off.is_empty() { "true" } else { "false" };
    for &slot in slots_of(v.kind) {
        let required = Slot::required(v.kind).contains(&slot);
        let held = slot.get(v);
        let label = slot_label(v.kind, slot, t);
        out.push_str(&format!(
            "<div class=\"well{}\" data-well=\"{}\"><span class=\"well-label\">{}{}</span>",
            if required && held.is_none() { " needs" } else { "" },
            slot.key(),
            esc(label),
            if required { " <span class=\"req\" aria-hidden=\"true\">*</span>" } else { "" }
        ));
        match held {
            Some(name) => {
                let field = fields.iter().find(|f| f.name == name);
                let shown = field.map_or(name, |f| f.label.as_str());
                let kind = if field.is_some_and(QueryField::is_measure) { "measure" } else { "dim" };
                out.push_str(&format!(
                    "<span class=\"chip {kind}\" draggable=\"{draggable}\" data-field=\"{}\" data-kind=\"{kind}\" data-from=\"{}\"><span class=\"chip-name\">{}</span>",
                    esc(name),
                    slot.key(),
                    esc(shown)
                ));
                // A counted dimension has one way to be added up: said, not picked.
                if field.is_some_and(|f| !f.is_measure()) && slot.aggregation(v, fields).is_some() {
                    out.push_str(&format!("<span class=\"agg-fixed\">{}</span>", esc(t.agg_count)));
                } else if let Some(agg) = slot.aggregation(v, fields) {
                    let aria = t.agg_of.replacen("{}", shown, 1);
                    out.push_str(&format!("<select class=\"agg\" data-change=\"agg\" data-slot=\"{}\" aria-label=\"{}\" title=\"{1}\"{off}>", slot.key(), esc(&aria)));
                    for a in AGGREGATIONS {
                        out.push_str(&format!("<option value=\"{}\"{}>{}</option>", agg_key(a), if a == agg { " selected" } else { "" }, esc(agg_label(a, t))));
                    }
                    out.push_str("</select>");
                }
                // A required well is changed by dropping another field on it, never left empty.
                if !required {
                    let remove = t.remove_from.replacen("{}", label, 1);
                    out.push_str(&format!(
                        "<button type=\"button\" class=\"chip-x\" data-change=\"slot\" data-slot=\"{}\" data-value=\"\" title=\"{}\" aria-label=\"{1}\"{off}>{}</button>",
                        slot.key(),
                        esc(&remove),
                        icons::icon("close")
                    ));
                }
                out.push_str("</span>");
            }
            None => out.push_str(&format!("<span class=\"well-empty\">{}</span>", esc(t.drop_field))),
        }
        out.push_str("</div>");
        if required && held.is_none() {
            out.push_str(&format!("<p class=\"needs\">{}</p>", esc(&t.rb_needs.replace("{slot}", label))));
        }
    }
    out.push_str("</div>");
}

/// The dataset's fields, by dimension and measure: each a chip to click or drag into a well. A field the visual
/// shows already is marked.
fn field_list(out: &mut String, v: &Visual, fields: &[QueryField], t: &Texts, off: &str) {
    out.push_str(&format!("<h4>{}</h4><p class=\"hint\">{}</p><div class=\"field-list\">", esc(t.ds_fields), esc(t.fields_hint)));
    let draggable = if off.is_empty() { "true" } else { "false" };
    for (title, measures) in [(t.dims, false), (t.measures, true)] {
        let group: Vec<&QueryField> = fields.iter().filter(|f| f.is_measure() == measures).collect();
        if group.is_empty() {
            continue;
        }
        let kind = if measures { "measure" } else { "dim" };
        out.push_str(&format!("<div class=\"fl-group\"><h5>{}</h5>", esc(title)));
        for f in group {
            let used = Slot::ALL.iter().any(|s| s.get(v) == Some(f.name.as_str()));
            out.push_str(&format!(
                "<button type=\"button\" class=\"fchip {kind}{}\" draggable=\"{draggable}\" data-change=\"add\" data-value=\"{}\" data-field=\"{1}\" data-kind=\"{kind}\" title=\"{}.{}\"{off}>{}</button>",
                if used { " used" } else { "" },
                esc(&f.name),
                esc(&f.table),
                esc(&f.column),
                esc(&f.label)
            ));
        }
        out.push_str("</div>");
    }
    out.push_str("</div>");
}

/// What a change does: the patch, and what to tell the developer.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub patch: Value,
    pub message: String,
}

fn color_value(value: &str) -> Result<Option<Color>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    Color::parse(value).map(Some).ok_or_else(|| format!("{value} is not a color (#rrggbb)"))
}

/// Applies `what` = `value` to visual `visual`, or to the theme when no visual is given. `slot` is the well a field
/// goes to, or whose aggregation changes; `from` the well a dragged chip leaves (T53).
///
/// - `slot`: puts field `value` in well `slot` (`""` empties it).
/// - `add`: puts field `value` in the first free well that takes it, else in the first that does.
/// - `move`: puts field `value` in well `slot` and empties well `from`; a measure keeps its aggregation.
/// - `agg`: how well `slot` adds its field up (`sum`, `avg`, `min`, `max`, `count`).
pub fn change(doc: &Doc, visual: Option<&str>, what: &str, value: &str, slot: Option<&str>, from: Option<&str>, t: &Texts) -> Result<Changed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let Some(id) = visual else { return change_theme(doc, what, value, t) };
    let (pi, vi) = locate(doc, id).ok_or_else(|| format!("the insight has no visual {id}"))?;
    let mut insight = doc.insight.clone();
    let mut v = insight.pages[pi].visuals[vi].clone();
    let catalog = doc.catalog()?;
    let mut notes: Vec<String> = Vec::new();
    let mut rebind_to = |insight: &mut cobolt_insight::model::insight::Insight, v: &mut Visual, qid: String| -> Result<Vec<QueryField>, String> {
        let q = insight.queries.iter().find(|q| q.id == qid).ok_or_else(|| format!("the insight has no query {qid}"))?;
        let fields = doc.fields(q, &catalog)?;
        let label = |name: &str| fields.iter().find(|f| f.name == name).map_or(name.to_string(), |f| f.label.clone());
        let rb = rebind(v, &qid, &fields);
        for (s, _, now) in &rb.filled {
            notes.push(t.rb_filled.replace("{slot}", slot_label(v.kind, *s, t)).replace("{field}", &label(now)));
        }
        for (s, gone) in &rb.cleared {
            notes.push(t.rb_cleared.replace("{slot}", slot_label(v.kind, *s, t)).replace("{field}", gone));
        }
        Ok(fields)
    };
    let fields: Vec<QueryField> = match what {
        "source" => {
            let source = doc.sources.iter().find(|s| s.name == value).ok_or_else(|| format!("the project has no data source {value}"))?;
            let qid = default_query(&mut insight, source);
            rebind_to(&mut insight, &mut v, qid)?
        }
        "query" => rebind_to(&mut insight, &mut v, value.to_string())?,
        "slot" | "move" => {
            let slot = slot.and_then(slot_named).ok_or("\"slot\": one of dim, dim2, measure, measure2, measure3")?;
            let fields = fields_of(doc, &v.query)?;
            if value.is_empty() {
                set_slot(&mut v, slot, None);
            } else {
                let f = field_named(&fields, value)?;
                let carried = match from.and_then(slot_named) {
                    Some(left) if what == "move" && left != slot => {
                        let agg = v.agg.remove(left.key());
                        set_slot(&mut v, left, None);
                        agg
                    }
                    _ => None,
                };
                place(&mut v, slot, f, carried);
                notes.push(t.rb_filled.replace("{slot}", slot_label(v.kind, slot, t)).replace("{field}", &f.label));
            }
            fields
        }
        "add" => {
            let fields = fields_of(doc, &v.query)?;
            let f = field_named(&fields, value)?;
            let wells = slots_of(v.kind);
            // A measure goes to a value well first, a dimension to an axis well (a KPI has none: there it is counted).
            // A free well first, else the first of its kind.
            let order: Vec<Slot> = wells.iter().copied().filter(|s| s.wants_measure() == f.is_measure()).chain(wells.iter().copied().filter(|s| s.wants_measure() != f.is_measure())).collect();
            let Some(&slot) = order.iter().find(|s| s.get(&v).is_none()).or(order.first()) else {
                return Err(format!("{} draws no field", kind_label(v.kind, t)));
            };
            place(&mut v, slot, f, None);
            notes.push(t.rb_filled.replace("{slot}", slot_label(v.kind, slot, t)).replace("{field}", &f.label));
            fields
        }
        "agg" => {
            let slot = slot.and_then(slot_named).filter(|s| s.wants_measure()).ok_or("\"slot\": one of measure, measure2, measure3")?;
            let agg = agg_named(value).ok_or_else(|| format!("{value} is not an aggregation (sum, avg, min, max, count)"))?;
            let fields = fields_of(doc, &v.query)?;
            let name = slot.get(&v).ok_or_else(|| t.rb_needs.replace("{slot}", slot_label(v.kind, slot, t)))?.to_string();
            let held = field_named(&fields, &name)?;
            let label = held.label.clone();
            if added_up(held.kind, Some(agg)) != Some(agg) {
                return Err(t.only_count.replace("{field}", &label));
            }
            set_aggregation(&mut v, slot, agg, &fields);
            notes.push(t.agg_changed.replace("{slot}", slot_label(v.kind, slot, t)).replace("{agg}", agg_label(agg, t)).replace("{field}", &label));
            fields
        }
        "title" => {
            let title = value.trim();
            v.title_auto = title.is_empty();
            v.title = title.to_string();
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "title_auto" => {
            v.title_auto = value == "true";
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "view" | "turn" | "tilt" if v.kind == VisualKind::Bar3d => {
            let degrees = |s: &str| s.trim().parse::<f64>().ok().filter(|d| d.is_finite()).ok_or_else(|| format!("{s} is not an angle in degrees"));
            let now = v.seen_from();
            let view = match what {
                "turn" => Some(View3d { turn: degrees(value)?, ..now }),
                "tilt" => Some(View3d { tilt: degrees(value)?, ..now }),
                _ if value.is_empty() => None,
                _ => {
                    let (turn, tilt) = value.split_once(' ').ok_or("\"view\": how far it is turned and tilted, as \"-35 28\"")?;
                    Some(View3d { turn: degrees(turn)?, tilt: degrees(tilt)? })
                }
            };
            v.view = view.map(|a| View3d { turn: a.turn.round(), tilt: a.tilt.round() }.kept());
            notes.push(if v.view.is_some() { t.view_set } else { t.view_unset }.replacen("{}", &v.title, 1));
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "bg" | "ink" => {
            let color = color_value(value)?;
            let mut style = v.style.clone().unwrap_or_default();
            if what == "bg" {
                style.bg = color;
            } else {
                style.ink = color;
            }
            v.style = (style != Style::default()).then_some(style);
            fields_of(doc, &v.query).unwrap_or_default()
        }
        other => return Err(format!("the Format pane changes no {other}")),
    };
    tidy_aggregations(&mut v, &fields);
    // A slot added up its own way is named so in the page's legends, headers and references, in the Studio's
    // language, as the title is: a template the player fills with the field's label (T53's leftover).
    v.captions = v.agg.iter().map(|(key, &agg)| (key.clone(), t.title_agg.replace("{agg}", agg_label(agg, t)).replace("{m}", "{}"))).collect();
    if v.title_auto {
        v.title = auto_title(&v, &fields, t);
    }
    for &s in Slot::required(v.kind) {
        if s.get(&v).is_none() {
            notes.push(t.rb_needs.replace("{slot}", slot_label(v.kind, s, t)));
        }
    }

    let mut patch = Vec::new();
    if insight.queries.len() > doc.insight.queries.len() {
        let added = insight.queries.last().cloned().ok_or("no query added")?;
        if doc.insight.queries.is_empty() {
            patch.push(json!({"op": "add", "path": "/queries", "value": [added]}));
        } else {
            patch.push(json!({"op": "add", "path": "/queries/-", "value": added}));
        }
    }
    let at = format!("/pages/{pi}/visuals/{vi}");
    patch.push(json!({"op": "test", "path": format!("{at}/id"), "value": v.id}));
    patch.push(json!({"op": "replace", "path": at, "value": serde_json::to_value(&v).map_err(|e| e.to_string())?}));
    let message = if notes.is_empty() { t.f_changed.replacen("{}", &v.title, 1) } else { notes.join(" ") };
    Ok(Changed { patch: Value::Array(patch), message })
}

fn field_named<'f>(fields: &'f [QueryField], name: &str) -> Result<&'f QueryField, String> {
    fields.iter().find(|f| f.name == name).ok_or_else(|| {
        let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
        format!("{name} is not a field of this dataset (fields: {})", names.join(", "))
    })
}

fn change_theme(doc: &Doc, what: &str, value: &str, t: &Texts) -> Result<Changed, String> {
    if what == "notes" {
        return Ok(Changed { patch: json!([{"op": "add", "path": "/notes", "value": value == "true"}]), message: t.f_changed.replacen("{}", t.f_readers, 1) });
    }
    let mut theme: Theme = doc.insight.theme.clone();
    let color = color_value(value)?;
    match what {
        "canvas" => theme.canvas.color = color,
        "card" => theme.card = color,
        "ink" => theme.ink = color,
        other => return Err(format!("the theme has no {other} to change here")),
    }
    let value = serde_json::to_value(&theme).map_err(|e| e.to_string())?;
    Ok(Changed { patch: json!([{"op": "add", "path": "/theme", "value": value}]), message: t.f_changed.replacen("{}", t.theme, 1) })
}
