// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Visuals pane** (spec 117 §4.2, R16, A15; T35): the eight visuals of Phase 1 (plan D8), each added
//! to the page by a click or by dragging it onto the canvas.
//!
//! A new visual reads **the first data source's default query** (R16, T11): the source the Data pane marks
//! *Default*, its query added to the insight when the insight has none yet, so visuals dropped on one source
//! share it. Its slots are filled as a rebind fills them (T11, A15), so it is never in an error state: what
//! cannot be filled is said, not failed. Its title follows its slots (`title_auto`), and it takes the first
//! free place of its size on the Desktop grid; the other form factors flow from Desktop (T21).
//!
//! The drop is one JSON Patch on the draft (T33): the query when it is new, a test that the page is still
//! where it was, and the visual.

use cobolt_insight::fields::{default_query, first_available, query_fields, rebind, QueryField, Slot};
use cobolt_insight::layout::{cards, DEFAULT_ROWS};
use cobolt_insight::model::insight::{Cell, FormFactor, Page, Visual, VisualKind};
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::{esc, icons};
use crate::texts::Texts;

/// The grid's columns on Desktop.
const COLUMNS: u32 = 12;

/// Phase 1's visuals (plan D8), in the pane's order, with their file names.
pub const KINDS: [(VisualKind, &str); 8] = [
    (VisualKind::Kpi, "kpi"),
    (VisualKind::Gauge, "gauge"),
    (VisualKind::Column, "column"),
    (VisualKind::Bar, "bar"),
    (VisualKind::Line, "line"),
    (VisualKind::Area, "area"),
    (VisualKind::Donut, "donut"),
    (VisualKind::Table, "table"),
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
        _ => t.kind_column,
    }
}

/// The visuals the player does not draw yet (plan D8, M15), shown in the pane disabled (T45).
const LATER: [(&str, &str); 4] = [("treemap", "treemap"), ("scatter", "scatter"), ("heatmap", "heatmap"), ("bar3d", "bar3d")];

fn later_label(name: &str, t: &Texts) -> &'static str {
    match name {
        "treemap" => t.kind_treemap,
        "scatter" => t.kind_scatter,
        "heatmap" => t.kind_heatmap,
        _ => t.kind_3d,
    }
}

/// The pane's markup: a tile per visual, as the prototype's Visuals tab has them. Nothing can be added to a
/// read-only insight, nor without a data source; the four visuals the player does not draw yet are shown
/// disabled, with their reason.
pub fn pane(doc: &Doc, t: &Texts) -> String {
    let off = doc.read_only.is_some() || doc.sources.is_empty();
    let mut out = format!("<h4 class=\"cap\">{}</h4><div class=\"tiles\">", esc(t.drag_onto));
    for (kind, name) in KINDS {
        out.push_str(&format!(
            "<button type=\"button\" class=\"tile kind\" data-kind=\"{name}\" draggable=\"{}\" title=\"{3}\"{}>{}<span>{3}</span></button>",
            !off,
            if off { " disabled" } else { "" },
            icons::icon(name),
            esc(kind_label(kind, t))
        ));
    }
    for (name, icon) in LATER {
        let label = later_label(name, t);
        out.push_str(&format!(
            "<button type=\"button\" class=\"tile later\" disabled aria-disabled=\"true\" title=\"{}\">{}<span>{}</span></button>",
            esc(&format!("{label} — {}", t.later)),
            icons::icon(icon),
            esc(label)
        ));
    }
    out.push_str("</div>");
    let hint = if doc.sources.is_empty() { t.no_sources } else if doc.read_only.is_some() { t.read_only } else { t.drop_hint };
    out.push_str(&format!("<p class=\"muted hint\">{}</p>", esc(hint)));
    out
}

/// The title a visual's slots give it: *Revenue by month*, *Revenue*, *Month*.
pub fn auto_title(v: &Visual, fields: &[QueryField], t: &Texts) -> String {
    let label = |slot: Slot| slot.get(v).and_then(|name| fields.iter().find(|f| f.name == name)).map(|f| f.label.clone());
    // A value the visual adds up its own way says how (T53): *Average of Revenue by Month*.
    let value = label(Slot::Measure).map(|m| match v.agg.get(Slot::Measure.key()) {
        Some(&agg) => t.title_agg.replace("{agg}", crate::format::agg_label(agg, t)).replace("{m}", &m),
        None => m,
    });
    match (value, label(Slot::Dim)) {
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

/// Adds a visual of `kind` to page `page_id` (the first page when it is not found), reading `query`, the query chosen
/// in the Studio (spec 124 R14). With none chosen, an insight on no model reads its first query, and one on a model
/// the default query of its first data source, as before.
pub fn drop(doc: &Doc, page_id: Option<&str>, kind: VisualKind, query: Option<&str>, t: &Texts) -> Result<Dropped, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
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
    let (w, h) = match kind {
        VisualKind::Kpi | VisualKind::Gauge => (3, DEFAULT_ROWS - 1),
        _ => (6, DEFAULT_ROWS),
    };
    let cell = free_cell(&page, w, h);
    let mut visual: Visual = serde_json::from_value(json!({
        "id": id, "type": name, "query": qid, "title": "",
        "layout": { "desktop": { "x": cell.x, "y": cell.y, "w": cell.w, "h": cell.h } },
    }))
    .map_err(|e| e.to_string())?;
    let rebound = rebind(&mut visual, &qid, &fields);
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
    Ok(Dropped { patch: Value::Array(patch), visuals: vec![visual.id.clone()], visual: visual.id, title: visual.title, needs: rebound.needs })
}
