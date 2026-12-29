// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Visuals card's Visual tab** (spec 117 §4.2, R16, A15; T35, M15): the twelve visuals the player draws. With a
//! visual selected a click shows it as another kind; with none, a click, or dragging a tile onto the canvas, adds one
//! to the page with the fields chosen. A tile whose kind lacks a field says which, and the kind that suits the fields
//! chosen is marked ([`best`]).
//!
//! With no field chosen, a new visual reads **the first data source's default query** (R16, T11): the source the Data pane marks
//! *Default*, its query added to the insight when the insight has none yet, so visuals dropped on one source
//! share it. Its slots are filled as a rebind fills them (T11, A15), so it is never in an error state: what
//! cannot be filled is said, not failed. Its title follows its slots (`title_auto`), and it takes the first
//! free place of its size on the Desktop grid; the other form factors flow from Desktop (T21).
//!
//! The drop is one JSON Patch on the draft (T33): the query when it is new, a test that the page is still
//! where it was, and the visual.

use cobolt_insight::fields::{default_query, first_available, query_fields, rebind, QueryField, Slot};
use cobolt_insight::layout::{cards, DEFAULT_ROWS};
use cobolt_insight::model::datasource::ColumnType;
use cobolt_insight::model::insight::{Cell, FormFactor, Page, Visual, VisualKind};
use cobolt_insight::model::semantic::Aggregation;
use serde_json::{json, Value};

use crate::design_texts::word;
use crate::doc::Doc;
use crate::format::{counts, Target};
use crate::{esc, icons};
use crate::texts::Texts;

/// The grid's columns on Desktop.
const COLUMNS: u32 = 12;

/// The visuals, in the pane's order, with their file names.
pub const KINDS: [(VisualKind, &str); 16] = [
    (VisualKind::Kpi, "kpi"),
    (VisualKind::Gauge, "gauge"),
    (VisualKind::Column, "column"),
    (VisualKind::Bar, "bar"),
    (VisualKind::Line, "line"),
    (VisualKind::Area, "area"),
    (VisualKind::Donut, "donut"),
    (VisualKind::Table, "table"),
    (VisualKind::Pivot, "pivot"),
    (VisualKind::Treemap, "treemap"),
    (VisualKind::Scatter, "scatter"),
    (VisualKind::Heatmap, "heatmap"),
    (VisualKind::Bar3d, "bar3d"),
    (VisualKind::Cloud, "cloud"),
    (VisualKind::Narrative, "narrative"),
    (VisualKind::Map, "map"),
];

pub fn kind_named(name: &str) -> Option<VisualKind> {
    KINDS.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
}

fn kind_name(kind: VisualKind) -> &'static str {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n).unwrap_or("column")
}

pub fn kind_label(kind: VisualKind, t: &Texts) -> &'static str {
    match kind {
        VisualKind::Kpi => t.kind_kpi,
        VisualKind::Gauge => t.kind_gauge,
        VisualKind::Bar => t.kind_bar,
        VisualKind::Line => t.kind_line,
        VisualKind::Area => t.kind_area,
        VisualKind::Donut => t.kind_donut,
        VisualKind::Table => t.kind_table,
        VisualKind::Pivot => t.kind_pivot,
        VisualKind::Treemap => t.kind_treemap,
        VisualKind::Scatter => t.kind_scatter,
        VisualKind::Heatmap => t.kind_heatmap,
        VisualKind::Bar3d => t.kind_3d,
        VisualKind::Cloud => t.kind_cloud,
        VisualKind::Narrative => t.kind_narrative,
        VisualKind::Map => t.kind_map,
        VisualKind::Column => t.kind_column,
    }
}

/// What a visual of `kind` still needs beside the fields `v` holds: "Add 1 dimension and 1 measure". None: it can draw.
pub fn missing(kind: VisualKind, v: &Visual, t: &Texts) -> Option<String> {
    let required = Slot::required(kind);
    // A word cloud with no measure counts its words ([`count_words`]).
    let measures = if counted(kind) { 0 } else { required.iter().filter(|s| s.wants_measure()).count() };
    let dims = required.iter().filter(|s| !s.wants_measure()).count();
    let (d, m) = counts(v);
    let some = |n: usize, one: &'static str, many: &'static str| match n {
        0 => None,
        1 => Some(word(t.code, one).to_string()),
        n => Some(word(t.code, many).replacen("{}", &n.to_string(), 1)),
    };
    let dims = some(dims.saturating_sub(d), "one_dim", "some_dims");
    let measures = some(measures.saturating_sub(m), "one_measure", "some_measures");
    let what = match (dims, measures) {
        (None, None) => return None,
        (Some(one), None) | (None, Some(one)) => one,
        (Some(a), Some(b)) => word(t.code, "and").replace("{a}", &a).replace("{b}", &b),
    };
    Some(word(t.code, "add").replacen("{}", &what, 1))
}

/// Whether a visual of `kind` with no measure counts the rows of each value.
fn counted(kind: VisualKind) -> bool {
    matches!(kind, VisualKind::Cloud | VisualKind::Map)
}

/// Whether the measure of `v`, a word cloud or a map, is how many rows have each value: the one it has when none was chosen.
pub fn counts_words(v: &Visual) -> bool {
    counted(v.kind) && v.dim.is_some() && v.measure == v.dim && v.agg.get(Slot::Measure.key()) == Some(&Aggregation::Count)
}

/// Gives a word cloud or a map with no measure the one it can always have: how many rows have each value.
pub fn count_words(v: &mut Visual) {
    if counted(v.kind) && v.dim.is_some() && v.measure.is_none() {
        v.measure = v.dim.clone();
        v.agg.insert(Slot::Measure.key().to_string(), Aggregation::Count);
    }
}

/// Whether a field is a point in time: a date, or a column whose name says it holds one part of it.
fn in_time(f: &QueryField) -> bool {
    const PARTS: [&str; 10] = ["date", "day", "week", "month", "quarter", "year", "mes", "semana", "trimestre", "ano"];
    f.ty == ColumnType::Date || f.name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| PARTS.contains(&w))
}

/// The kind that suits the fields `v` holds: a number alone is a KPI; over time, a line; two numbers, a scatter; any
/// other, columns. Without a number, the words themselves.
pub fn best(v: &Visual, fields: &[QueryField]) -> Option<VisualKind> {
    match counts(v) {
        (0, 0) => None,
        (_, 0) => Some(VisualKind::Cloud),
        (0, _) => Some(VisualKind::Kpi),
        _ if v.dim.as_deref().and_then(|d| fields.iter().find(|f| f.name == d)).is_some_and(in_time) => Some(VisualKind::Line),
        (_, 1) => Some(VisualKind::Column),
        _ => Some(VisualKind::Scatter),
    }
}

/// The Visual tab's markup: a tile per visual, then the settings of the one selected. Nothing can be added to a
/// read-only insight, nor without a data source.
pub fn pane(doc: &Doc, target: Option<&Target>, t: &Texts) -> String {
    let w = |k| esc(word(t.code, k));
    let off = doc.read_only.is_some() || doc.sources.is_empty();
    let placed = target.is_some_and(|x| x.placed);
    // With no field chosen every kind can start, with the query's first ones.
    let chosen = target.filter(|x| x.placed || counts(&x.visual) != (0, 0));
    let fits = chosen.and_then(|x| {
        let q = doc.insight.queries.iter().find(|q| q.id == x.visual.query)?;
        best(&x.visual, &doc.fields(q, &doc.catalog().ok()?).ok()?)
    });
    let now = target.and_then(Target::kind);
    let mut out = format!("<h4 class=\"cap\">{}</h4><div class=\"tiles\">", w(if placed { "change_to" } else { "choose_one" }));
    for (kind, name) in KINDS {
        let needs = chosen.and_then(|x| missing(kind, &x.visual, t));
        let label = kind_label(kind, t);
        let on = now == Some(kind);
        let title = needs.as_ref().map_or(label.to_string(), |n| format!("{label} — {n}"));
        out.push_str(&format!(
            "<button type=\"button\" class=\"tile kind{}{}\" data-kind=\"{name}\" draggable=\"{}\"{} title=\"{}\"{}>{}<span>{}</span>{}</button>",
            if on { " on" } else { "" },
            if needs.is_some() { " no" } else { "" },
            !off && needs.is_none(),
            if placed { format!(" aria-pressed=\"{on}\"") } else { String::new() },
            esc(&title),
            if off { " disabled" } else { "" },
            icons::icon(name),
            esc(label),
            match needs {
                Some(n) => format!("<small>{}</small>", esc(&n)),
                None if fits == Some(kind) => format!("<small class=\"best\">{}</small>", w("best")),
                None => String::new(),
            }
        ));
    }
    out.push_str("</div>");
    let hint = if doc.sources.is_empty() { t.no_sources } else if doc.read_only.is_some() { t.read_only } else { t.drop_hint };
    out.push_str(&format!("<p class=\"muted hint\">{}</p>", esc(hint)));
    if !off && chosen.is_none() {
        out.push_str(&format!("<p class=\"muted hint\">{}</p>", w("start_hint")));
    }
    if let Some(x) = target.filter(|x| x.placed) {
        out.push_str(&crate::format::settings(doc, &x.visual, t));
    }
    out
}

/// The title a visual's slots give it: *Revenue by month*, *Revenue*, *Month*; a heatmap's, a pivot table's and 3D columns' name both
/// their dimensions, a scatter's both its values.
pub fn auto_title(v: &Visual, fields: &[QueryField], t: &Texts) -> String {
    let label = |slot: Slot| slot.get(v).and_then(|name| fields.iter().find(|f| f.name == name)).map(|f| f.label.clone());
    // A value the visual adds up or calculates its own way says how (T53): *Average of Revenue by Month*.
    let value = |slot: Slot| label(slot).map(|m| crate::format::said_as(v, slot, &m, t));
    match (v.kind, value(Slot::Measure), label(Slot::Dim), value(Slot::Measure2), label(Slot::Dim2)) {
        (VisualKind::Scatter, Some(m), Some(d), Some(m2), _) => return t.title_vs.replace("{m2}", &m2).replace("{m}", &m).replace("{d}", &d),
        (VisualKind::Heatmap | VisualKind::Bar3d | VisualKind::Pivot, Some(m), Some(d), _, Some(d2)) => return t.title_two.replace("{m}", &m).replace("{d}", &d).replace("{d2}", &d2),
        _ => {}
    }
    // Words counted need no other name than theirs.
    if counts_words(v) {
        return label(Slot::Dim).unwrap_or_default();
    }
    match (value(Slot::Measure), label(Slot::Dim)) {
        (Some(m), Some(d)) => t.title_by.replace("{m}", &m).replace("{d}", &d),
        (Some(m), None) => m,
        (None, Some(d)) => d,
        (None, None) => kind_label(v.kind, t).to_string(),
    }
}

/// The first free place for a card `w` wide and `h` high on `page`'s Desktop grid: top to bottom, then
/// left to right, around every card as the page lays them out.
pub fn free_cell(page: &Page, w: u32, h: u32) -> Cell {
    let taken: Vec<Cell> = cards(page, FormFactor::Desktop).into_iter().filter(|c| c.free.is_none()).map(|c| c.cell).collect();
    let overlaps = |x: u32, y: u32| taken.iter().any(|c| x < c.x + c.w && c.x < x + w && y < c.y + c.h && c.y < y + h);
    let bottom = taken.iter().map(|c| c.y + c.h).max().unwrap_or(0);
    for y in 0..=bottom {
        for x in 0..=(COLUMNS - w) {
            if !overlaps(x, y) {
                return Cell { x, y, w, h };
            }
        }
    }
    Cell { x: 0, y: bottom, w, h }
}

/// What a drop does.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    /// The JSON Patch for the draft.
    pub patch: Value,
    pub visual: String,
    /// All of them, when several were pasted.
    pub visuals: Vec<String>,
    pub title: String,
    /// What the new visual still needs, when a required slot could not be filled.
    pub needs: Option<String>,
}

/// The clipboard's marker for a visual of the Studio (⌘C, ⌘X; operator, 2026-12-19).
pub const CLIP_KIND: &str = "powerrustcobol/insight-visual";

/// What removing a visual does.
#[derive(Debug, Clone, PartialEq)]
pub struct Removed {
    /// The JSON Patch for the draft: the page and the visual tested, then the visual removed.
    pub patch: Value,
    pub title: String,
    /// The visual as the clipboard carries it, for a cut ([`clip`]).
    pub clip: Value,
}

/// Where the visual `id` is: its page's index and its own.
fn find(doc: &Doc, id: &str) -> Option<(usize, usize)> {
    doc.insight.pages.iter().enumerate().find_map(|(pi, p)| p.visuals.iter().position(|v| v.id == id).map(|vi| (pi, vi)))
}

/// The titles of several visuals in one line.
fn titles(list: &[&Visual]) -> String {
    list.iter().map(|v| v.title.as_str()).collect::<Vec<_>>().join(", ")
}

/// The visuals `ids` as the clipboard carries them: the marker, the insight they came from, and the visual itself, or a
/// list of them.
pub fn clip(doc: &Doc, ids: &[&str]) -> Result<(String, Value), String> {
    let mut list = Vec::new();
    for id in ids {
        let (pi, vi) = find(doc, id).ok_or_else(|| format!("the insight has no visual {id}"))?;
        list.push(&doc.insight.pages[pi].visuals[vi]);
    }
    let mut out = json!({"kind": CLIP_KIND, "insight": doc.insight.id});
    match list.as_slice() {
        [] => return Err("\"visuals\": the visuals to copy".into()),
        [one] => out["visual"] = json!(one),
        many => out["visuals"] = json!(many),
    }
    Ok((titles(&list), out))
}

/// Removes the visuals `ids` from their page (Delete, or ⌘X / Ctrl+X, which copies them first). Their datasets stay:
/// other visuals may read them, and the Queries step is where a query stops being used. One undo brings them all back.
pub fn remove(doc: &Doc, ids: &[&str]) -> Result<Removed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let (title, clip) = clip(doc, ids)?;
    let mut at: Vec<(usize, usize, &str)> = ids.iter().filter_map(|id| find(doc, id).map(|(p, v)| (p, v, *id))).collect();
    // The last first, so none changes the place of the next.
    at.sort_unstable_by(|a, b| b.cmp(a));
    at.dedup();
    let mut patch = Vec::new();
    for (pi, vi, id) in at {
        patch.push(json!({"op": "test", "path": format!("/pages/{pi}/id"), "value": doc.insight.pages[pi].id}));
        patch.push(json!({"op": "test", "path": format!("/pages/{pi}/visuals/{vi}/id"), "value": id}));
        patch.push(json!({"op": "remove", "path": format!("/pages/{pi}/visuals/{vi}")}));
    }
    Ok(Removed { patch: Value::Array(patch), title, clip })
}

/// Adds the visuals the clipboard carries ([`clip`]) to page `page_id` (the first page when it is not found). Each keeps
/// its id when no visual has it (a cut pasted back), or takes `<id>-copy`, `<id>-copy-2`…; it keeps its place on the
/// Desktop grid when that place is free, or takes the first free one, its other form factors then flowing from Desktop.
/// Off the grid it keeps its place. A theme of its own insight's that this one has not is left behind: it follows this
/// insight's. Its dataset must be one of this insight's: a visual is not pasted without the query it reads.
pub fn paste(doc: &Doc, page_id: Option<&str>, clip: &Value, t: &Texts) -> Result<Dropped, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    if clip.get("kind").and_then(Value::as_str) != Some(CLIP_KIND) {
        return Err(t.paste_nothing.to_string());
    }
    let carried = clip.get("visuals").cloned().or_else(|| clip.get("visual").map(|v| json!([v])));
    let list: Vec<Visual> = carried.and_then(|v| serde_json::from_value(v).ok()).filter(|l: &Vec<Visual>| !l.is_empty()).ok_or(t.paste_nothing)?;
    let mut insight = doc.insight.clone();
    let pi = page_id.and_then(|id| insight.pages.iter().position(|p| p.id == id)).unwrap_or(0);
    let page_id = insight.pages.get(pi).ok_or("the insight has no page")?.id.clone();
    let mut patch = vec![json!({"op": "test", "path": format!("/pages/{pi}/id"), "value": page_id})];
    let mut added = Vec::new();
    for mut visual in list {
        if !insight.queries.iter().any(|q| q.id == visual.query) {
            return Err(t.paste_no_query.replacen("{}", &visual.title, 1));
        }
        let taken = |id: &str| insight.pages.iter().flat_map(|p| p.visuals.iter()).any(|v| v.id == id);
        if taken(&visual.id) {
            let base = format!("{}-copy", visual.id);
            let mut id = base.clone();
            let mut n = 2;
            while taken(&id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            visual.id = id;
        }
        if let Some(s) = visual.style.as_mut() {
            s.theme = s.theme.take().filter(|n| cobolt_insight::look::theme_css(&insight.theme, n).is_some());
        }
        visual.style = visual.style.take().filter(|s| *s != Default::default());
        let page = &mut insight.pages[pi];
        let want = visual.layout.get(&FormFactor::Desktop).copied().unwrap_or(Cell { x: 0, y: 0, w: 6, h: DEFAULT_ROWS });
        let busy = cards(page, FormFactor::Desktop).into_iter().filter(|c| c.free.is_none()).any(|c| want.x < c.cell.x + c.cell.w && c.cell.x < want.x + want.w && want.y < c.cell.y + c.cell.h && c.cell.y < want.y + want.h);
        if busy || !visual.layout.contains_key(&FormFactor::Desktop) {
            visual.layout.clear();
            visual.layout.insert(FormFactor::Desktop, free_cell(page, want.w.min(COLUMNS), want.h));
        }
        patch.push(match page.visuals.is_empty() {
            true => json!({"op": "add", "path": format!("/pages/{pi}/visuals"), "value": [visual]}),
            false => json!({"op": "add", "path": format!("/pages/{pi}/visuals/-"), "value": visual}),
        });
        page.visuals.push(visual.clone());
        added.push(visual);
    }
    let visuals: Vec<String> = added.iter().map(|v| v.id.clone()).collect();
    Ok(Dropped { patch: Value::Array(patch), visual: visuals.last().cloned().unwrap_or_default(), visuals, title: titles(&added.iter().collect::<Vec<_>>()), needs: None })
}

/// Adds the visual a model planned for a question (T86) to page `page_id`, as [`drop`] adds one: the first free place,
/// and an id of its own.
pub fn asked(doc: &Doc, page_id: Option<&str>, plan: &cobolt_insight::ask::Plan, t: &Texts) -> Result<Dropped, String> {
    let mut visual = plan.visual();
    visual.id = format!("v-{}", kind_name(visual.kind));
    let (w, h) = size_of(visual.kind);
    visual.layout.insert(FormFactor::Desktop, Cell { x: 0, y: 0, w, h });
    let taken = |id: &str| doc.insight.pages.iter().flat_map(|p| p.visuals.iter()).any(|v| v.id == id);
    let base = visual.id.clone();
    let mut n = 2;
    while taken(&visual.id) {
        visual.id = format!("{base}-{n}");
        n += 1;
    }
    paste(doc, page_id, &json!({ "kind": CLIP_KIND, "insight": doc.insight.id, "visual": visual }), t)
}

/// The size a new visual takes on the Desktop grid, in columns and rows.
fn size_of(kind: VisualKind) -> (u32, u32) {
    match kind {
        VisualKind::Kpi | VisualKind::Gauge => (3, DEFAULT_ROWS - 1),
        _ => (6, DEFAULT_ROWS),
    }
}

/// Adds a visual of `kind` to page `page_id` (the first page when it is not found). `draft` is the new visual being put
/// together: its fields are the ones chosen in the Field wells card, and a kind they are not enough for is refused with
/// what it lacks. With no field chosen it reads `query`, the query chosen in the Studio (spec 124 R14), its first fields. With none chosen, an insight on no model reads its first query, and one on a model
/// the default query of its first data source, as before.
pub fn drop(doc: &Doc, page_id: Option<&str>, kind: VisualKind, query: Option<&str>, draft: Option<&Value>, t: &Texts) -> Result<Dropped, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let put = crate::format::target(doc, None, draft, query).map(|x| x.visual).filter(|v| counts(v) != (0, 0));
    if let Some(needs) = put.as_ref().and_then(|v| missing(kind, v, t)) {
        return Err(format!("{}: {needs}.", kind_label(kind, t)));
    }
    let mut insight = doc.insight.clone();
    let pi = page_id.and_then(|id| insight.pages.iter().position(|p| p.id == id)).unwrap_or(0);
    let page = insight.pages.get(pi).cloned().ok_or("the insight has no page")?;
    let catalog = doc.catalog()?;
    let before = insight.queries.len();
    let on_model = insight.model.is_some();
    let chosen = query.and_then(|id| insight.queries.iter().find(|q| q.id == id)).or_else(|| insight.queries.first().filter(|_| !on_model)).map(|q| q.id.clone());
    let qid = match chosen {
        Some(id) => id,
        // An insight on no model reads queries only (spec 124 R19): it starts none of a data source.
        None if !on_model => return Err(t.choose_query.to_string()),
        None => {
            // Phase 1 lists every source as connected: a source's own test is the wizard's (T29).
            let source = first_available(&catalog, |_| true).ok_or(t.no_sources)?;
            default_query(&mut insight, source)
        }
    };
    let query = insight.queries.iter().find(|q| q.id == qid).cloned().ok_or("the default query was not added")?;
    let fields = query_fields(&query, &catalog).map_err(|e| e.message)?;

    let name = kind_name(kind);
    let taken = |id: &str| insight.pages.iter().flat_map(|p| p.visuals.iter()).any(|v| v.id == id);
    let mut id = format!("v-{name}");
    let mut n = 2;
    while taken(&id) {
        id = format!("v-{name}-{n}");
        n += 1;
    }
    let (w, h) = size_of(kind);
    let cell = free_cell(&page, w, h);
    let mut visual: Visual = serde_json::from_value(json!({
        "id": id, "type": name, "query": qid, "title": "",
        "layout": { "desktop": { "x": cell.x, "y": cell.y, "w": cell.w, "h": cell.h } },
    }))
    .map_err(|e| e.to_string())?;
    let needs = match put {
        Some(v) => {
            for slot in Slot::ALL {
                slot.set(&mut visual, slot.get(&v).map(str::to_string));
            }
            (visual.agg, visual.calc, visual.drill) = (v.agg, v.calc, v.drill);
            crate::format::finish(&mut visual, &fields, t);
            None
        }
        None => rebind(&mut visual, &qid, &fields).needs,
    };
    visual.title = auto_title(&visual, &fields, t);

    // A file may leave an empty list out, and `-` needs the list: the first item adds the whole member.
    let mut patch = Vec::new();
    if insight.queries.len() > before {
        patch.push(match before {
            0 => json!({"op": "add", "path": "/queries", "value": [query]}),
            _ => json!({"op": "add", "path": "/queries/-", "value": query}),
        });
    }
    patch.push(json!({"op": "test", "path": format!("/pages/{pi}/id"), "value": page.id}));
    patch.push(match page.visuals.is_empty() {
        true => json!({"op": "add", "path": format!("/pages/{pi}/visuals"), "value": [visual]}),
        false => json!({"op": "add", "path": format!("/pages/{pi}/visuals/-"), "value": visual}),
    });
    Ok(Dropped { patch: Value::Array(patch), visuals: vec![visual.id.clone()], visual: visual.id, title: visual.title, needs })
}
