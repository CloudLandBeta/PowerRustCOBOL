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
//! insight and its state, the left rail (Queries, Visuals), the inspector (Format) and the insight on the right.
//! The page then asks `api/insight` and `api/catalog` and fills them: [`queries_pane`] (T34, T47, [`queries`]); the draft is changed through `api/patch`, `api/undo` and `api/redo`
//! (T33). A query is its parts here (tables, joins, fields), never a statement: the IDE answers each so, and writes
//! the text itself (operator rule, 2026-12-11).
//!
//! The Studio holds no secret and opens no connection of its own: everything goes through the API
//! of the IDE that launched it, under the same path.

use serde::Deserialize;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

pub mod canvas;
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

/// The Data step's stage (spec 124 T5) for `{"lang", "opened", "catalog", "table"?, "sample"?, "adding"?}`: the data sources,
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

/// The Queries pane for `{"lang", "opened", "catalog", "query"?}`, `query` the one open
/// ([`queries::pane`]).
#[wasm_bindgen]
pub fn queries_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    Ok(queries::pane(&d, text_at(&v, "query"), t))
}

/// The Format pane for `{"lang", "opened", "catalog", "visual"?}`: the visual's, or the theme's ([`format::pane`]).
#[wasm_bindgen]
pub fn format_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let many = ids_at(&v).len();
    if many > 1 {
        let w = |k| look_texts::word(t.code, k);
        return Ok(format!("<h3>{}</h3><p class=\"muted hint\">{}</p>", esc(&w("selected").replacen("{}", &many.to_string(), 1)), esc(w("selected_hint"))));
    }
    let mut out = format::pane(&d, text_at(&v, "visual"), t);
    // With nothing selected: the theme, then the page's own settings.
    if let (None, Some(page)) = (text_at(&v, "visual"), text_at(&v, "page").and_then(|id| d.insight.pages.iter().find(|p| p.id == id))) {
        out.push_str("<div class=\"fmt look\">");
        paper::page_settings(&mut out, page, t, if d.read_only.is_some() { " disabled" } else { "" });
        out.push_str("</div>");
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

/// The Style tab for `{"lang", "opened", "catalog", "visuals", "ff", "edit"?}` ([`look::pane`]).
#[wasm_bindgen]
pub fn look_pane(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    Ok(look::pane(&d, &ids_at(&v), form_factor_at(&v), editing_at(&v).as_ref(), t))
}

/// A change in the Style tab: `{…, "visuals", "what", "value"}` answers `{"patch", "message"}` ([`look::change`]).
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

/// A change in the Format pane: `{"lang", "opened", "catalog", "visual"?, "what", "value", "slot"?, "from"?}` answers
/// `{"patch", "message"}` ([`format::change`]).
#[wasm_bindgen]
pub fn format_change(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let what = text_at(&v, "what").ok_or("\"what\": what changes")?;
    let value = v.get("value").and_then(Value::as_str).unwrap_or_default();
    let changed = format::change(&d, text_at(&v, "visual"), what, value, text_at(&v, "slot"), text_at(&v, "from"), t)?;
    Ok(json!({"patch": changed.patch, "message": changed.message}).to_string())
}

/// The Visuals pane for `{"lang", "opened", "catalog"}` ([`visuals::pane`]).
#[wasm_bindgen]
pub fn visuals_pane(arg: &str) -> Result<String, String> {
    let (_, t, d) = argument(arg)?;
    Ok(visuals::pane(&d, t))
}

/// Adds a visual: `{"lang", "opened", "catalog", "page"?, "kind"}` answers `{"patch", "visual", "title",
/// "needs"}` ([`visuals::drop`]).
#[wasm_bindgen]
pub fn drop_visual(arg: &str) -> Result<String, String> {
    let (v, t, d) = argument(arg)?;
    let kind = text_at(&v, "kind").and_then(visuals::kind_named).ok_or("\"kind\": one of the visuals of the Visuals pane")?;
    let dropped = visuals::drop(&d, text_at(&v, "page"), kind, text_at(&v, "query"), t)?;
    Ok(json!({
        "patch": dropped.patch,
        "visual": dropped.visual,
        "title": dropped.title,
        "added": t.added.replacen("{}", &dropped.title, 1),
        "needs": dropped.needs,
    })
    .to_string())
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
        "style": paper_texts::word(t.code, "style_hint"),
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

/// The Templates tab ([`paper::templates`]).
#[wasm_bindgen]
pub fn templates_pane(arg: &str) -> Result<String, String> {
    let (_, t, d) = argument(arg)?;
    Ok(paper::templates(&d, t))
}

/// The canvas's player document for `{"lang", "opened", "catalog"}` ([`canvas::document`]), with the
/// texts the page shows around the part.
#[wasm_bindgen]
pub fn canvas_doc(arg: &str) -> Result<String, String> {
    let (_, t, d) = argument(arg)?;
    let mut out = canvas::document(&d, t)?;
    out["emptyText"] = json!(t.empty_page);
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
    // The insight's own filters (spec 124 T7), whose bar the part writes in the Studio's language.
    out["barWords"] = filters::FilterTexts::of(t.code).bar();
    out["paperWords"] = json!({ "sheet": t.sheet_one, "sheets": t.sheet_many, "print": t.print_pdf, "problems": t.sheet_problems, "row": t.sheet_row });
    Ok(out.to_string())
}

/// The Studio's markup (spec 117 §4.2, T45, T47): the title bar, the left rail (Queries, Visuals, Templates, Layers),
/// the inspector (Format, Query, Notes, Code) and the stage (the pages, the canvas in its device frame),
/// with the Ask bar and the state strip as icons in the title bar's toolbar (operator, 2026-12-14). What this version does not
/// have yet is shown disabled, its reason in its title (operator, 2026-12-12). Each rail can be hidden from the
/// title bar and resized by the splitter beside it (T47; the page keeps both). Every value from the session is
/// escaped.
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
    // Paper: a paper report page at true size. A dashboard page has no print layout of its own yet.
    out.push_str(&format!(
        "<button type=\"button\" class=\"ff\" data-ff=\"paper\" data-name=\"{0}\" data-later=\"{1}\" disabled title=\"{1}\">{2}<span>{0}</span></button>",
        esc(t.paper),
        esc(&format!("{} — {}", t.paper, t.later)),
        icons::icon("paper")
    ));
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
    out.push_str(&later_button("btn pri", &format!("{}<span>{}</span>", icons::icon("publish"), esc(t.publish)), t.publish, t));
    if !i.read_only() {
        out.push_str(&format!(
            "<button type=\"button\" class=\"ib\" data-action=\"undo\" title=\"{0}\" aria-label=\"{0}\" disabled>{1}</button><button type=\"button\" class=\"ib\" data-action=\"redo\" title=\"{2}\" aria-label=\"{2}\" disabled>{3}</button>",
            esc(t.undo),
            icons::icon("undo"),
            esc(t.redo),
            icons::icon("redo")
        ));
    }
    // The rails' toggles (T47): pressed while the rail shows.
    out.push_str("<span class=\"vsep\"></span>");
    for (side, icon, label) in [("left", "pane-left", t.pane_left), ("inspector", "pane-inspector", t.pane_inspector)] {
        out.push_str(&format!(
            "<button type=\"button\" class=\"ib pane-t on\" data-toggle=\"{side}\" aria-pressed=\"true\" title=\"{0}\" aria-label=\"{0}\">{1}</button>",
            esc(label),
            icons::icon(icon)
        ));
    }
    // The toolbar (operator, 2026-12-14): what the Ask bar and the state strip held above the page, as icons with
    // their tooltips, so the page keeps the height. Ask is not in this version yet; the state icon says the
    // insight's state in words, in its tooltip and, when clicked, in a popover under it.
    let (state_icon, state_text) = match (i.state.as_str(), i.live) {
        ("archived" | "removed", _) => ("lock", t.read_only.to_string()),
        ("published", Some(v)) => ("info", t.strip_published.replacen("{}", &v.to_string(), 1)),
        ("edited", Some(v)) => ("info", t.strip_edited.replacen("{}", &v.to_string(), 1)),
        _ => ("info", t.strip_created.to_string()),
    };
    out.push_str(&format!("<span class=\"vsep tools-sep\"></span><div class=\"tools\" role=\"toolbar\" aria-label=\"{}\">", esc(t.toolbar)));
    out.push_str(&format!(
        "<button type=\"button\" class=\"ib later\" data-tool=\"ask\" disabled aria-disabled=\"true\" title=\"{0}\" aria-label=\"{0}\">{1}</button>",
        esc(&format!("{} — {}", t.ask_hint, t.later)),
        icons::icon("spark")
    ));
    out.push_str(&format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"ib tool-state{}\" data-tool=\"state\" aria-expanded=\"false\" aria-controls=\"tool-state-pop\" title=\"{1}\" aria-label=\"{1}\">{2}</button><span class=\"tool-pop glass\" id=\"tool-state-pop\" role=\"note\" hidden>{1}</span></span>",
        if i.read_only() { " ro" } else { "" },
        esc(&state_text),
        icons::icon(state_icon)
    ));
    out.push_str("</div></header>");

    out.push_str("<div class=\"main\">");
    // The left rail.
    out.push_str(&format!("<aside class=\"left glass\" aria-label=\"{}\"><div class=\"rhead\"><nav class=\"tabs\" role=\"tablist\">", esc(t.queries)));
    out.push_str(&rail_tab("ltab", "queries", "query", t.queries, false));
    out.push_str(&rail_tab("ltab", "visuals", "visuals", t.visuals, true));
    out.push_str(&rail_tab("ltab", "templates", "templates", t.templates, false));
    out.push_str(&later_tab("layers", t.layers, t));
    out.push_str("</nav>");
    out.push_str(&fold("left", t.pane_left));
    out.push_str("</div>");
    out.push_str(&format!("<div class=\"pane queries\" data-pane=\"queries\" role=\"tabpanel\" aria-label=\"{}\" hidden></div>", esc(t.queries)));
    out.push_str(&format!("<div class=\"pane visuals\" data-pane=\"visuals\" role=\"tabpanel\" aria-label=\"{}\"></div>", esc(t.visuals)));
    out.push_str(&format!("<div class=\"pane templates\" data-pane=\"templates\" role=\"tabpanel\" aria-label=\"{}\" hidden></div>", esc(t.templates)));
    out.push_str("</aside>");
    out.push_str(&splitter("left", t));

    // The inspector, beside the left rail (operator, 2026-12-14): what is picked on the left is worked on next to it.
    out.push_str(&format!("<aside class=\"inspector glass\" aria-label=\"{}\"><div class=\"rhead\"><nav class=\"tabs\" role=\"tablist\">", esc(t.format)));
    out.push_str(&rail_tab("itab", "format", "format", t.format, true));
    out.push_str(&rail_tab("itab", "style", "templates", look_texts::word(t.code, "style"), false));
    out.push_str(&later_tab("notes", t.notes, t));
    out.push_str(&later_tab("code", t.code_tab, t));
    out.push_str("</nav>");
    out.push_str(&fold("inspector", t.pane_inspector));
    out.push_str("</div>");
    out.push_str(&format!("<div class=\"pane format\" data-pane=\"format\" role=\"tabpanel\" aria-label=\"{}\"></div>", esc(t.format)));
    out.push_str(&format!("<div class=\"pane style\" data-pane=\"style\" role=\"tabpanel\" aria-label=\"{}\" hidden></div>", esc(look_texts::word(t.code, "style"))));
    out.push_str("</aside>");
    out.push_str(&splitter("inspector", t));

    // The insight, on the right: the rest of the width.
    out.push_str("<section class=\"stage\">");
    out.push_str(&format!(
        "<div class=\"ctx glass\"><nav class=\"pgs\" aria-label=\"{}\"></nav>{}<span class=\"sp\"></span><span class=\"status\" role=\"status\"></span><span class=\"rls\">{}</span></div>",
        esc(t.pages),
        add_page(i.read_only(), t),
        esc(t.your_access)
    ));
    out.push_str(&format!(
        "<div class=\"viewport\"><div class=\"device\" data-ff=\"desktop\"><div class=\"dev-cap\"><span class=\"cap-grid\"></span><span>{}</span></div><section class=\"screen canvas\" aria-label=\"{}\"></section></div></div>",
        esc(t.cap_player),
        esc(t.canvas)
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
    serde_json::from_str(arg).map_err(|e| format!("the argument is not JSON: {e}"))
}

/// The Data mode's stage for `{"lang", "flows", "flow", "selected", "edge"}` ([`flows::stage`]); with an insight
/// open, `"opened"`, `"catalog"` and `"filter"` too, for its filters.
#[wasm_bindgen]
pub fn flow_stage(arg: &str) -> Result<String, String> {
    Ok(flows::stage(&flow_arg(arg)?))
}

/// The *Versions* panel ([`versions::panel`]).
#[wasm_bindgen]
pub fn versions_panel(arg: &str) -> Result<String, String> {
    versions::panel(arg)
}

/// The comparison the *Versions* panel opens on ([`versions::first_comparison`]).
#[wasm_bindgen]
pub fn versions_first(arg: &str) -> Result<String, String> {
    versions::first_comparison(arg)
}

/// Adds a filter to the insight: `{"lang", "opened", "catalog", "field"}` answers `{"patch", "filter"}` ([`filters::add`]).
#[wasm_bindgen]
pub fn filter_add(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::add(&d, text_at(&v, "field").unwrap_or_default()).map(|a| a.to_string())
}

/// Changes a filter: `{…, "filter", "what", "value"}` answers `{"patch", "filter"}` ([`filters::set`]).
#[wasm_bindgen]
pub fn filter_set(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::set(&d, text_at(&v, "filter").unwrap_or_default(), text_at(&v, "what").unwrap_or_default(), v["value"].as_str().unwrap_or_default()).map(|a| a.to_string())
}

/// Removes a filter: `{…, "filter"}` answers `{"patch", "filter": ""}`.
#[wasm_bindgen]
pub fn filter_remove(arg: &str) -> Result<String, String> {
    let (v, _, d) = argument(arg)?;
    filters::remove(&d, text_at(&v, "filter").unwrap_or_default()).map(|a| a.to_string())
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

/// The splitter on a rail's right edge (T47): dragged, or moved with the arrow keys, it sets the rail's width.
fn splitter(side: &str, t: &Texts) -> String {
    format!(
        "<div class=\"split split-{side}\" data-split=\"{side}\" role=\"separator\" aria-orientation=\"vertical\" tabindex=\"0\" title=\"{0}\" aria-label=\"{0}\"></div>",
        esc(t.resize)
    )
}

/// A rail's own collapse chevron (T48), as the IDE's toolbox and properties pane have: the left rail folds to an
/// icon rail, the inspector to a strip that holds only this button; both fold to the left, toward the window's edge,
/// and the insight takes the width. It flips the same state as the title bar's toggle.
fn fold(side: &str, label: &str) -> String {
    format!(
        "<button type=\"button\" class=\"ib fold\" data-toggle=\"{side}\" aria-pressed=\"true\" title=\"{0}\" aria-label=\"{0}\">{1}</button>",
        esc(label),
        icons::icon("chev")
    )
}

/// A tab of a rail: `kind` is `ltab` (left) or `itab` (the inspector). Its title names it when the rail is folded
/// to icons.
fn rail_tab(kind: &str, id: &str, icon: &str, label: &str, on: bool) -> String {
    format!(
        "<button type=\"button\" class=\"{kind}{}\" data-{kind}=\"{id}\" role=\"tab\" aria-selected=\"{on}\" title=\"{2}\">{1}<span>{2}</span></button>",
        if on { " on" } else { "" },
        icons::icon(icon),
        esc(label)
    )
}

/// The + after the page tabs, and its menu: the two kinds of page.
fn add_page(read_only: bool, t: &Texts) -> String {
    let item = |kind: &str, icon: &str, key: &'static str| {
        format!("<button type=\"button\" role=\"menuitem\" data-addpage=\"{kind}\">{}<span>{}</span></button>", icons::icon(icon), esc(paper_texts::word(t.code, key)))
    };
    format!(
        "<span class=\"tool-at\"><button type=\"button\" class=\"pg add\" data-tool=\"addpage\" aria-haspopup=\"menu\" aria-expanded=\"false\" aria-controls=\"addpage-pop\" title=\"{0}\" aria-label=\"{0}\"{1}>{2}</button><div class=\"tool-pop menu glass\" id=\"addpage-pop\" role=\"menu\" aria-label=\"{0}\" hidden>{3}{4}</div></span>",
        esc(t.add_page),
        if read_only { " disabled" } else { "" },
        icons::icon("plus"),
        item("dashboard", "visuals", "dashboard_page"),
        item("tpl_blank", "paper", "paper_page"),
    )
}

/// A tab of a feature this version does not have yet: shown, disabled, its reason in its title.
fn later_tab(icon: &str, label: &str, t: &Texts) -> String {
    format!(
        "<button type=\"button\" class=\"later\" role=\"tab\" aria-selected=\"false\" aria-disabled=\"true\" disabled title=\"{}\">{}<span>{}</span></button>",
        esc(&format!("{label} — {}", t.later)),
        icons::icon(icon),
        esc(label)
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

    /// Spec 118 R11: opened on a query with no insight, the Studio is its Queries step, Visuals and Preview disabled with
    /// the reason; the list without either names the project's queries beside its insights, each opening that step.
    #[test]
    fn a_flow_opens_the_data_mode_alone_and_the_list_names_the_flows() {
        let alone = shell(r#"{"project":"P","lang":"en","insight":null,"flow":"clean_sales","flows":[{"name":"clean_sales","label":"Clean <sales>"}],"insights":[]}"#).unwrap();
        assert!(alone.contains("<span class=\"name\">Clean &lt;sales&gt;</span>"), "{alone}");
        assert!(alone.contains("data-mode=\"design\" aria-pressed=\"false\" disabled title=\"The Visuals and Preview steps work on an insight"), "{alone}");
        assert!(alone.contains("class=\"on\" data-mode=\"data\" aria-pressed=\"true\">Queries<"), "{alone}");
        assert!(alone.contains("<div class=\"fhost data-only\"></div>") && alone.contains("class=\"status\""), "{alone}");
        assert!(!alone.contains("class=\"main\"") && !alone.contains("picker"), "no insight's rails, and not the list");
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
        assert!(en.contains("data-tool=\"ask\" disabled aria-disabled=\"true\" title=\"Ask for a visual, a dashboard or a printable report — Not in this version yet.\""));
        let [tb, ask, st, end] = ["role=\"toolbar\"", "data-tool=\"ask\"", "data-tool=\"state\"", "</header>"].map(|p| en.find(p).unwrap());
        assert!(tb < ask && ask < st && st < end, "the toolbar is the title bar's last part");
        assert!(!en.contains("class=\"ask") && !en.contains("class=\"strip"), "no Ask bar or strip above the page");
        // The layout: the title bar, then the left rail, the inspector and the insight on the right (T45; operator,
        // 2026-12-14).
        for part in ["<header class=\"top glass\">", "<aside class=\"left glass\"", "<aside class=\"inspector glass\"", "<section class=\"stage\">"] {
            assert!(en.contains(part), "{part}");
        }
        for (rail, tab, label) in [("ltab", "queries", "Queries"), ("ltab", "visuals", "Visuals"), ("ltab", "templates", "Templates"), ("itab", "format", "Format")] {
            assert!(en.contains(&format!("data-{rail}=\"{tab}\" role=\"tab\"")) && en.contains(&format!("<span>{label}</span>")), "{tab}");
        }
        assert!(en.contains("data-mode=\"preview\"") && en.contains("data-ff=\"tablet\""), "Preview and the form factors work");
        assert!(en.contains("data-action=\"undo\" title=\"Undo\" aria-label=\"Undo\" disabled>"), "an editable insight has Undo");
        assert!(!en.contains("st-readonly"));
        // Each rail has its toggle in the title bar, its own chevron (T48) and its splitter (T47).
        for (side, label) in [("left", "Collapse the left pane to icons, or expand it"), ("inspector", "Collapse or expand the inspector")] {
            let toggle = format!("data-toggle=\"{side}\" aria-pressed=\"true\" title=\"{label}\"");
            assert_eq!(en.matches(&toggle).count(), 2, "{side}: the title bar's and the rail's");
            assert!(en.contains(&format!("class=\"ib fold\" {toggle}")), "{side}");
            assert!(en.contains(&format!("data-split=\"{side}\" role=\"separator\"")), "{side}");
        }
        let [l, fl, sl, i, fi, si, st] = [
            "<aside class=\"left",
            "class=\"ib fold\" data-toggle=\"left\"",
            "data-split=\"left\"",
            "<aside class=\"inspector",
            "class=\"ib fold\" data-toggle=\"inspector\"",
            "data-split=\"inspector\"",
            "<section class=\"stage\"",
        ]
        .map(|p| en.find(p).unwrap());
        assert!(l < fl && fl < sl && sl < i && i < fi && fi < si && si < st, "left rail, inspector, insight; each chevron at its rail's end, each splitter on its right edge");
        assert!(en.contains("role=\"tab\" aria-selected=\"true\" title=\"Visuals\">"), "a tab is named on the folded rail");
        // What this version does not have yet is there, disabled, its reason in its title.
        for later in ["Paper", "Export", "Share", "Publish", "Layers", "Notes", "Code"] {
            let title = format!("title=\"{later} — Not in this version yet.\"");
            let at = en.find(&title).unwrap_or_else(|| panic!("{later}: {en}"));
            let tag = &en[en[..at].rfind('<').unwrap()..at];
            assert!(tag.contains(" disabled"), "{later}: {tag}");
        }
        assert!(en.contains("data-tool=\"addpage\"") && en.contains("data-addpage=\"tpl_blank\"") && en.contains("class=\"ff\" data-ff=\"paper\" data-name=\"Paper\""), "{en}");
        let pt = shell(&session("pt", "archived")).unwrap();
        assert!(pt.contains("<span>Consultas</span>") && pt.contains(">Arquivado<") && pt.contains(">no ar v2<") && pt.contains("st-readonly"), "{pt}");
        assert!(pt.contains("class=\"ib tool-state ro\""), "a read-only insight's state icon is the lock's");
        assert!(!pt.contains("data-action=\"undo\""), "a read-only insight has no Undo");
        assert!(pt.contains("title=\"Publicar — Ainda não está nesta versão.\""), "{pt}");
        let ja = shell(&session("ja", "edited")).unwrap();
        assert!(ja.contains("<span>クエリ</span>") && ja.contains("v2"), "{ja}");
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
