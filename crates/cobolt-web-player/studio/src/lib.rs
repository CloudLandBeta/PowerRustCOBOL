// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Visual Insight Studio** (spec 117 §3.3, D1; T32): the browser editor of an insight's draft.
//!
//! The IDE serves the Studio's files on `127.0.0.1` under a path that carries the launch's token
//! (`/s/<token>/`), and the API beside them (`/s/<token>/api/…`, `cobolt-project-tools`
//! `insight_studio`). The page (`web/index.js`) asks `api/session` and hands its text to
//! [`shell`], which answers the Studio's markup in the IDE's language: the title bar with the
//! insight and its state, the Design step's three cards in the order they are used (Data, Field wells, Visuals; operator,
//! 2026-12-24) and the insight on the right. The page then asks `api/insight` and `api/catalog` and fills them; the draft is changed through `api/patch`, `api/undo` and `api/redo`
//! (T33). A query is its parts here (tables, joins, fields), never a statement: the IDE answers each so, and writes
//! the text itself (operator rule, 2026-12-11).
//!
//! The Studio holds no secret and opens no connection of its own: everything goes through the API
//! of the IDE that launched it, under the same path.

use serde::Deserialize;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

pub mod canvas;
pub mod design_texts;
pub mod doc;
pub mod filters;
pub mod flow_settings;
pub mod flow_texts;
pub mod flows;
#[cfg(not(target_arch = "wasm32"))]
pub mod fingerprint;
pub mod format;
pub mod icons;
pub mod look;
pub mod look_texts;
pub mod paper;
pub mod paper_edit;
pub mod paper_templates;
pub mod paper_texts;
pub mod parameters;
pub mod publish;
pub mod queries;
pub mod steps;
pub mod texts;
pub mod versions;
pub mod visuals;

use texts::Texts;

/// What `api/session` answers.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Session {
    /// The project's name.
    pub project: String,
    /// The IDE's language: `en`, `es`, `pt`, `ja`, `zh` or `fr`.
    pub lang: String,
    /// The insight the Studio was opened on, if one.
    #[serde(default)]
    pub insight: Option<InsightInfo>,
    /// The project's insights, for the picker.
    #[serde(default)]
    pub insights: Vec<InsightInfo>,
    /// The flow the Studio was opened on (spec 118 R11): its Data mode starts on it.
    #[serde(default)]
    pub flow: Option<String>,
    /// The project's flows, for the picker.
    #[serde(default)]
    pub flows: Vec<FlowInfo>,
}

/// One prep flow, as the picker lists it.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct FlowInfo {
    pub name: String,
    #[serde(default)]
    pub label: String,
}

/// One insight, as the Studio lists it.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct InsightInfo {
    pub id: String,
    pub name: String,
    /// `created`, `edited`, `published`, `archived` or `removed`.
    pub state: String,
    /// The version Development serves.
    #[serde(default)]
    pub live: Option<u32>,
}

impl InsightInfo {
    /// §8.2: an Archived or Removed insight's draft cannot be changed.
    pub fn read_only(&self) -> bool {
        matches!(self.state.as_str(), "archived" | "removed")
    }
}

/// The Studio's markup for `session` (the JSON text of `api/session`), or why it cannot be read.
#[wasm_bindgen]
pub fn shell(session: &str) -> Result<String, String> {
    let s: Session = serde_json::from_str(session).map_err(|e| format!("api/session: {e}"))?;
    Ok(markup(&s))
}

/// The page's `lang` attribute for `session`, so the browser reads the text in its language.
#[wasm_bindgen]
pub fn lang(session: &str) -> String {
    serde_json::from_str::<Session>(session).map(|s| Texts::of(&s.lang).code.to_string()).unwrap_or_else(|_| "en".to_string())
}

fn argument(arg: &str) -> Result<(Value, &'static Texts, doc::Doc), String> {
    let v: Value = serde_json::from_str(arg).map_err(|e| format!("the Studio's request: {e}"))?;
    let t = Texts::of(v.get("lang").and_then(Value::as_str).unwrap_or("en"));
    let d = doc::Doc::from_value(&v)?;
    Ok((v, t, d))
}

fn text_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// The Sources step's stage (spec 124 T5) for `{"lang", "opened", "catalog", "table"?, "sample"?, "adding"?}`: the data sources,
/// the columns of the one whose table is `table`, and `sample`, its first rows as `api/sample` answered them
/// ([`steps::sources_stage`]).
#[wasm_bindgen]
pub fn sources_stage(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    Ok(steps::sources_stage(&d, text_at(&v, "table"), v.get("sample").filter(|s| !s.is_null()), v.get("adding").filter(|a| !a.is_null()), steps::StepTexts::of(t.code)))
}

/// The step an insight opens on (R2), for `{"lang", "opened", "catalog"}`: `sources`, `data` or `design`.
#[wasm_bindgen]
pub fn opening_step(arg: &str) -> Result<String, String> {
    let (_, _, d) = argument(arg)?;
    Ok(steps::opening(&d).to_string())
}

/// The line of the step `step` and what the next one still needs, for `{"lang", "opened", "catalog", "step"}`:
/// `{"hint", "needs"}` ([`steps::hint`]).
#[wasm_bindgen]
pub fn step_hint(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let (hint, needs) = steps::hint(&d, text_at(&v, "step").unwrap_or("design"), steps::StepTexts::of(t.code));
    Ok(json!({"hint": hint, "needs": needs}).to_string())
}

/// What the Design step's cards work on ([`format::target`]): the visual selected, or, with none, the new one:
/// `"draft"`, the page's copy of it, on `"query"`. With several selected, none: only their style changes together.
fn target_at(v: &Value, d: &doc::Doc) -> Option<format::Target> {
    let ids = ids_at(v);
    if ids.len() > 1 {
        return None;
    }
    format::target(d, ids.first().copied(), v.get("draft").filter(|x| x.is_object()), text_at(v, "query"))
}

/// The Data card for `{"lang", "opened", "catalog", "visuals"?, "query"?, "draft"?}` ([`queries::pane`]).
#[wasm_bindgen]
pub fn queries_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    Ok(queries::pane(&d, target_at(&v, &d).as_ref(), t))
}

/// The Field wells card for `{"lang", "opened", "catalog", "visuals"?, "query"?, "draft"?}` ([`format::wells`]).
#[wasm_bindgen]
pub fn wells_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let many = ids_at(&v).len();
    if many > 1 {
        let w = |k| look_texts::word(t.code, k);
        return Ok(format!("<h3>{}</h3><p class=\"muted hint\">{}</p>", esc(&w("selected").replacen("{}", &many.to_string(), 1)), esc(w("selected_hint"))));
    }
    Ok(format::wells(&d, target_at(&v, &d).as_ref(), t))
}

/// The Page panel for `{"lang", "opened", "catalog", "page"?, "edit"?}`: the insight's look ([`look::pane`]), its colors
/// and what its readers may do ([`format::theme_pane`]), and the page's own settings.
#[wasm_bindgen]
pub fn page_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let editing = editing_at(&v);
    let mut out = look::pane(&d, &[], cobolt_insight::model::FormFactor::Desktop, editing.as_ref(), t);
    if editing.is_none() {
        out.push_str(&format::theme_pane(&d, t));
        // A paper report page has its settings in its own card.
        if let Some(page) = text_at(&v, "page").and_then(|id| d.insight.pages.iter().find(|p| p.id == id && p.paper.is_none())) {
            out.push_str("<div class=\"fmt look\">");
            paper::page_settings(&mut out, page, t, if d.read_only.is_some() { " disabled" } else { "" });
            out.push_str("</div>");
        }
    }
    Ok(out)
}

/// The visuals a request names: its `"visuals"`, else its `"visual"`.
fn ids_at(v: &Value) -> Vec<&str> {
    match v.get("visuals").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(Value::as_str).collect(),
        None => text_at(v, "visual").into_iter().collect(),
    }
}

fn form_factor_at(v: &Value) -> cobolt_insight::model::FormFactor {
    v.get("ff").cloned().and_then(|f| serde_json::from_value(f).ok()).unwrap_or(cobolt_insight::model::FormFactor::Desktop)
}

fn editing_at(v: &Value) -> Option<look::Editing> {
    let e = v.get("edit").filter(|e| e.is_object())?;
    let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Some(look::Editing { name: s("name"), css: s("css"), was: s("was") })
}

fn answer(c: format::Changed) -> String {
    json!({"patch": c.patch, "message": c.message}).to_string()
}

/// The Styles tab for `{"lang", "opened", "catalog", "visuals", "ff", "edit"?}` ([`look::pane`]); with no visual selected,
/// how to choose one.
#[wasm_bindgen]
pub fn look_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let ids = ids_at(&v);
    if ids.is_empty() {
        return Ok(format!("<p class=\"muted hint\">{}</p>", esc(design_texts::word(t.code, "style_pick"))));
    }
    Ok(look::pane(&d, &ids, form_factor_at(&v), editing_at(&v).as_ref(), t))
}

/// A change in the Styles tab, or in the Page panel with no `"visuals"`: `{…, "visuals", "what", "value"}` answers `{"patch", "message"}` ([`look::change`]).
#[wasm_bindgen]
pub fn look_change(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let what = text_at(&v, "what").ok_or("\"what\": what changes")?;
    look::change(&d, &ids_at(&v), what, v.get("value").and_then(Value::as_str).unwrap_or_default(), t).map(answer)
}

/// Moving or resizing `{"visual", "ff", "what", "value"}` answers `{"patch", "message"}` ([`look::place`]).
#[wasm_bindgen]
pub fn look_place(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let id = text_at(&v, "visual").ok_or("\"visual\": the visual to move")?;
    look::place(&d, id, form_factor_at(&v), text_at(&v, "what").unwrap_or("rect"), v.get("value").and_then(Value::as_str).unwrap_or_default(), t).map(answer)
}

/// The theme the CSS editor opens with, for `{"name"?, "visual"?, "save"}`: `{"name", "css", "was"}` ([`look::css_of`]).
#[wasm_bindgen]
pub fn theme_open(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    let e = look::css_of(&d, text_at(&v, "name"), text_at(&v, "visual"), v.get("save").and_then(Value::as_bool).unwrap_or(false));
    Ok(json!({"name": e.name, "css": e.css, "was": e.was}).to_string())
}

/// What `css` has wrong, as the editor shows it ([`look::verdict`]).
#[wasm_bindgen]
pub fn theme_check(lang: &str, css: &str) -> String {
    look::verdict(Texts::of(lang).code, css)
}

/// Saves the theme `"edit"`, a new one worn by `"visuals"` ([`look::save_css`]): `{"patch", "message"}`.
#[wasm_bindgen]
pub fn theme_save(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    look::save_css(&d, &editing_at(&v).ok_or("\"edit\": the theme to save")?, &ids_at(&v), t).map(answer)
}

/// Deletes the insight's own theme `"name"` ([`look::delete_css`]): `{"patch", "message"}`.
#[wasm_bindgen]
pub fn theme_delete(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    look::delete_css(&d, text_at(&v, "name").ok_or("\"name\": the theme to delete")?, t).map(answer)
}

/// A change in the cards: `{"lang", "opened", "catalog", "visual"?, "what", "value", "slot"?, "from"?}` answers `{"patch",
/// "message"}` ([`format::change`]). With no visual, a change of the wells is the new visual's: `{"draft", "message"}`,
/// for the page to keep until its kind is chosen ([`format::change_new`]); any other is the insight's own.
#[wasm_bindgen]
pub fn format_change(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let what = text_at(&v, "what").ok_or("\"what\": what changes")?;
    let value = v.get("value").and_then(Value::as_str).unwrap_or_default();
    let (visual, slot, from) = (text_at(&v, "visual"), text_at(&v, "slot"), text_at(&v, "from"));
    if visual.is_none() && matches!(what, "toggle" | "drop" | "remove" | "up" | "agg") {
        let now = format::target(&d, None, v.get("draft").filter(|x| x.is_object()), text_at(&v, "query")).ok_or(steps::StepTexts::of(t.code).needs_query)?;
        let (draft, message) = format::change_new(&d, now, what, value, slot, from, t)?;
        return Ok(json!({"draft": draft, "message": message}).to_string());
    }
    format::change(&d, visual, what, value, slot, from, t).map(answer)
}

/// The Visual tab for `{"lang", "opened", "catalog", "visuals"?, "query"?, "draft"?}` ([`visuals::pane`]).
#[wasm_bindgen]
pub fn visuals_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let many = ids_at(&v).len();
    if many > 1 {
        let w = |k| look_texts::word(t.code, k);
        return Ok(format!("<h3>{}</h3><p class=\"muted hint\">{}</p>", esc(&w("selected").replacen("{}", &many.to_string(), 1)), esc(w("selected_hint"))));
    }
    Ok(visuals::pane(&d, target_at(&v, &d).as_ref(), t))
}

/// Adds a visual: `{"lang", "opened", "catalog", "page"?, "kind", "query"?, "draft"?}` answers `{"patch", "visual", "title",
/// "needs"}` ([`visuals::drop`]).
#[wasm_bindgen]
pub fn drop_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let kind = text_at(&v, "kind").and_then(visuals::kind_named).ok_or("\"kind\": one of the visuals of the Visuals card")?;
    let dropped = visuals::drop(&d, text_at(&v, "page"), kind, text_at(&v, "query"), v.get("draft").filter(|x| x.is_object()), t)?;
    Ok(json!({
        "patch": dropped.patch,
        "visual": dropped.visual,
        "title": dropped.title,
        "added": t.added.replacen("{}", &dropped.title, 1),
        "needs": dropped.needs,
    })
    .to_string())
}

/// Adding the visual a model planned (T86): `{"lang", "opened", "catalog", "page"?, "plan"}` answers `{"patch", "visual",
/// "added"}` ([`visuals::asked`]).
#[wasm_bindgen]
pub fn asked_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let plan: cobolt_insight::ask::Plan = serde_json::from_value(v["plan"].clone()).map_err(|e| format!("\"plan\": {e}"))?;
    let added = visuals::asked(&d, text_at(&v, "page"), &plan, t)?;
    Ok(json!({ "patch": added.patch, "visual": added.visual, "added": t.added.replacen("{}", &added.title, 1) }).to_string())
}

/// The visual `{"visual"}` as the clipboard carries it ([`visuals::clip`]), for ⌘C / Ctrl+C: `{"clip", "copied"}`.
#[wasm_bindgen]
pub fn copy_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let (title, clip) = visuals::clip(&d, &ids_at(&v))?;
    Ok(json!({ "clip": clip.to_string(), "copied": t.copied.replacen("{}", &title, 1) }).to_string())
}

/// Removing the visual `{"visual"}` ([`visuals::remove`]): `{"patch", "clip", "removed", "cut"}`, the last two the
/// status line's words for Delete and for ⌘X / Ctrl+X.
#[wasm_bindgen]
pub fn remove_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let removed = visuals::remove(&d, &ids_at(&v))?;
    Ok(json!({
        "patch": removed.patch,
        "clip": removed.clip.to_string(),
        "removed": t.visual_removed.replacen("{}", &removed.title, 1),
        "cut": t.cut.replacen("{}", &removed.title, 1),
    })
    .to_string())
}

/// Pasting the clipboard's text `{"clip"}` on page `{"page"}` ([`visuals::paste`]): `{"patch", "visual", "pasted"}`.
#[wasm_bindgen]
pub fn paste_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let clip: Value = serde_json::from_str(v.get("clip").and_then(Value::as_str).unwrap_or("")).map_err(|_| t.paste_nothing.to_string())?;
    let pasted = visuals::paste(&d, text_at(&v, "page"), &clip, t)?;
    Ok(json!({ "patch": pasted.patch, "visual": pasted.visual, "visuals": pasted.visuals, "pasted": t.pasted.replacen("{}", &pasted.title, 1) }).to_string())
}

fn paper_selection(v: &Value) -> paper_edit::Selection {
    let picked = v.get("picked").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    paper_edit::Selection { picked, band: v.get("band").and_then(Value::as_u64).map(|b| b as usize) }
}

/// A paper report page in the band designer, for `{"page", "picked", "band"}`: `{"surface", "rail", "inspector"}` as
/// markup ([`paper`]).
#[wasm_bindgen]
pub fn paper_view(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let page = text_at(&v, "page").ok_or("\"page\": the page to show")?;
    let sel = paper_selection(&v);
    let picked: Vec<&str> = sel.picked.iter().map(String::as_str).collect();
    Ok(json!({
        "surface": paper::surface(&d, page, &picked, sel.band, t)?,
        "rail": paper::rail(&d, page, sel.band, t)?,
        "inspector": paper::inspector(&d, page, &picked, sel.band, t)?,
    })
    .to_string())
}

/// A change of a page ([`paper_edit::change`]): `{"page", "picked", "band", "what", "value", "i"}` answers `{"patch",
/// "message", "picked", "band"}`.
#[wasm_bindgen]
pub fn paper_change(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
    Ok(paper_edit::change(&d, s("page"), &paper_selection(&v), s("what"), s("value"), s("i"), t)?.json().to_string())
}

/// The elements selected as the clipboard carries them: `{"clip", "copied"}`.
#[wasm_bindgen]
pub fn paper_copy(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let (n, clip) = paper_edit::clip(&d, text_at(&v, "page").unwrap_or_default(), &paper_selection(&v).picked)?;
    Ok(json!({ "clip": clip.to_string(), "copied": paper_texts::word(t.code, "copied").replacen("{}", &n.to_string(), 1) }).to_string())
}

/// Adds a page: `{"kind", "query"?}`, the kind `dashboard` or a paper template, answers `{"patch", "message", "page"}`.
#[wasm_bindgen]
pub fn page_add(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let (made, page) = paper_edit::add_page(&d, text_at(&v, "kind").unwrap_or("dashboard"), text_at(&v, "query"), t)?;
    let mut out = made.json();
    out["page"] = json!(page);
    Ok(out.to_string())
}

/// The map a map visual should draw, for `{"lang", "opened", "catalog", "visual", "answer"}` with the visual's answer: its
/// key when none was chosen and one other than the world knows its places, else nothing.
#[wasm_bindgen]
pub fn map_for(arg: &str) -> Result<String, String> {
    use cobolt_insight::maps::{fitting, pack::WORLD};
    let (v, _, d) = argument(arg)?;
    let visual = d.insight.pages.iter().flat_map(|p| &p.visuals).find(|x| Some(x.id.as_str()) == text_at(&v, "visual"));
    let Some(dim) = visual.filter(|x| x.kind == cobolt_insight::model::VisualKind::Map && x.map.is_none() && d.read_only.is_none()).and_then(|x| x.dim.as_ref()) else { return Ok(String::new()) };
    let list = |k: &str| v["answer"][k].as_array().cloned().unwrap_or_default();
    let Some(at) = list("columns").iter().position(|c| c.as_str().is_some_and(|c| c.eq_ignore_ascii_case(dim))) else { return Ok(String::new()) };
    let values: std::collections::BTreeSet<String> = list("rows").iter().map(|r| r[at].as_str().map_or_else(|| r[at].to_string(), str::to_string)).collect();
    Ok(fitting(&values.into_iter().collect::<Vec<_>>(), &d.insight.maps).filter(|k| k != WORLD).unwrap_or_default())
}

/// The canvas's player document for `{"lang", "opened", "catalog"}` ([`canvas::document`]), with the
/// texts the page shows around the part.
#[wasm_bindgen]
pub fn canvas_doc(arg: &str) -> Result<String, String> {
    let (_, t, d) = argument(arg)?;
    let mut out = canvas::document(&d, t)?;
    out["emptyText"] = json!(t.empty_page);
    out["newOn"] = json!(design_texts::word(t.code, "new_on"));
    out["manyHint"] = json!(look_texts::word(t.code, "selected_hint"));
    // §4.2: each form factor has its own layout; the canvas shows the one chosen, Desktop first.
    out["formFactors"] = json!([
        {"id": "desktop", "name": t.ff_desktop},
        {"id": "tablet", "name": t.ff_tablet},
        {"id": "phone", "name": t.ff_phone},
    ]);
    out["formFactorLabel"] = json!(t.form_factor);
    // The device frame's caption (T45): `Desktop · {}-column grid`, its columns filled in by the page from
    // the part's layout.
    out["gridCaption"] = json!({
        "desktop": t.cap_grid.replacen("{}", t.ff_desktop, 1),
        "tablet": t.cap_grid.replacen("{}", t.ff_tablet, 1),
        "phone": t.cap_grid.replacen("{}", t.ff_phone, 1),
    });
    // Preview's filter bar (T55): what a reader selected, as the published page shows it.
    out["filtersLabel"] = json!(t.filters);
    out["clearChip"] = json!(t.clear_chip);
    out["turnWords"] = json!({ "turn": t.turn_hint, "keys": t.turn_keys });
    // The insight's own filters (spec 124 T7), whose bar the part writes in the Studio's language.
    out["barWords"] = filters::FilterTexts::of(t.code).bar();
    out["paperWords"] = json!({ "sheet": t.sheet_one, "sheets": t.sheet_many, "print": t.print_pdf, "problems": t.sheet_problems, "row": t.sheet_row });
    Ok(out.to_string())
}

/// The Studio's markup (spec 117 §4.2, T45, T47): the title bar, the Design step's cards in the order they are used
/// (1 Data, 2 Field wells, 3 Visuals with its Visual and Styles tabs; operator, 2026-12-24) and the stage (the pages, the
/// canvas in its device frame), with the Ask bar and the state strip as icons in the title bar's toolbar (operator,
/// 2026-12-14). What this version does not have yet is shown disabled, its reason in its title (operator, 2026-12-12). Each
/// card can be folded and resized by the splitter beside it, and the title bar hides or shows them all (T47; the page
/// keeps it). Every value from the session is escaped.
pub fn markup(s: &Session) -> String {
    let t = Texts::of(&s.lang);
    let mut out = String::new();
    out.push_str("<header class=\"top glass\">");
    out.push_str(&later_button("btn sm ide", &format!("{}{}", icons::icon("back"), esc(t.ide)), t.ide, t));
    out.push_str(&format!(
        "<div class=\"brand\"><span class=\"logo\">{}</span><div><b>{}</b><small>{}</small></div></div>",
        icons::icon("logo"),
        esc(t.title),
        esc(&s.project)
    ));
    let Some(i) = &s.insight else {
        if s.flow.is_some() {
            return data_only(s, t, out);
        }
        out.push_str(&format!("<span class=\"name none\">{}</span></header>", esc(t.choose)));
        out.push_str("<main class=\"picker glass\"><ul>");
        for i in &s.insights {
            out.push_str(&format!(
                "<li><a href=\"#insight={}\">{}</a> <span class=\"st st-{}\">{}</span></li>",
                esc(&i.id),
                esc(&i.name),
                esc(&i.state),
                esc(t.state(&i.state))
            ));
        }
        if s.insights.is_empty() {
            out.push_str(&format!("<li class=\"empty\">{}</li>", esc(t.no_insights)));
        }
        out.push_str("</ul>");
        // The project's flows (spec 118 R11): each opens the Data mode on it.
        if !s.flows.is_empty() {
            let ft = flow_texts::FlowTexts::of(t.code);
            out.push_str(&format!("<h2>{}</h2><ul>", esc(ft.flows)));
            for f in &s.flows {
                let label = if f.label.trim().is_empty() { &f.name } else { &f.label };
                out.push_str(&format!("<li><a href=\"#flow={}\">{}</a> <code>{}</code></li>", esc(&f.name), esc(label), esc(&f.name)));
            }
            out.push_str("</ul>");
        }
        out.push_str("</main>");
        return out;
    };
    out.push_str(&format!("<span class=\"name\">{}</span>", esc(&i.name)));
    out.push_str(&format!("<span class=\"st st-{}\">{}</span>", esc(&i.state), esc(t.state(&i.state))));
    if let Some(v) = i.live {
        out.push_str(&format!("<span class=\"st st-live\">{} v{v}</span>", esc(t.live)));
    }
    if i.read_only() {
        out.push_str(&format!("<span class=\"st st-readonly\">{}{}</span>", icons::icon("lock"), esc(t.read_only)));
    }
    // The operator's three steps, then Preview (spec 124 R1); the page moves to the step the insight opens on.
    out.push_str(&steps::bar(steps::StepTexts::of(t.code), t.preview, "design"));
    out.push_str(&format!("<div class=\"seg ffs\" role=\"group\" aria-label=\"{}\">", esc(t.form_factor)));
    for (id, name) in [("desktop", t.ff_desktop), ("tablet", t.ff_tablet), ("phone", t.ff_phone)] {
        out.push_str(&format!(
            "<button type=\"button\" class=\"ff{}\" data-ff=\"{id}\" aria-pressed=\"{}\" title=\"{}\">{}<span>{}</span></button>",
            if id == "desktop" { " on" } else { "" },
            id == "desktop",
            esc(name),
            icons::icon(id),
            esc(name)
        ));
    }
    // Paper: a paper report page at true size, or the sheets a dashboard page prints on.
    out.push_str(&format!("<button type=\"button\" class=\"ff\" data-ff=\"paper\" aria-pressed=\"false\" title=\"{0}\">{1}<span>{0}</span></button>", esc(t.paper), icons::icon("paper")));
    out.push_str("</div><span class=\"sp\"></span>");
    out.push_str(&format!(
        "<label class=\"who\" title=\"{}\"><span class=\"av\" aria-hidden=\"true\">DV</span><span class=\"vh\">{}</span><select disabled><option>{}</option></select></label>",
        esc(&format!("{} — {}", t.viewing_as, t.later)),
        esc(t.viewing_as),
        esc(t.as_dev_rows)
    ));
    // The published versions and what differs between them (M15), in a panel under its button.
    out.push_str(&format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"btn\" data-tool=\"versions\" aria-expanded=\"false\" aria-controls=\"versions-pop\">{}<span>{}</span></button><div class=\"tool-pop vpop glass\" id=\"versions-pop\" role=\"region\" aria-label=\"{1}\" hidden></div></span>",
        icons::icon("versions"),
        esc(t.versions)
    ));
    for (icon, label) in [("export", t.export), ("share", t.share)] {
        out.push_str(&later_button("btn", &format!("{}<span>{}</span>", icons::icon(icon), esc(label)), label, t));
    }
    // Publish, as the IDE's own: its panel under its button. A read-only insight has nothing to publish.
    out.push_str(&format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"btn pri\" data-tool=\"publish\" aria-expanded=\"false\" aria-controls=\"publish-pop\"{2}>{0}<span>{1}</span></button><div class=\"tool-pop vpop ppub glass\" id=\"publish-pop\" role=\"region\" aria-label=\"{1}\" hidden></div></span>",
        icons::icon("publish"),
        esc(t.publish),
        if i.read_only() { format!(" disabled title=\"{}\"", esc(t.read_only)) } else { String::new() }
    ));
    if !i.read_only() {
        out.push_str(&format!(
            "<button type=\"button\" class=\"ib\" data-action=\"undo\" title=\"{0}\" aria-label=\"{0}\" disabled>{1}</button><button type=\"button\" class=\"ib\" data-action=\"redo\" title=\"{2}\" aria-label=\"{2}\" disabled>{3}</button>",
            esc(t.undo),
            icons::icon("undo"),
            esc(t.redo),
            icons::icon("redo")
        ));
    }
    // One button for the cards: hides them all, or shows them again.
    let dw = |k| esc(design_texts::word(t.code, k));
    out.push_str(&format!(
        "<span class=\"vsep\"></span><button type=\"button\" class=\"btn pane-t\" data-toggle=\"all\" aria-pressed=\"true\" title=\"{0}\" aria-label=\"{0}\" data-hide=\"{0}\" data-show=\"{1}\">{2}<span>{0}</span></button>",
        dw("hide_panels"),
        dw("show_panels"),
        icons::icon("pane-left")
    ));
    // The toolbar (operator, 2026-12-14): what the Ask bar and the state strip held above the page, as icons with
    // their tooltips, so the page keeps the height. Ask (T86) opens its box under its icon; the state icon says the
    // insight's state in words, in its tooltip and, when clicked, in a popover under it.
    let (state_icon, state_text) = match (i.state.as_str(), i.live) {
        ("archived" | "removed", _) => ("lock", t.read_only.to_string()),
        ("published", Some(v)) => ("info", t.strip_published.replacen("{}", &v.to_string(), 1)),
        ("edited", Some(v)) => ("info", t.strip_edited.replacen("{}", &v.to_string(), 1)),
        _ => ("info", t.strip_created.to_string()),
    };
    out.push_str(&format!("<span class=\"vsep tools-sep\"></span><div class=\"tools\" role=\"toolbar\" aria-label=\"{}\">", esc(t.toolbar)));
    if !i.read_only() {
        out.push_str(&format!(
            "<span class=\"tool-at\"><button type=\"button\" class=\"ib\" data-tool=\"ask\" aria-expanded=\"false\" aria-controls=\"tool-ask-pop\" title=\"{0}\" aria-label=\"{0}\">{1}</button><div class=\"tool-pop askpop glass\" id=\"tool-ask-pop\" role=\"region\" aria-label=\"{0}\" hidden><textarea rows=\"2\" maxlength=\"1000\" aria-label=\"{0}\" placeholder=\"{2}\"></textarea><div class=\"row\"><button type=\"button\" class=\"btn pri\" data-action=\"ask\">{3}</button><span role=\"status\" data-busy=\"{4}\"></span></div><p class=\"muted hint\">{5}</p></div></span>",
            esc(t.ask_hint),
            icons::icon("spark"),
            dw("ask_example"),
            dw("ask_do"),
            dw("ask_busy"),
            dw("ask_told")
        ));
    }
    out.push_str(&format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"ib tool-state{}\" data-tool=\"state\" aria-expanded=\"false\" aria-controls=\"tool-state-pop\" title=\"{1}\" aria-label=\"{1}\">{2}</button><span class=\"tool-pop glass\" id=\"tool-state-pop\" role=\"note\" hidden>{1}</span></span>",
        if i.read_only() { " ro" } else { "" },
        esc(&state_text),
        icons::icon(state_icon)
    ));
    out.push_str("</div></header>");

    out.push_str("<div class=\"main\">");
    // The cards, in the order they are used: the data, what is chosen of it, and how it is drawn. On a paper report page the
    // first two hold its elements and the settings of what is selected.
    let elements = paper_texts::word(t.code, "elements");
    out.push_str(&card(1, "data", t.data, Some(elements), "", t));
    out.push_str(&format!("<div class=\"pane queries\" data-pane=\"queries\" aria-label=\"{}\"></div></section>", esc(t.data)));
    out.push_str(&splitter("data", t));
    out.push_str(&card(2, "wells", t.wells, Some(t.format), "", t));
    out.push_str(&format!("<div class=\"pane format\" data-pane=\"format\" aria-label=\"{}\"><div class=\"fmt-body\"></div></div></section>", esc(t.wells)));
    out.push_str(&splitter("wells", t));
    let tabs = format!(
        "<nav class=\"tabs\" role=\"tablist\">{}{}</nav>",
        tab("visual", "visuals", design_texts::word(t.code, "tab_visual"), true),
        tab("style", "templates", design_texts::word(t.code, "tab_styles"), false)
    );
    out.push_str(&card(3, "visuals", t.visuals, None, &tabs, t));
    out.push_str(&format!("<div class=\"pane visuals\" data-pane=\"visual\" role=\"tabpanel\" aria-label=\"{}\"></div>", dw("tab_visual")));
    out.push_str(&format!("<div class=\"pane style\" data-pane=\"style\" role=\"tabpanel\" aria-label=\"{}\" hidden></div></section>", dw("tab_styles")));
    out.push_str(&splitter("visuals", t));

    // The insight, on the right: the rest of the width.
    out.push_str("<section class=\"stage\">");
    out.push_str(&format!(
        "<div class=\"ctx glass\"><nav class=\"pgs\" aria-label=\"{}\"></nav>{}{}<span class=\"sp\"></span><span class=\"status\" role=\"status\"></span><span class=\"rls\">{}</span></div>",
        esc(t.pages),
        add_page(i.read_only(), t),
        page_button(t),
        esc(t.your_access)
    ));
    out.push_str(&format!(
        "<div class=\"stagerow\"><aside class=\"fside pr-insight-side\" hidden></aside><div class=\"viewport\"><div class=\"device\" data-ff=\"desktop\"><div class=\"dev-cap\"><span class=\"cap-grid\"></span><span>{}</span></div><section class=\"screen canvas\" aria-label=\"{}\"></section>{}</div></div></div>",
        esc(t.cap_player),
        esc(t.canvas),
        // Where the next visual goes: a click leaves the one selected and starts a new one.
        match i.read_only() {
            true => String::new(),
            false => format!(
                "<button type=\"button\" class=\"newv\" data-action=\"new-visual\">{}<b>{}</b><small>{} {} → {} → {}</small></button>",
                icons::icon("plus"),
                dw("new_visual"),
                dw("new_here"),
                esc(t.data),
                esc(t.wells),
                esc(t.visuals)
            ),
        }
    ));
    out.push_str("</section>");
    out.push_str("</div>");
    // The Data mode's stage (spec 118 T15), drawn by the page with [`flow_stage`] while the mode is on, and the Data
    // step's (spec 124 T5), drawn with [`sources_stage`].
    out.push_str("<div class=\"fhost\" hidden></div><div class=\"shost\" hidden></div>");
    out
}

/// The Studio opened on a flow with no insight (spec 118 R11): the title bar with the modes, Design and Preview
/// disabled with the reason, and the Data mode's stage, which the page draws with [`flow_stage`]. `out` holds the
/// title bar's start.
fn data_only(s: &Session, t: &'static Texts, mut out: String) -> String {
    let ft = flow_texts::FlowTexts::of(t.code);
    let st = steps::StepTexts::of(t.code);
    let name = s.flow.as_deref().unwrap_or_default();
    let label = s.flows.iter().find(|f| f.name == name).map(|f| f.label.as_str()).filter(|l| !l.trim().is_empty()).unwrap_or(name);
    out.push_str(&format!("<span class=\"name\">{}</span>", esc(label)));
    out.push_str(&format!(
        "<div class=\"seg modes\" role=\"group\" aria-label=\"{0}\"><button type=\"button\" class=\"on\" data-mode=\"data\" aria-pressed=\"true\">{0}</button><button type=\"button\" data-mode=\"design\" aria-pressed=\"false\" disabled title=\"{3}\">{1}</button><button type=\"button\" data-mode=\"preview\" aria-pressed=\"false\" disabled title=\"{3}\">{2}</button></div>",
        esc(st.queries),
        esc(st.visuals),
        esc(t.preview),
        esc(ft.needs_insight)
    ));
    out.push_str("<span class=\"sp\"></span><span class=\"status\" role=\"status\"></span>");
    out.push_str(&format!(
        "<button type=\"button\" class=\"ib\" data-action=\"undo\" title=\"{0}\" aria-label=\"{0}\" disabled>{1}</button><button type=\"button\" class=\"ib\" data-action=\"redo\" title=\"{2}\" aria-label=\"{2}\" disabled>{3}</button>",
        esc(t.undo),
        icons::icon("undo"),
        esc(t.redo),
        icons::icon("redo")
    ));
    out.push_str("</header>");
    out.push_str("<div class=\"fhost data-only\"></div>");
    out
}

/// The JSON argument of the Data mode's functions.
fn flow_arg(arg: &str) -> Result<Value, String> {
    let mut v: Value = serde_json::from_str(arg).map_err(|e| format!("the argument is not JSON: {e}"))?;
    // The parameters of the insight the query is opened from: its formulas may read them ([`parameters::known`]).
    let parameters = v["parameters"].take();
    if let Some(opened) = v["flow"].as_object_mut() {
        opened.insert("insightParameters".into(), parameters);
    }
    Ok(v)
}

/// The Data mode's stage for `{"lang", "flows", "flow", "selected", "edge"}` ([`flows::stage`]).
#[wasm_bindgen]
pub fn flow_stage(arg: &str) -> Result<String, String> {
    Ok(flows::stage(&flow_arg(arg)?))
}

/// The *Versions* panel ([`versions::panel`]).
#[wasm_bindgen]
pub fn versions_panel(arg: &str) -> Result<String, String> {
    versions::panel(arg)
}

/// The *Publish* panel ([`publish::panel`]).
#[wasm_bindgen]
pub fn publish_panel(arg: &str) -> Result<String, String> {
    publish::panel(arg)
}

/// The comparison the *Versions* panel opens on ([`versions::first_comparison`]).
#[wasm_bindgen]
pub fn versions_first(arg: &str) -> Result<String, String> {
    versions::first_comparison(arg)
}

/// The filters' panel for `{"lang", "opened", "catalog", "open", "adding", "offers"}` ([`filters::pane`]).
#[wasm_bindgen]
pub fn filter_panel(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let shown = serde_json::from_value(v).map_err(|e| e.to_string())?;
    Ok(filters::pane(&d, &shown, filters::FilterTexts::of(t.code)))
}

/// Adds a filter to the insight: `{"lang", "opened", "catalog", "field"}` answers `{"patch", "filter", "message"}` ([`filters::add`]).
#[wasm_bindgen]
pub fn filter_add(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    filters::add(&d, text_at(&v, "field").unwrap_or_default(), filters::FilterTexts::of(t.code)).map(|a| a.to_string())
}

/// Changes a filter: `{…, "filter", "what", "value"}` answers `{"patch", "filter"}` ([`filters::set`]).
#[wasm_bindgen]
pub fn filter_set(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::set(&d, text_at(&v, "filter").unwrap_or_default(), text_at(&v, "what").unwrap_or_default(), v["value"].as_str().unwrap_or_default()).map(|a| a.to_string())
}

/// Moves a filter one place: `{…, "filter", "way"}`, the way `up` or `down` ([`filters::moved`]).
#[wasm_bindgen]
pub fn filter_move(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::moved(&d, text_at(&v, "filter").unwrap_or_default(), text_at(&v, "way") == Some("up")).map(|a| a.to_string())
}

/// Puts the filters where readers get them: `{…, "at"}` ([`filters::place`]).
#[wasm_bindgen]
pub fn filter_place(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::place(&d, text_at(&v, "at").unwrap_or_default()).map(|a| a.to_string())
}

/// Removes a filter: `{…, "filter"}` answers `{"patch", "filter": "", "message"}`.
#[wasm_bindgen]
pub fn filter_remove(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    filters::remove(&d, text_at(&v, "filter").unwrap_or_default(), filters::FilterTexts::of(t.code)).map(|a| a.to_string())
}

/// Adds a parameter to the insight: `{"lang", "opened", "catalog"}` answers `{"patch", "param", "message"}` ([`parameters::add`]).
#[wasm_bindgen]
pub fn param_add(arg: &str) -> Result<String, String> {
    let (_, t, d) = argument(arg)?;
    Ok(parameters::add(&d, parameters::ParamTexts::of(t.code)).to_string())
}

/// Changes or removes a parameter: `{…, "param", "what", "value"}` answers `{"patch", "param", "message"}` ([`parameters::set`]).
#[wasm_bindgen]
pub fn param_set(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    parameters::set(&d, text_at(&v, "param").unwrap_or_default(), text_at(&v, "what").unwrap_or_default(), v["value"].as_str().unwrap_or_default(), parameters::ParamTexts::of(t.code)).map(|a| a.to_string())
}

/// Links a filter to a parameter: `{…, "filter", "part", "value"}` answers `{"patch", "filter", "message"}` ([`parameters::set_link`]).
#[wasm_bindgen]
pub fn param_link(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let (filter, part) = (text_at(&v, "filter").unwrap_or_default(), text_at(&v, "part").unwrap_or_default());
    parameters::set_link(&d, &filters::fields(&d), filter, part, v["value"].as_str().unwrap_or_default(), parameters::ParamTexts::of(t.code)).map(|a| a.to_string())
}

/// A step's rows for `{"lang", "preview"}` ([`flows::preview_grid`]).
#[wasm_bindgen]
pub fn flow_preview(arg: &str) -> Result<String, String> {
    Ok(flows::preview_grid(&flow_arg(arg)?))
}

/// A step added: `{"flow", "kind", "source"?, "after"?}` answers `{"id", "patch"}` ([`flows::add`]).
#[wasm_bindgen]
pub fn flow_add(arg: &str) -> Result<String, String> {
    flows::add(&flow_arg(arg)?).map(|v| v.to_string())
}

/// A connection made: `{"lang", "flow", "from", "to"}` answers `{"patch"}` ([`flows::connect`]).
#[wasm_bindgen]
pub fn flow_connect(arg: &str) -> Result<String, String> {
    flows::connect(&flow_arg(arg)?).map(|v| v.to_string())
}

/// A step moved: `{"flow", "id", "x", "y"}` answers `{"patch"}` ([`flows::move_to`]).
#[wasm_bindgen]
pub fn flow_move(arg: &str) -> Result<String, String> {
    flows::move_to(&flow_arg(arg)?).map(|v| v.to_string())
}

/// A step deleted: `{"flow", "id"}` answers `{"patch"}` ([`flows::remove`]).
#[wasm_bindgen]
pub fn flow_remove(arg: &str) -> Result<String, String> {
    flows::remove(&flow_arg(arg)?).map(|v| v.to_string())
}

/// A step's setting changed: `{"lang", "flow", "id", "what", "value", "at"?, "column"?, "checked"?}` answers
/// `{"patch", "id"}` ([`flow_settings::set`]).
#[wasm_bindgen]
pub fn flow_set(arg: &str) -> Result<String, String> {
    flow_settings::set(&flow_arg(arg)?).map(|v| v.to_string())
}

/// A formula as it is typed: `{"lang", "flow", "id", "at"?, "formula"}` answers `{"ok", "text"}`
/// ([`flow_settings::formula_check`]).
#[wasm_bindgen]
pub fn flow_formula(arg: &str) -> Result<String, String> {
    Ok(flow_settings::formula_check(&flow_arg(arg)?).to_string())
}

/// A connection deleted: `{"flow", "edge"}` answers `{"patch"}` ([`flows::unlink`]).
#[wasm_bindgen]
pub fn flow_unlink(arg: &str) -> Result<String, String> {
    flows::unlink(&flow_arg(arg)?).map(|v| v.to_string())
}

/// The splitter on a card's right edge (T47): dragged, or moved with the arrow keys, it sets the card's width.
fn splitter(card: &str, t: &Texts) -> String {
    format!(
        "<div class=\"split\" data-split=\"{card}\" role=\"separator\" aria-orientation=\"vertical\" tabindex=\"0\" title=\"{0}\" aria-label=\"{0}\"></div>",
        esc(t.resize)
    )
}

/// The start of a card of the Design step: its place in the order, its title, and its chevron, which folds it to a strip
/// that keeps both (T48). `paper` is its title on a paper report page; `more` is what follows the head.
fn card(n: u32, id: &str, title: &str, paper: Option<&str>, more: &str, t: &Texts) -> String {
    let fold = design_texts::word(t.code, "fold").replacen("{}", title, 1);
    format!(
        "<section class=\"card glass\" data-card=\"{id}\" aria-label=\"{1}\"><div class=\"chead\"><span class=\"num\" aria-hidden=\"true\">{n}</span><h2>{1}</h2>{2}<button type=\"button\" class=\"ib fold\" data-toggle=\"{id}\" aria-expanded=\"true\" title=\"{0}\" aria-label=\"{0}\">{3}</button></div>{more}",
        esc(&fold),
        esc(title),
        paper.map_or(String::new(), |p| format!("<h2 class=\"on-paper\">{}</h2>", esc(p))),
        icons::icon("chev")
    )
}

/// A tab of the Visuals card.
fn tab(id: &str, icon: &str, label: &str, on: bool) -> String {
    format!(
        "<button type=\"button\" class=\"itab{}\" data-itab=\"{id}\" role=\"tab\" aria-selected=\"{on}\" title=\"{2}\">{1}<span>{2}</span></button>",
        if on { " on" } else { "" },
        icons::icon(icon),
        esc(label)
    )
}

/// The Page button beside the page tabs, and its panel, which the page fills with [`page_pane`].
fn page_button(t: &Texts) -> String {
    format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"pg page-t\" data-tool=\"page\" aria-expanded=\"false\" aria-controls=\"page-pop\" title=\"{0}\">{1}<span>{2}</span></button><div class=\"tool-pop ppop glass page-look\" id=\"page-pop\" role=\"region\" aria-label=\"{0}\" hidden></div></span>",
        esc(design_texts::word(t.code, "page_title")),
        icons::icon("page"),
        esc(paper_texts::word(t.code, "page"))
    )
}

/// The + after the page tabs, and its menu: a dashboard page, and the paper templates (§12.8), the blank one first.
fn add_page(read_only: bool, t: &Texts) -> String {
    let item = |kind: &str, icon: &str, key: &'static str| {
        format!("<button type=\"button\" role=\"menuitem\" data-addpage=\"{kind}\">{}<span>{}</span></button>", icons::icon(icon), esc(paper_texts::word(t.code, key)))
    };
    let paper: String = paper_templates::TEMPLATES.iter().map(|key| item(key, "paper", if *key == "tpl_blank" { "paper_page" } else { key })).collect();
    format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"pg add\" data-tool=\"addpage\" aria-haspopup=\"menu\" aria-expanded=\"false\" aria-controls=\"addpage-pop\" title=\"{0}\" aria-label=\"{0}\"{1}>{2}</button><div class=\"tool-pop menu glass\" id=\"addpage-pop\" role=\"menu\" aria-label=\"{0}\" hidden>{3}<p class=\"cap\">{4}</p>{paper}</div></span>",
        esc(t.add_page),
        if read_only { " disabled" } else { "" },
        icons::icon("plus"),
        item("dashboard", "visuals", "dashboard_page"),
        esc(paper_texts::word(t.code, "templates")),
    )
}

/// A button of a feature this version does not have yet. `inner` is markup already escaped.
fn later_button(class: &str, inner: &str, label: &str, t: &Texts) -> String {
    format!(
        "<button type=\"button\" class=\"{class} later\" disabled aria-disabled=\"true\" title=\"{}\">{inner}</button>",
        esc(&format!("{label} — {}", t.later))
    )
}

/// Text for HTML: `& < > " '` escaped.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(lang: &str, state: &str) -> String {
        format!(
            r#"{{"project":"PowerInsights","lang":"{lang}","insight":{{"id":"sales","name":"Sales <2026>","state":"{state}","live":2}},"insights":[]}}"#
        )
    }

    /// Spec 118 R11: opened on a query with no insight, the Studio is its Queries step, Design and Preview disabled with
    /// the reason; the list without either names the project's queries beside its insights, each opening that step.
    #[test]
    fn a_flow_opens_the_data_mode_alone_and_the_list_names_the_flows() {
        let alone = shell(r#"{"project":"P","lang":"en","insight":null,"flow":"clean_sales","flows":[{"name":"clean_sales","label":"Clean <sales>"}],"insights":[]}"#).unwrap();
        assert!(alone.contains("<span class=\"name\">Clean &lt;sales&gt;</span>"), "{alone}");
        assert!(alone.contains("data-mode=\"design\" aria-pressed=\"false\" disabled title=\"The Design and Preview steps work on an insight"), "{alone}");
        assert!(alone.contains("class=\"on\" data-mode=\"data\" aria-pressed=\"true\">Queries<"), "{alone}");
        assert!(alone.contains("<div class=\"fhost data-only\"></div>") && alone.contains("class=\"status\""), "{alone}");
        assert!(!alone.contains("class=\"main\"") && !alone.contains("picker"), "no insight's cards, and not the list");
        for l in ["es", "pt", "ja", "zh", "fr"] {
            let t = shell(&format!(r#"{{"project":"P","lang":"{l}","flow":"f","flows":[{{"name":"f"}}],"insights":[]}}"#)).unwrap();
            assert!(t.contains(&esc(flow_texts::FlowTexts::of(l).needs_insight)) && t.contains("<span class=\"name\">f</span>"), "{l}: the name stands for an empty label");
        }
        let list = shell(r#"{"project":"P","lang":"en","insight":null,"flows":[{"name":"clean_sales","label":"Clean sales"}],"insights":[{"id":"a","name":"A","state":"created"}]}"#).unwrap();
        assert!(list.contains("<h2>Queries</h2><ul><li><a href=\"#flow=clean_sales\">Clean sales</a> <code>clean_sales</code></li></ul>"), "{list}");
        let none = shell(r#"{"project":"P","lang":"en","insights":[]}"#).unwrap();
        assert!(!none.contains("<h2>"), "no flows, no heading");
    }

    /// The shell in the IDE's language, the insight's name escaped, its state and live version.
    #[test]
    fn the_shell_speaks_the_ides_language_and_escapes_what_it_shows() {
        let en = shell(&session("en", "published")).unwrap();
        assert!(en.contains("<b>Visual Insight Studio</b>") && en.contains("<small>PowerInsights</small>"));
        assert!(en.contains("Sales &lt;2026&gt;") && !en.contains("<2026>"), "{en}");
        assert!(en.contains("class=\"st st-published\">Published<") && en.contains("class=\"st st-live\">live v2<"), "{en}");
        // The toolbar (operator, 2026-12-14): Ask and the state as icons, each named by its tooltip; nothing above the page.
        let state_icon = "data-tool=\"state\" aria-expanded=\"false\" aria-controls=\"tool-state-pop\" title=\"";
        let at = en.find(state_icon).expect("the state icon");
        assert!(en[at..].contains("matches v2, which production serves"), "the state in words, in its tooltip");
        assert!(en.contains("id=\"tool-state-pop\" role=\"note\" hidden>") , "and in its popover");
        assert!(en.contains("data-tool=\"ask\" aria-expanded=\"false\" aria-controls=\"tool-ask-pop\" title=\"Ask for a visual in words\""));
        let [tb, ask, st, end] = ["role=\"toolbar\"", "data-tool=\"ask\"", "data-tool=\"state\"", "</header>"].map(|p| en.find(p).unwrap());
        assert!(tb < ask && ask < st && st < end, "the toolbar is the title bar's last part");
        assert!(!en.contains("class=\"ask\"") && !en.contains("class=\"strip"), "no Ask bar or strip above the page");
        // The layout: the title bar, then the three cards in the order they are used, each followed by its splitter (T47) and
        // ending its head with its chevron (T48), and the insight on the right (operator, 2026-12-24).
        let mut last = en.find("<header class=\"top glass\">").expect("the title bar");
        for (n, id, title) in [(1, "data", "Data"), (2, "wells", "Field wells"), (3, "visuals", "Visuals")] {
            for part in [
                format!("<section class=\"card glass\" data-card=\"{id}\" aria-label=\"{title}\">"),
                format!("<span class=\"num\" aria-hidden=\"true\">{n}</span><h2>{title}</h2>"),
                format!("class=\"ib fold\" data-toggle=\"{id}\" aria-expanded=\"true\" title=\"Fold or open {title}\""),
                format!("data-split=\"{id}\" role=\"separator\""),
            ] {
                let at = en.find(&part).unwrap_or_else(|| panic!("{part}: {en}"));
                assert!(at > last, "{part} is in its place");
                last = at;
            }
        }
        assert!(en.find("<section class=\"stage\"").unwrap() > last);
        // The styles are of the visual selected: a tab of the Visuals card, which opens on the kinds.
        for (tab, on) in [("visual", true), ("style", false)] {
            assert!(en.contains(&format!("data-itab=\"{tab}\" role=\"tab\" aria-selected=\"{on}\"")), "{tab}");
        }
        // One button hides the cards or shows them; the page's own look is beside its tabs; the next visual's place is after it.
        assert!(en.contains("data-toggle=\"all\" aria-pressed=\"true\" title=\"Hide panels\"") && en.contains("data-show=\"Show panels\""), "{en}");
        assert!(en.contains("data-tool=\"page\"") && en.contains("class=\"tool-pop ppop glass page-look\""), "{en}");
        assert!(en.contains("data-action=\"new-visual\"") && en.contains("Data → Field wells → Visuals"), "{en}");
        assert!(en.contains("data-mode=\"preview\"") && en.contains("data-ff=\"tablet\""), "Preview and the form factors work");
        assert!(en.contains("data-action=\"undo\" title=\"Undo\" aria-label=\"Undo\" disabled>"), "an editable insight has Undo");
        assert!(!en.contains("st-readonly"));
        // What this version does not have yet is there, disabled, its reason in its title.
        for later in ["Export", "Share"] {
            let title = format!("title=\"{later} — Not in this version yet.\"");
            let at = en.find(&title).unwrap_or_else(|| panic!("{later}: {en}"));
            let tag = &en[en[..at].rfind('<').unwrap()..at];
            assert!(tag.contains(" disabled"), "{later}: {tag}");
        }
        assert!(en.contains("data-tool=\"addpage\"") && en.contains("data-addpage=\"tpl_blank\"") && en.contains("data-addpage=\"tpl_invoice\"") && en.contains("class=\"ff\" data-ff=\"paper\" aria-pressed=\"false\" title=\"Paper\""), "{en}");
        let pt = shell(&session("pt", "archived")).unwrap();
        assert!(pt.contains("<h2>Dados</h2>") && pt.contains("<span>Estilos</span>") && pt.contains(">Arquivado<") && pt.contains(">no ar v2<") && pt.contains("st-readonly"), "{pt}");
        assert!(pt.contains("class=\"ib tool-state ro\""), "a read-only insight's state icon is the lock's");
        assert!(!pt.contains("data-action=\"undo\"") && !pt.contains("new-visual"), "a read-only insight has no Undo and takes no visual");
        assert!(en.contains("data-tool=\"publish\" aria-expanded=\"false\" aria-controls=\"publish-pop\">"), "{en}");
        assert!(pt.contains("aria-controls=\"publish-pop\" disabled title="), "a read-only insight is not published: {pt}");
        let ja = shell(&session("ja", "edited")).unwrap();
        assert!(ja.contains("クエリ") && ja.contains("v2"), "{ja}");
        assert_eq!(lang(&session("zh", "created")), "zh");
        assert_eq!(lang(&session("xx", "created")), "en", "an unknown language is English");
        assert!(shell("{").is_err());
    }

    /// Opened without an insight: the project's insights to choose from.
    #[test]
    fn without_an_insight_the_shell_lists_the_project_s() {
        let s = r#"{"project":"P","lang":"fr","insights":[{"id":"a-1","name":"A \"x\"","state":"created"},{"id":"b","name":"B","state":"removed"}]}"#;
        let fr = shell(s).unwrap();
        assert!(fr.contains("href=\"#insight=a-1\">A &quot;x&quot;</a>"), "{fr}");
        assert!(fr.contains(">Retiré<") && fr.contains(">Choisissez un insight<"), "{fr}");
        assert!(!fr.contains("class=\"main\""));
        let none = shell(r#"{"project":"P","lang":"es","insights":[]}"#).unwrap();
        assert!(none.contains("class=\"empty\""), "{none}");
    }

    /// Every language has every text, and none is empty.
    #[test]
    fn every_language_has_every_text() {
        for code in texts::CODES {
            let t = Texts::of(code);
            assert_eq!(t.code, *code);
            for s in t.all() {
                assert!(!s.trim().is_empty(), "{code}");
            }
            if *code != "en" {
                for (mine, english) in [(t.choose, Texts::of("en").choose), (t.no_insights, Texts::of("en").no_insights), (t.read_only, Texts::of("en").read_only)] {
                    assert_ne!(mine, english, "{code} is translated");
                }
            }
        }
    }
}
