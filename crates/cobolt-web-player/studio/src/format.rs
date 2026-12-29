// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What a visual shows and how it is set** (spec 117 §4.2, §4.4, T36, T53): the Field wells card, the settings under
//! the Visuals card's tiles, the insight's own colors in the Page panel, and every change they make.
//!
//! The three cards of the Design step work on one [`Target`]: the visual selected on the page, or, with none selected,
//! the new visual being put together, whose fields are chosen before its kind. There are two wells, the dimensions
//! chosen and the measures chosen, each in order: the first dimension is the axis, the second the series, and so on for
//! the kind ([`slot_label`]). A chip whose place the kind does not draw stays and says so, so another kind can use it. A
//! measure's chip says how it is added up; a dimension put among the measures is counted (T54).
//!
//! Every change of a placed visual is one JSON Patch for the draft (T33): the visual replaced whole after a test of its
//! id, the theme added whole, and a new default query added when a source is picked whose query the insight has not. A
//! change of the new visual only changes the page's copy of it, which the draft gets with its kind.

use cobolt_insight::contrast::{self, card_colors, AA, AAA};
use cobolt_insight::fields::{added_up, default_query, rebind, set_aggregation, tidy_aggregations, QueryField, Slot};
use cobolt_insight::model::insight::{Calculation, Color, Theme, Visual, VisualKind};
use cobolt_insight::model::semantic::Aggregation;
use cobolt_insight::model::View3d;
use cobolt_insight::narrative::{asked, is_starting, starting, text_of, LONGEST};
use serde_json::{json, Value};

use crate::design_texts::word;
use crate::doc::Doc;
use crate::esc;
use crate::icons;
use crate::texts::Texts;
use crate::visuals::{auto_title, best, count_words, counts_words, kind_label, missing};

/// What people see for `slot` of a visual of `kind`: its role, said as what it does there.
pub fn slot_label(kind: VisualKind, slot: Slot, t: &Texts) -> &'static str {
    match (kind, slot) {
        (VisualKind::Heatmap | VisualKind::Bar3d, Slot::Dim2) | (VisualKind::Pivot, Slot::Dim) => return t.slot_rows,
        (VisualKind::Pivot, Slot::Dim2) => return word(t.code, "across"),
        (VisualKind::Pivot, _) => return t.slot_value,
        (VisualKind::Scatter | VisualKind::Cloud, Slot::Dim2) => return t.slot_color,
        (VisualKind::Cloud, Slot::Dim) => return word(t.code, "words"),
        (VisualKind::Cloud, Slot::Measure) => return t.slot_size,
        (VisualKind::Map, Slot::Dim) => return word(t.code, "place"),
        (VisualKind::Map, Slot::Measure) => return word(t.code, "shade"),
        (VisualKind::Narrative, Slot::Dim) => return word(t.code, "by_slot"),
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

/// What the Studio calls a calculation; none is a value as it is.
fn calc_label(calc: Option<Calculation>, t: &Texts) -> &'static str {
    word(
        t.code,
        match calc {
            None => "calc_none",
            Some(Calculation::Running) => "calc_running",
            Some(Calculation::Share) => "calc_share",
            Some(Calculation::Change) => "calc_change",
            Some(Calculation::Growth) => "calc_growth",
        },
    )
}

/// The field `label` in place `slot` said as `v` shows it, in the Studio's language: *Average of Revenue*, *Running total
/// of Revenue*.
pub fn said_as(v: &Visual, slot: Slot, label: &str, t: &Texts) -> String {
    let added = v.agg.get(slot.key()).map_or_else(|| label.to_string(), |&agg| t.title_agg.replace("{agg}", agg_label(agg, t)).replace("{m}", label));
    let Some(calc) = slot.calculation(v) else { return added };
    let key = match calc {
        Calculation::Running => "said_running",
        Calculation::Share => "said_share",
        Calculation::Change => "said_change",
        Calculation::Growth => "said_growth",
    };
    word(t.code, key).replacen("{}", &added, 1)
}

/// The aggregation an option's value names: the insight file's own word (`avg`), which is its SQL function's.
fn agg_named(key: &str) -> Option<Aggregation> {
    AGGREGATIONS.into_iter().find(|a| a.sql().eq_ignore_ascii_case(key))
}

fn agg_key(agg: Aggregation) -> String {
    agg.sql().to_ascii_lowercase()
}

// ── the wells ───────────────────────────────────────────────────────────────

/// The places of each well, in order.
const DIMS: [Slot; 2] = [Slot::Dim, Slot::Dim2];
const MEASURES: [Slot; 3] = [Slot::Measure, Slot::Measure2, Slot::Measure3];

fn well_of(measures: bool) -> &'static [Slot] {
    if measures {
        &MEASURES
    } else {
        &DIMS
    }
}

/// The fields of a well in order, each with what the visual chose for it.
type Held = Vec<(String, How)>;

/// How a visual adds a field up and what it shows of the totals, where it chose.
#[derive(Clone, Copy, Default)]
struct How {
    agg: Option<Aggregation>,
    calc: Option<Calculation>,
}

fn held(v: &Visual, well: &[Slot]) -> Held {
    well.iter().filter_map(|s| Some((s.get(v)?.to_string(), How { agg: v.agg.get(s.key()).copied(), calc: v.calc.get(s.key()).copied() }))).collect()
}

/// How many dimensions and measures `v` has chosen.
pub fn counts(v: &Visual) -> (usize, usize) {
    (held(v, &DIMS).len(), held(v, &MEASURES).len())
}

/// Puts `list` in `well`, the first field in its first place, leaving no gap.
fn fill(v: &mut Visual, well: &[Slot], list: &Held) {
    for (i, slot) in well.iter().enumerate() {
        v.agg.remove(slot.key());
        v.calc.remove(slot.key());
        slot.set(v, list.get(i).map(|(name, _)| name.clone()));
        let how = list.get(i).map(|(_, how)| *how).unwrap_or_default();
        v.agg.extend(how.agg.map(|agg| (slot.key().to_string(), agg)));
        v.calc.extend(how.calc.map(|calc| (slot.key().to_string(), calc)));
    }
}

/// Closes the gaps a file written by hand may leave in the wells, so the first field is in the first place.
fn pack(v: &mut Visual) {
    for well in [well_of(false), well_of(true)] {
        let list = held(v, well);
        fill(v, well, &list);
    }
}

/// Puts `f` last in its well: among the measures it is added up by `carried` (the choices of the chip dragged), else by
/// its own; a dimension there is counted, the one way it can be added up (T54).
fn put(v: &mut Visual, measures: bool, f: &QueryField, carried: How, t: &Texts) -> Result<(), String> {
    let well = well_of(measures);
    let mut list = held(v, well);
    if list.iter().any(|(name, _)| *name == f.name) {
        return Ok(());
    }
    if list.len() == well.len() {
        return Err(word(t.code, if measures { "full_measures" } else { "full_dims" }).replacen("{}", &well.len().to_string(), 1));
    }
    let how = match (measures, f.is_measure()) {
        (true, false) => How { agg: Some(Aggregation::Count), ..carried },
        (true, true) => carried,
        (false, _) => How::default(),
    };
    list.push((f.name.clone(), how));
    fill(v, well, &list);
    Ok(())
}

/// The place of a level to drill down to that `key` names, as `drill:0`.
fn level_at(key: Option<&str>) -> Option<usize> {
    key?.strip_prefix("drill:")?.parse().ok()
}

/// Makes `f` the last level `v` drills down to. It needs an axis to come from, and shows a field the visual does not.
fn level(v: &mut Visual, f: &QueryField, t: &Texts) -> Result<(), String> {
    if f.is_measure() {
        return Err(word(t.code, "only_measures").replacen("{}", &f.label, 1));
    }
    if v.dim.is_none() {
        return Err(word(t.code, "level_first").to_string());
    }
    if [&v.dim, &v.dim2].into_iter().flatten().chain(&v.drill).any(|n| *n == f.name) {
        return Err(word(t.code, "level_twice").replacen("{}", &f.label, 1));
    }
    v.drill.push(f.name.clone());
    Ok(())
}

/// Where a changed field now is, as the kind draws it: "Axis now shows Month."
fn said(v: &Visual, kind: Option<VisualKind>, f: &QueryField, t: &Texts) -> String {
    let drawn = kind.and_then(|k| Slot::drawn(k).iter().find(|s| s.get(v) == Some(f.name.as_str())).map(|s| slot_label(k, *s, t)));
    match drawn {
        Some(slot) => t.rb_filled.replace("{slot}", slot).replace("{field}", &f.label),
        None => word(t.code, "chosen").replacen("{}", &f.label, 1),
    }
}

/// One change of the wells of `v`; `kind` is its kind once it is on the page. None: `what` is no change of the wells.
///
/// - `toggle`: chooses field `value`, or takes it out when it is chosen.
/// - `drop`: puts field `value` last in well `slot` (`dims` or `measures`), taking the chip out of its place `from`.
/// - `remove`, `up`: takes the field in place `slot` out, or moves it one place up.
/// - `agg`: how the field in place `slot` is added up (`sum`, `avg`, `min`, `max`, `count`).
/// - `drill`: adds field `value` as the last level to drill down to. `drop` puts one there with the well `drill`, and
///   `remove` and `up` take the level in place `drill:0`, `drill:1`…
/// - `calc`: what is shown of its totals (`running`, `share`, `change`, `growth`; empty for the totals).
fn change_wells(v: &mut Visual, kind: Option<VisualKind>, fields: &[QueryField], what: &str, value: &str, slot: Option<&str>, from: Option<&str>, t: &Texts) -> Result<Option<Vec<String>>, String> {
    let place = |key: Option<&str>| key.and_then(Slot::from_key).ok_or("\"slot\": one of dim, dim2, measure, measure2, measure3");
    let label = |name: &str| fields.iter().find(|f| f.name == name).map_or(name.to_string(), |f| f.label.clone());
    // The place's position in its well, whose earlier places may be empty in a file written by hand.
    let at = |v: &Visual, s: Slot| well_of(s.wants_measure()).iter().take_while(|p| **p != s).filter(|p| p.get(v).is_some()).count();
    let mut notes = Vec::new();
    match what {
        "toggle" => {
            let f = field_named(fields, value)?;
            if let Some(i) = v.drill.iter().position(|n| n == value) {
                v.drill.remove(i);
                notes.push(word(t.code, "removed").replacen("{}", &f.label, 1));
            } else if Slot::ALL.iter().any(|s| s.get(v) == Some(value)) {
                for well in [well_of(false), well_of(true)] {
                    let mut list = held(v, well);
                    list.retain(|(name, _)| name != value);
                    fill(v, well, &list);
                }
                notes.push(word(t.code, "removed").replacen("{}", &f.label, 1));
            } else {
                put(v, f.is_measure(), f, How::default(), t)?;
                notes.push(said(v, kind, f, t));
            }
        }
        "drill" => {
            let f = field_named(fields, value)?;
            level(v, f, t)?;
            notes.push(word(t.code, "level").replace("{a}", &f.label).replace("{b}", &(v.drill.len() + 1).to_string()));
        }
        "remove" | "up" if level_at(slot).is_some() => {
            let i = level_at(slot).filter(|i| *i < v.drill.len()).ok_or("\"slot\": one of the levels to drill down to")?;
            if what == "up" {
                v.drill.swap(i.max(1) - 1, i);
                notes.push(word(t.code, "level").replace("{a}", &label(&v.drill[i.max(1) - 1])).replace("{b}", &(i.max(1) + 1).to_string()));
            } else {
                notes.push(word(t.code, "removed").replacen("{}", &label(&v.drill.remove(i)), 1));
            }
        }
        "drop" => {
            let measures = match slot {
                Some("dims" | "drill") => false,
                Some("measures") => true,
                _ => return Err("\"slot\": dims, drill or measures".into()),
            };
            let f = field_named(fields, value)?;
            if f.is_measure() && !measures {
                return Err(word(t.code, "only_measures").replacen("{}", &f.label, 1));
            }
            let mut carried = How::default();
            let mut next = v.clone();
            if let Some(left) = from.and_then(Slot::from_key) {
                let well = well_of(left.wants_measure());
                let mut list = held(&next, well);
                let i = at(&next, left);
                if i < list.len() {
                    carried = list.remove(i).1;
                }
                fill(&mut next, well, &list);
            }
            if level_at(from).is_some() {
                next.drill.retain(|n| *n != f.name);
            }
            if slot == Some("drill") {
                level(&mut next, f, t)?;
                notes.push(word(t.code, "level").replace("{a}", &f.label).replace("{b}", &(next.drill.len() + 1).to_string()));
                *v = next;
                return Ok(Some(notes));
            }
            put(&mut next, measures, f, carried, t)?;
            *v = next;
            notes.push(said(v, kind, f, t));
        }
        "remove" | "up" => {
            let s = place(slot)?;
            let well = well_of(s.wants_measure());
            let mut list = held(v, well);
            let i = at(v, s);
            let name = list.get(i).filter(|_| s.get(v).is_some()).map(|(n, _)| label(n)).ok_or_else(|| t.rb_needs.replace("{slot}", s.key()))?;
            if what == "remove" {
                list.remove(i);
                fill(v, well, &list);
                notes.push(word(t.code, "removed").replacen("{}", &name, 1));
            } else if i > 0 {
                list.swap(i - 1, i);
                fill(v, well, &list);
                notes.extend(fields.iter().find(|f| f.name == list[i - 1].0).map(|f| said(v, kind, f, t)));
            }
        }
        "agg" => {
            let s = place(slot).ok().filter(|s| s.wants_measure()).ok_or("\"slot\": one of measure, measure2, measure3")?;
            let agg = agg_named(value).ok_or_else(|| format!("{value} is not an aggregation (sum, avg, min, max, count)"))?;
            let shown = slot_label(kind.unwrap_or(VisualKind::Table), s, t);
            let name = s.get(v).ok_or_else(|| t.rb_needs.replace("{slot}", shown))?.to_string();
            let f = field_named(fields, &name)?;
            if added_up(f.kind, Some(agg)) != Some(agg) {
                return Err(t.only_count.replace("{field}", &f.label));
            }
            set_aggregation(v, s, agg, fields);
            notes.push(t.agg_changed.replace("{slot}", shown).replace("{agg}", agg_label(agg, t)).replace("{field}", &f.label));
        }
        "calc" => {
            let s = place(slot).ok().filter(|s| s.wants_measure()).ok_or("\"slot\": one of measure, measure2, measure3")?;
            let k = kind.unwrap_or(VisualKind::Table);
            let shown = slot_label(k, s, t);
            let name = label(s.get(v).ok_or_else(|| t.rb_needs.replace("{slot}", shown))?);
            if value.is_empty() {
                v.calc.remove(s.key());
                notes.push(word(t.code, "calc_off").replace("{a}", shown).replace("{b}", &name));
            } else {
                let calc = Calculation::offered(k).iter().copied().find(|c| c.key() == value).ok_or_else(|| format!("{value} is not a calculation of this visual"))?;
                v.calc.insert(s.key().to_string(), calc);
                notes.push(word(t.code, "calc_set").replace("{a}", shown).replace("{b}", &said_as(v, s, &name, t)));
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(notes))
}

/// What the cards work on: a visual of the page, or the new one being put together.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// The new one's kind is not chosen yet: it is written as a table, which draws every place.
    pub visual: Visual,
    /// It is on the page.
    pub placed: bool,
}

impl Target {
    pub fn kind(&self) -> Option<VisualKind> {
        self.placed.then_some(self.visual.kind)
    }

    /// Whether field `name` is chosen.
    pub fn holds(&self, name: &str) -> bool {
        Slot::ALL.iter().any(|s| s.get(&self.visual) == Some(name)) || self.visual.drill.iter().any(|n| n == name)
    }
}

/// Visual `id`, else the new visual: `draft`, the page's copy of it, while it reads the query `query` (the first one
/// when none is chosen), else one with no field yet. None: the insight uses no query.
pub fn target(doc: &Doc, id: Option<&str>, draft: Option<&Value>, query: Option<&str>) -> Option<Target> {
    if let Some((pi, vi)) = id.and_then(|id| locate(doc, id)) {
        return Some(Target { visual: doc.insight.pages[pi].visuals[vi].clone(), placed: true });
    }
    let queries = &doc.insight.queries;
    let q = query.and_then(|id| queries.iter().find(|q| q.id == id)).or_else(|| queries.first())?;
    let kept = draft.and_then(|d| serde_json::from_value::<Visual>(d.clone()).ok()).filter(|v| v.query == q.id);
    let new = || serde_json::from_value(json!({"id": "new", "type": "table", "query": q.id, "title": "", "layout": {}})).ok();
    Some(Target { visual: kept.or_else(new)?, placed: false })
}

/// A change of the new visual's wells: what it is now, and what to say.
pub fn change_new(doc: &Doc, now: Target, what: &str, value: &str, slot: Option<&str>, from: Option<&str>, t: &Texts) -> Result<(Visual, String), String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let mut v = now.visual;
    let fields = fields_of(doc, &v.query)?;
    let notes = change_wells(&mut v, None, &fields, what, value, slot, from, t)?.ok_or_else(|| format!("a new visual has no {what} to change"))?;
    tidy_aggregations(&mut v, &fields);
    Ok((v, notes.join(" ")))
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

/// The insight's own colors and what its readers may do, for the Page panel.
pub fn theme_pane(doc: &Doc, t: &Texts) -> String {
    let off = disabled(doc);
    let theme = &doc.insight.theme;
    let colors = card_colors(theme, None);
    let mut out = format!("<div class=\"fmt\" data-theme=\"1\"><h3>{}</h3>", esc(t.f_colors));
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
    out.push_str(&format!(
        "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"ask\"{}{off}> {}</label></div><p class=\"muted hint\">{}</p>",
        if doc.insight.ask { " checked" } else { "" },
        esc(t.f_ask),
        esc(t.f_ask_hint)
    ));
    out.push_str(&format!(
        "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"change_theme\"{}{off}> {}</label></div><p class=\"muted hint\">{}</p>",
        if doc.insight.change_theme { " checked" } else { "" },
        esc(t.f_themes),
        esc(t.f_themes_hint)
    ));
    let listed = cobolt_insight::export::Format::listed(&doc.insight.export);
    let format = |f: &str| format!("<label class=\"check\"><input type=\"checkbox\" data-change=\"export-{f}\"{}{off}> {f}</label>", if listed.contains(&f) { " checked" } else { "" });
    out.push_str(&format!(
        "<p class=\"muted hint\">{}</p><div class=\"row\">{}</div><p class=\"muted hint\">{}</p>",
        esc(t.f_export),
        cobolt_insight::export::Format::NAMES.map(format).concat(),
        esc(t.f_export_hint)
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

/// The settings of the visual selected, under the Visuals card's tiles: its title, a 3D chart's angle, and the query it
/// reads (with its data source on a model).
pub fn settings(doc: &Doc, v: &Visual, t: &Texts) -> String {
    let off = disabled(doc);
    let mut out = format!("<div class=\"fmt\" data-visual=\"{}\"><h3>{}</h3>", esc(&v.id), esc(t.format));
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
    // An insight on no model reads its queries only (spec 124 R15): no data source to choose.
    if doc.insight.model.is_some() {
        let query = doc.insight.queries.iter().find(|q| q.id == v.query);
        out.push_str(&format!("<div class=\"row\"><label>{0} <select data-change=\"source\" aria-label=\"{0}\"{off}>", esc(t.f_source)));
        for s in &doc.sources {
            let current = query.is_some_and(|q| q.source.eq_ignore_ascii_case(&s.table.name));
            out.push_str(&format!("<option value=\"{}\"{}>{} · {}</option>", esc(&s.name), if current { " selected" } else { "" }, esc(&s.table.name), esc(&s.name)));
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
    if v.kind == VisualKind::Bar3d {
        view_rows(&mut out, v, t, off);
    }
    if v.kind == VisualKind::Cloud {
        out.push_str(&format!(
            "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"split\"{}{off}> {}</label></div><p class=\"muted hint\">{}</p>",
            if v.split { " checked" } else { "" },
            esc(word(t.code, "split")),
            esc(word(t.code, "split_hint"))
        ));
    }
    if v.kind == VisualKind::Pivot {
        out.push_str(&format!(
            "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-change=\"totals\"{}{off}> {}</label></div>",
            if v.totals { " checked" } else { "" },
            esc(word(t.code, "show_totals"))
        ));
    }
    if v.kind == VisualKind::Map {
        map_rows(&mut out, doc, v, t, off);
    }
    if v.kind == VisualKind::Narrative {
        text_rows(&mut out, doc, v, t, off);
    }
    out.push_str("</div>");
    out
}

/// The largest file a map is made from, in bytes: what the page reads without stopping for long.
const MAP_FILE: usize = 64 << 20;

/// The map a map visual draws: the world, a continent, one of the insight's own, or a country by its states; and a
/// button that makes one of the insight's own from a file.
fn map_rows(out: &mut String, doc: &Doc, v: &Visual, t: &Texts, off: &str) {
    use cobolt_insight::maps::{key_of, pack};
    let w = |k| esc(word(t.code, k));
    let now = key_of(v);
    let option = |key: &str, name: &str| format!("<option value=\"{}\"{}>{}</option>", esc(key), if key.eq_ignore_ascii_case(now) { " selected" } else { "" }, esc(name));
    out.push_str(&format!("<div class=\"row\"><label>{0} <select data-change=\"map\" aria-label=\"{0}\"{off}>", w("map")));
    if !doc.insight.maps.is_empty() {
        out.push_str(&format!("<optgroup label=\"{}\">{}</optgroup>", w("map_own"), doc.insight.maps.keys().map(|k| option(k, k)).collect::<String>()));
    }
    let mut countries: Vec<(&str, &str)> = Vec::new();
    for (key, name, _) in pack::list() {
        if key.starts_with(|c: char| c.is_ascii_uppercase()) {
            countries.push((name, key));
        } else {
            out.push_str(&option(key, word(t.code, key)));
        }
    }
    countries.sort();
    out.push_str(&format!("<optgroup label=\"{}\">", w("map_countries")));
    for (name, key) in countries {
        if key.contains('.') {
            let shown = word(t.code, "map_regions");
            out.push_str(&option(key, &shown.replacen("{}", name, 1)).replacen("<option", &format!("<option data-as=\"{}\"", esc(shown)), 1));
        } else {
            out.push_str(&option(key, name));
        }
    }
    out.push_str(&format!(
        "</optgroup></select></label></div><div class=\"row\"><label class=\"btn sm file\">{0}<input type=\"file\" accept=\".geojson,.json,application/geo+json\" data-map-file=\"{MAP_FILE}\" aria-label=\"{0}\"{off}></label></div><p class=\"muted hint\">{1}</p>",
        w("map_add"),
        w("map_hint")
    ));
}

/// A narrative's text, and what can be put in it: the query's fields, the parameters and the analysis.
fn text_rows(out: &mut String, doc: &Doc, v: &Visual, t: &Texts, off: &str) {
    let w = |k| esc(word(t.code, k));
    let mut put = |s: String| out.push_str(&s);
    put(format!(
        "<div class=\"row says\"><label>{0} <textarea rows=\"9\" maxlength=\"{LONGEST}\" data-change=\"text\" aria-label=\"{0}\"{off}>{1}</textarea></label></div><div class=\"row\"><select data-insert aria-label=\"{2}\"{off}><option value=\"\">{2}</option>",
        w("text"),
        esc(text_of(v)),
        w("insert")
    ));
    let trend = format!("trend:{}", word(t.code, "in_trend_words"));
    let measure = [("in_total", ""), ("in_highest", "highest"), ("in_share", "highest%"), ("in_lowest", "lowest"), ("in_average", "average"), ("in_change", "change%"), ("in_trend", trend.as_str())];
    let dimension = [("in_highest", "highest"), ("in_lowest", "lowest"), ("in_list", "list"), ("in_count", "count"), ("in_first", "first"), ("in_last", "last")];
    for f in fields_of(doc, &v.query).unwrap_or_default() {
        let ways: &[(&'static str, &str)] = if f.is_measure() { &measure } else { &dimension };
        put(format!("<optgroup label=\"{}\">", esc(&f.label)));
        for (k, how) in ways {
            let token = if how.is_empty() { format!("[{}]", f.name) } else { format!("[{}:{how}]", f.name) };
            put(format!("<option value=\"{}\">{}</option>", esc(&token), w(k).replacen("{}", &esc(&f.label), 1)));
        }
        put("</optgroup>".into());
    }
    put(format!("<optgroup label=\"{}\">", w("in_params")));
    for (k, name) in [("in_date", "current_date"), ("in_time", "time"), ("in_weekday", "weekday"), ("in_month", "current_month"), ("in_year", "current_year"), ("in_insight", "insight"), ("in_page", "page"), ("in_filters", "filters")] {
        put(format!("<option value=\"[param:{name}]\">{}</option>", w(k)));
    }
    put(format!("</optgroup><option value=\"[analysis]\">{}</option></select></div><p class=\"muted hint\">{}</p>", w("in_analysis"), w("text_hint")));
}

/// The Field wells card: the dimensions and the measures chosen, each a chip that says what the visual does with it.
pub fn wells(doc: &Doc, target: Option<&Target>, t: &Texts) -> String {
    let w = |k| esc(word(t.code, k));
    let Some(target) = target else {
        return format!("<p class=\"muted hint\">{}</p>", esc(crate::steps::StepTexts::of(t.code).needs_query));
    };
    let v = &target.visual;
    let off = disabled(doc);
    let mut out = match target.placed {
        true => format!("<div class=\"fmt\" data-visual=\"{}\">", esc(&v.id)),
        false => "<div class=\"fmt\" data-new=\"1\">".to_string(),
    };
    let fields = match fields_of(doc, &v.query) {
        Ok(f) => f,
        Err(why) => {
            let name = doc.insight.queries.iter().find(|q| q.id == v.query).map_or(v.query.as_str(), |q| q.name.as_str());
            return format!("{out}<p class=\"needs\">{}</p></div>", esc(&t.query_broken.replacen("{}", name, 1).replacen("{}", &why, 1)));
        }
    };
    for (measures, id, title, empty) in [(false, "dims", "sel_dims", "empty_dims"), (true, "measures", "sel_measures", "empty_measures")] {
        out.push_str(&format!("<h3>{0}</h3><div class=\"well\" data-well=\"{id}\" role=\"group\" aria-label=\"{0}\">", w(title)));
        let places: Vec<Slot> = well_of(measures).iter().copied().filter(|s| s.get(v).is_some()).collect();
        for (i, slot) in places.iter().enumerate() {
            chip(&mut out, target, *slot, i > 0, &fields, t, off);
        }
        if places.is_empty() {
            out.push_str(&format!("<p class=\"well-empty\">{}</p>", w(empty)));
        }
        out.push_str("</div>");
        if !measures {
            levels_well(&mut out, target, &fields, t, off);
        }
    }
    if let Some(needs) = target.kind().and_then(|k| missing(k, v, t)) {
        out.push_str(&format!("<p class=\"needs\">{}: {}.</p>", esc(kind_label(v.kind, t)), esc(&needs)));
    }
    out.push_str("</div>");
    out
}

/// The levels a reader drills down to from the axis, or a pivot table shows under its rows: a chip each, and a list that adds
/// one. None for a visual with no axis, or whose marks are not values to pick.
fn levels_well(out: &mut String, target: &Target, fields: &[QueryField], t: &Texts, off: &str) {
    let v = &target.visual;
    let pivot = target.kind() == Some(VisualKind::Pivot);
    if v.dim.is_none() || !pivot && (v.split || target.kind().is_some_and(|k| !cobolt_insight::drill::offered(k))) {
        return;
    }
    let w = |k| esc(word(t.code, k));
    let (title, hint) = if pivot { ("rows_under", "rows_under_hint") } else { ("drill", "drill_hint") };
    out.push_str(&format!("<h3>{0}</h3><div class=\"well\" data-well=\"drill\" role=\"group\" aria-label=\"{0}\">", w(title)));
    for (i, name) in v.drill.iter().enumerate() {
        let shown = fields.iter().find(|f| f.name == *name).map_or(name.as_str(), |f| f.label.as_str());
        out.push_str(&format!(
            "<div class=\"chip dim\" draggable=\"{}\" data-field=\"{}\" data-kind=\"dim\" data-from=\"drill:{i}\"><div class=\"chip-row\"><span class=\"chip-name\">{}</span>",
            off.is_empty(),
            esc(name),
            esc(shown)
        ));
        for (what, icon, key) in [("up", "up", "move_up"), ("remove", "close", "remove")].into_iter().skip(usize::from(i == 0)) {
            out.push_str(&format!(
                "<button type=\"button\" class=\"chip-x\" data-change=\"{what}\" data-slot=\"drill:{i}\" data-value=\"\" title=\"{0}\" aria-label=\"{0}\"{off}>{1}</button>",
                esc(&word(t.code, key).replacen("{}", shown, 1)),
                icons::icon(icon)
            ));
        }
        out.push_str("</div></div>");
    }
    let left: Vec<&QueryField> = fields.iter().filter(|f| !f.is_measure() && !Slot::ALL.iter().any(|s| s.get(v) == Some(f.name.as_str())) && !v.drill.contains(&f.name)).collect();
    if !left.is_empty() {
        out.push_str(&format!("<select class=\"add-level\" data-change=\"drill\" aria-label=\"{0}\"{off}><option value=\"\" selected>{0}</option>", w("add_level")));
        for f in left {
            out.push_str(&format!("<option value=\"{}\">{}</option>", esc(&f.name), esc(&f.label)));
        }
        out.push_str("</select>");
    }
    out.push_str(&format!("</div><p class=\"muted hint\">{}</p>", w(hint)));
}

fn chip(out: &mut String, target: &Target, slot: Slot, up: bool, fields: &[QueryField], t: &Texts, off: &str) {
    let v = &target.visual;
    let name = slot.get(v).unwrap_or_default();
    let field = fields.iter().find(|f| f.name == name);
    let shown = field.map_or(name, |f| f.label.as_str());
    let kind = if field.is_some_and(QueryField::is_measure) { "measure" } else { "dim" };
    out.push_str(&format!(
        "<div class=\"chip {kind}\" draggable=\"{}\" data-field=\"{}\" data-kind=\"{kind}\" data-from=\"{}\"><div class=\"chip-row\"><span class=\"chip-name\">{}</span>",
        off.is_empty(),
        esc(name),
        slot.key(),
        esc(shown)
    ));
    let mut button = |what: &str, icon: &str, key: &'static str| {
        out.push_str(&format!(
            "<button type=\"button\" class=\"chip-x\" data-change=\"{what}\" data-slot=\"{}\" data-value=\"\" title=\"{1}\" aria-label=\"{1}\"{off}>{2}</button>",
            slot.key(),
            esc(&word(t.code, key).replacen("{}", shown, 1)),
            icons::icon(icon)
        ));
    };
    if up {
        button("up", "up", "move_up");
    }
    button("remove", "close", "remove");
    out.push_str("</div>");
    let role = target.kind().map(|k| if Slot::drawn(k).contains(&slot) { (slot_label(k, slot, t), "role") } else { (word(t.code, "unused"), "role no") });
    let agg = slot.aggregation(v, fields);
    if role.is_some() || agg.is_some() {
        out.push_str("<div class=\"chip-row\">");
        if let Some((role, class)) = role {
            out.push_str(&format!("<span class=\"{class}\">{}</span>", esc(role)));
        }
        // A counted dimension has one way to be added up: said, not picked.
        if field.is_some_and(|f| !f.is_measure()) && agg.is_some() {
            out.push_str(&format!("<span class=\"agg-fixed\">{}</span>", esc(t.agg_count)));
        } else if let Some(agg) = agg {
            let aria = esc(&t.agg_of.replacen("{}", shown, 1));
            out.push_str(&format!("<select class=\"agg\" data-change=\"agg\" data-slot=\"{}\" aria-label=\"{aria}\" title=\"{aria}\"{off}>", slot.key()));
            for a in AGGREGATIONS {
                out.push_str(&format!("<option value=\"{}\"{}>{}</option>", agg_key(a), if a == agg { " selected" } else { "" }, esc(agg_label(a, t))));
            }
            out.push_str("</select>");
        }
        out.push_str("</div>");
    }
    let calcs = target.kind().filter(|k| Slot::drawn(*k).contains(&slot) && slot.wants_measure() && v.dim.is_some()).map_or(&[][..], Calculation::offered);
    if !calcs.is_empty() {
        let now = slot.calculation(v);
        let aria = esc(&word(t.code, "calc_on").replacen("{}", shown, 1));
        out.push_str(&format!("<div class=\"chip-row\"><select class=\"calc\" data-change=\"calc\" data-slot=\"{}\" aria-label=\"{aria}\" title=\"{aria}\"{off}>", slot.key()));
        for c in std::iter::once(None).chain(calcs.iter().copied().map(Some)) {
            out.push_str(&format!("<option value=\"{}\"{}>{}</option>", c.map_or("", Calculation::key), if c == now { " selected" } else { "" }, esc(calc_label(c, t))));
        }
        out.push_str("</select></div>");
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

/// Keeps `v`'s aggregations to its fields, and names each value added up its own way so in the page's legends, headers
/// and references, in the Studio's language, as the title is: a template the player fills with the field's label (T53's
/// leftover).
pub fn finish(v: &mut Visual, fields: &[QueryField], t: &Texts) {
    count_words(v);
    tidy_aggregations(v, fields);
    // A text nobody wrote follows the wells, in the Studio's language.
    if v.kind == VisualKind::Narrative && v.text.as_deref().is_none_or(is_starting) {
        v.text = Some(starting(t.code, v.dim.is_some(), v.measure.is_some()).to_string()).filter(|s| !s.is_empty());
    }
    let own = |s: &Slot| v.agg.contains_key(s.key()) || s.calculation(v).is_some();
    v.captions = MEASURES.into_iter().filter(own).map(|s| (s.key().to_string(), said_as(v, s, "{}", t))).collect();
    let total = word(t.code, "total");
    if v.kind == VisualKind::Pivot && total != "Total" {
        v.captions.insert("total".into(), total.into());
    }
}

/// Applies `what` = `value` to visual `visual`, or to the theme when no visual is given. Beside the wells' changes
/// ([`change_wells`]): `kind` shows it as another kind, `query` and `source` make it read another query, keeping the
/// fields that one has too, and `title`, `title_auto`, `totals`, `text`, `map`, `map_file`, `view`, `turn` and `tilt` are its settings.
///
/// A kind left without a field it cannot draw without gives way to the one that suits what is left ([`best`]); with
/// nothing that suits, the visual stays and says what it needs.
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
    let mut new_map: Option<(String, Value)> = None;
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
        "kind" => {
            let kind = crate::visuals::kind_named(value).ok_or("\"value\": one of the visuals of the Visuals card")?;
            let fields = fields_of(doc, &v.query)?;
            if let Some(needs) = missing(kind, &v, t) {
                return Err(format!("{}: {needs}.", kind_label(kind, t)));
            }
            pack(&mut v);
            // A map starts without the names over it; another kind has its labels again.
            if (kind == VisualKind::Map) != (v.kind == VisualKind::Map) {
                v.labels = kind != VisualKind::Map;
            }
            v.kind = kind;
            notes.push(word(t.code, "now").replacen("{}", kind_label(kind, t), 1));
            fields
        }
        "toggle" | "drop" | "remove" | "up" | "agg" | "calc" | "drill" => {
            let fields = fields_of(doc, &v.query)?;
            let old = v.kind;
            // A count nobody chose makes room for a measure, and follows the words when they change.
            if counts_words(&v) && !(if what == "drop" { from } else { slot }).is_some_and(|s| s.starts_with("measure")) {
                v.measure = None;
                v.agg.remove(Slot::Measure.key());
                v.calc.remove(Slot::Measure.key());
            }
            notes.extend(change_wells(&mut v, Some(old), &fields, what, value, slot, from, t)?.unwrap_or_default());
            if missing(old, &v, t).is_some() {
                // What is left of a chart without its number waits for one: it is not made a cloud.
                if let Some(new) = best(&v, &fields).filter(|k| *k != VisualKind::Cloud) {
                    v.kind = new;
                    notes.push(word(t.code, "switched").replace("{old}", kind_label(old, t)).replace("{new}", kind_label(new, t)));
                }
            }
            fields
        }
        "title" => {
            let title = value.trim();
            v.title_auto = title.is_empty();
            v.title = title.to_string();
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "split" if v.kind == VisualKind::Cloud => {
            v.split = value == "true";
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "totals" if v.kind == VisualKind::Pivot => {
            v.totals = value == "true";
            fields_of(doc, &v.query).unwrap_or_default()
        }
        "map" if v.kind == VisualKind::Map => {
            use cobolt_insight::maps::pack;
            let known = if doc.insight.maps.contains_key(value) { Some(value) } else { pack::list().map(|m| m.0).find(|k| k.eq_ignore_ascii_case(value)) };
            v.map = Some(known.ok_or_else(|| format!("There is no map {value}."))?.to_string());
            fields_of(doc, &v.query).unwrap_or_default()
        }
        // `value` is `{"name", "text"}`, a file of GeoJSON: a map of the insight's own, by the file's name.
        "map_file" if v.kind == VisualKind::Map => {
            let file: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
            let text = |k: &str| file[k].as_str().unwrap_or_default();
            if file["large"] == true || text("text").len() > MAP_FILE {
                return Err(word(t.code, "map_large").to_string());
            }
            let name: String = text("name").trim().chars().filter(|c| !c.is_control()).take(60).collect();
            let name = Some(name).filter(|n| !n.is_empty()).unwrap_or_else(|| word(t.code, "map").to_string());
            let area = cobolt_insight::maps::build::from_geojson(&name, text("text"))?;
            notes.push(word(t.code, "map_added").replacen("{}", &name, 1).replacen("{n}", &area.regions.len().to_string(), 1));
            new_map = Some((name.clone(), serde_json::to_value(&area).map_err(|e| e.to_string())?));
            v.map = Some(name);
            fields_of(doc, &v.query).unwrap_or_default()
        }
        // Kept even when it cannot be written, for the words not to be lost: the card and the message say why.
        "text" if v.kind == VisualKind::Narrative => {
            let text = value.replace("\r\n", "\n");
            if text.chars().count() > LONGEST {
                return Err(format!("The text has more than {LONGEST} characters."));
            }
            v.text = Some(text.trim_end().to_string()).filter(|s| !s.is_empty());
            let fields = fields_of(doc, &v.query).unwrap_or_default();
            notes.extend(asked(&v, &fields).err());
            fields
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
        other => return Err(format!("a visual has no {other} to change")),
    };
    // Other places are of another map: the canvas finds it from the answer. One of the insight's own stays.
    if v.dim != doc.insight.pages[pi].visuals[vi].dim && v.map.as_ref().is_some_and(|m| !insight.maps.contains_key(m)) {
        v.map = None;
    }
    finish(&mut v, &fields, t);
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
    if let Some((name, area)) = new_map {
        if doc.insight.maps.is_empty() {
            patch.push(json!({"op": "add", "path": "/maps", "value": {}}));
        }
        patch.push(json!({"op": "add", "path": format!("/maps/{}", name.replace('~', "~0").replace('/', "~1")), "value": area}));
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
    if ["notes", "ask", "change_theme"].contains(&what) {
        return Ok(Changed { patch: json!([{"op": "add", "path": format!("/{what}"), "value": value == "true"}]), message: t.f_changed.replacen("{}", t.f_readers, 1) });
    }
    if let Some(format) = what.strip_prefix("export-") {
        use cobolt_insight::export::Format;
        if !Format::NAMES.contains(&format) {
            return Err(format!("{format} is not a format of data"));
        }
        let listed = Format::listed(&doc.insight.export);
        let export: Vec<&str> = Format::NAMES.into_iter().filter(|f| if *f == format { value == "true" } else { listed.contains(f) }).collect();
        return Ok(Changed { patch: json!([{"op": "add", "path": "/export", "value": export}]), message: t.f_changed.replacen("{}", t.f_readers, 1) });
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
