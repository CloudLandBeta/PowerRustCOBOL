// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The player's Visual Insights part (spec 117 T21).
//!
//! The player loads it like its other parts (`parts/insight/insight.js`) and calls it with one text
//! and gets one text back:
//! - [`open`] the insight's document (a version's `insight.json`, [`PlayerDoc`]): the part keeps it
//!   and answers its pages;
//! - [`skeleton`] `{"page", "formFactor"}` (or `"width"` in CSS pixels, when the host leaves the form
//!   factor to the page): the page's cards on that form factor's grid, and their markup;
//! - [`requests`] `{"page", "version"}`: the frame each visual sends to `INSIGHT-SERVICE`, in the
//!   shape of every remote call of the player, for the host to send on its connection;
//! - [`answer`] the `RETURNING` group a call answered: its status, message, columns and rows;
//! - [`draw`] one visual from its answer, for its card's size, at one frame of its motion ([`visuals`]);
//! - [`explain`]: what one visual shows, in sentences ([`visuals::explain`]);
//! - [`turn`]: a 3D chart seen from where the reader drags it;
//! - [`select`], [`rise`], [`brush`], [`slice`] and [`clear`]: the viewer's selections and slicers ([`cross`]),
//!   each answering the frames of the visuals they change, the filter bar's chips and a toast;
//! - [`filters`], [`offer`] and [`offered`]: the filter bar's controls, one for each of the insight's filters, and the
//!   values their lists offer ([`bar`]);
//! - [`paper`], [`board`] and [`sheet`]: the sheets of a paper report page ([`paper`](mod@paper)), and of a dashboard
//!   page as it prints ([`board`](mod@board)).
//!
//! The part never opens a connection or holds a token: the host sends the frames, as it sends the
//! module's calls.

pub mod asked;
pub mod backdrop;
pub mod bar;
pub mod board;
pub mod cross;
pub mod export;
pub mod paper;
pub use cobolt_insight_draw as visuals;

use std::cell::RefCell;

use cobolt_insight::layout::cards;
use cobolt_insight::look;
use cobolt_insight::model::{Color, Ease, Enter, FormFactor, Hover, Idle, MarkHover, Style, View3d, Visual, VisualKind};
use cobolt_insight::narrative::{self, Reader};
use cobolt_insight::pivot::Seen;
use cobolt_insight::player::{Answered, PlayerDoc};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

/// An insight the part has open.
pub struct Player {
    doc: PlayerDoc,
    /// The selection and slicers of the page being viewed.
    session: cross::Session,
    /// What the insight's filters offer, by filter, once asked.
    offers: std::collections::BTreeMap<String, bar::Offered>,
    /// The other filters each list was last asked under.
    asking: std::collections::BTreeMap<String, bar::Others>,
    /// The sheets of a paper report page.
    sheets: paper::Sheets,
    /// What the address gives a parameter that does not take it, in sentences for the reader.
    problems: Vec<String>,
    /// How the insight was designed to look, once its reader has looked at it in another theme.
    designed: Option<look::Dress>,
}

impl Player {
    /// Open the document `text`.
    pub fn open(text: &str) -> Result<Player, String> {
        Player::open_on(text, "")
    }

    /// Open the document `text` on the day `now` begins with (`YYYY-MM-DD…`, the reader's clock): what a filter that
    /// follows the calendar starts with. Without a day, such a filter starts with every row.
    pub fn open_on(text: &str, now: &str) -> Result<Player, String> {
        Player::open_with(text, now, &Default::default())
    }

    /// The same, with what the address gives the insight's parameters ([`cobolt_insight::parameters`]).
    pub fn open_with(text: &str, now: &str, given: &cobolt_insight::parameters::Given) -> Result<Player, String> {
        PlayerDoc::from_json(text).map(|mut doc| {
            let problems = doc.give(given);
            Player { session: cross::Session::start(&doc, now), doc, offers: Default::default(), asking: Default::default(), sheets: Default::default(), problems, designed: None }
        }).map_err(|e| e.message)
    }

    /// The insight's name and pages, for the host's page tabs.
    pub fn summary(&self) -> Value {
        let i = &self.doc.insight;
        json!({
            "id": i.id,
            "name": i.name,
            "notes": i.notes,
            "ask": i.ask,
            "problems": self.problems,
            "themes": if i.change_theme { look::Dress::of(&i.theme, &i.pages).offers().into_iter().map(|(name, colors)| json!({ "name": name, "colors": colors })).collect() } else { Vec::new() },
            "export": cobolt_insight::export::Format::listed(&i.export),
            "pages": i.pages.iter().map(|p| json!({ "id": p.id, "name": p.name, "visuals": p.visuals.len(), "paper": p.paper.is_some() })).collect::<Vec<_>>(),
        })
    }

    /// The cards of page `page` on `ff`, and the page's markup: a grid of `ff`'s columns with one
    /// card per visual at its cell.
    pub fn skeleton(&self, page: &str, ff: FormFactor) -> Result<Value, String> {
        self.skeleton_of(page, ff, false)
    }

    /// The same for a page shown as its sheets, whatever kind of page it is: one card, for the sheets.
    pub fn paper_skeleton(&self, page: &str) -> Result<Value, String> {
        self.skeleton_of(page, FormFactor::Desktop, true)
    }

    fn skeleton_of(&self, page: &str, ff: FormFactor, sheets: bool) -> Result<Value, String> {
        let page = self.doc.page(page).map_err(|e| e.message)?;
        let sheets = sheets || page.paper.is_some();
        let placed = if sheets { Vec::new() } else { cards(page, ff) };
        // No style attribute (the host's CSP is `style-src 'self'`): the host places each card and colors the
        // page and the cards from `cards`, `canvas` and `columns` through the CSSOM.
        let theme = &self.doc.insight.theme;
        let canvas = look::canvas(theme);
        let mut html = format!("<div class=\"pr-insight-page{}\" data-page=\"{}\" data-form-factor=\"{}\">", if sheets { " pr-insight-paper" } else { "" }, escape(&page.id), ff.name());
        let mut list = Vec::new();
        for c in &placed {
            let v = c.visual;
            let worn = look::resolve(theme, v.style.as_ref());
            let colors = visuals::Paint::of(theme, v).colors();
            let kind = serde_json::to_value(v.kind).ok().and_then(|k| k.as_str().map(str::to_string)).unwrap_or_default();
            html.push_str(&format!(
                "<section class=\"pr-insight-card\" data-visual=\"{id}\" data-kind=\"{kind}\"><h3 class=\"pr-insight-title\">{title}</h3>{trail}<div class=\"pr-insight-body\"></div></section>",
                trail = cross::trail(&self.doc, v).map(|t| format!("<nav class=\"pr-insight-trail\">{t}</nav>")).unwrap_or_default(),
                id = escape(&v.id),
                title = escape(&v.title),
            ));
            list.push(json!({
                "visual": v.id, "kind": kind, "title": v.title,
                "x": c.cell.x, "y": c.cell.y, "w": c.cell.w, "h": c.cell.h, "flowed": c.flowed,
                "free": c.free,
                "colors": colors,
                "look": card_look(&worn, v),
            }));
        }
        if sheets {
            html.push_str(&paper::card(page));
        }
        html.push_str("</div>");
        // As tall as the lowest card that is off the grid: the grid grows with its own.
        let bottom = placed.iter().filter_map(|c| c.free).map(|f| f.y + f.h).fold(0.0, f64::max);
        let backdrop = backdrop::draw(look::canvas_backdrop(&canvas).as_ref(), &[], "page");
        let (ground, ink) = look::page_colors(&canvas);
        let dark = cobolt_insight::contrast::luminance(ink) > cobolt_insight::contrast::luminance(ground);
        let (ground, ink) = (cobolt_insight::contrast::hex(ground), cobolt_insight::contrast::hex(ink));
        Ok(json!({ "ground": ground, "ink": ink, "dark": dark, "page": page.id, "paper": sheets, "report": page.paper.is_some(), "formFactor": ff.name(), "columns": ff.columns(), "canvas": look::canvas_css(&canvas), "backdrop": backdrop, "bottom": bottom, "cards": list, "html": html }))
    }

    /// What each visual of page `page` sends against `version` (`draft` or a version number): the
    /// call's frame, or why the visual cannot ask yet (a slot left empty in the Studio). The page's
    /// selection and slicers apply, while it is the page being viewed.
    pub fn requests(&self, page: &str, version: &str) -> Result<Value, String> {
        let page = self.doc.page(page).map_err(|e| e.message)?;
        Ok(Value::Array(cross::requests(&self.doc, page, &self.session, version, None)))
    }

    /// The reader goes to page `page` (see [`cross::Session::visit`]).
    pub fn visit(&mut self, page: &str) -> Result<(), String> {
        cross::visit(&mut self.doc, &mut self.session, page)
    }

    /// The reader looks at the insight in the theme `theme`, or, with none, as it was designed.
    pub fn wear(&mut self, theme: Option<&str>) -> Result<(), String> {
        let i = &mut self.doc.insight;
        self.designed.get_or_insert_with(|| look::Dress::of(&i.theme, &i.pages)).wear(&mut i.theme, &mut i.pages, theme)
    }

    /// The filter bar of page `page` (see [`bar`]).
    pub fn filters(&self, page: &str, words: &bar::Words) -> Result<String, String> {
        Ok(bar::markup(&self.doc, &self.session, self.doc.page(page).map_err(|e| e.message)?, &self.offers, words))
    }

    /// The reader's clock, which may have gone past midnight since the page was opened: what *This month* is in the filters.
    pub fn set_clock(&mut self, now: String) {
        self.session.now = now;
    }

    /// The page's filters where the insight puts them: a bar, or a panel and its rail (see [`bar::shown_as`]).
    pub fn filters_shown(&self, page: &str, words: &bar::Words) -> Result<Value, String> {
        Ok(bar::shown_as(&self.doc, &self.session, self.doc.page(page).map_err(|e| e.message)?, &self.offers, words))
    }

    /// The frames that ask what `filter` offers; with `counts`, only how many rows each value of a list, or each bar of a range, has now.
    pub fn offer(&mut self, filter: &str, version: &str, counts: bool) -> Result<Vec<String>, String> {
        let (frames, others) = bar::offer(&self.doc, &self.session, &self.offers, filter, version, counts)?;
        self.asking.insert(filter.to_string(), others);
        Ok(frames)
    }

    /// Keep what `filter` offers, from the answers to the last frames [`Player::offer`] gave for it.
    pub fn offered(&mut self, filter: &str, answers: &[Answered], counts: bool) -> Result<Value, String> {
        let others = self.asking.remove(filter).unwrap_or_default();
        match self.offers.get_mut(filter).filter(|_| counts) {
            Some(kept) => bar::recounted(kept, others, answers),
            None => {
                self.offers.insert(filter.to_string(), bar::offered(&self.doc, filter, others, answers)?);
            }
        }
        Ok(serde_json::json!(self.offers[filter]))
    }

    /// Apply a viewer's gesture on `page` (see [`cross`]).
    pub fn gesture(&mut self, page: &str, version: &str, g: cross::Gesture) -> Result<Value, String> {
        cross::gesture(&mut self.doc, &mut self.session, page, version, g)
    }
}

/// What the host gives card `v` beside its colors (spec 125): CSS properties to set, and how it moves. A card whose
/// look says nothing has no `css`, and moves as every card did: its values grow from zero.
fn card_look(worn: &Style, v: &Visual) -> Value {
    let palette = visuals::palette(worn, v.scheme);
    let series = palette.first().and_then(|c| Color::parse(&cobolt_insight::contrast::hex([c[0], c[1], c[2]]))).expect("a palette has a color");
    let css: serde_json::Map<String, Value> = look::card_css(worn, &series).into_iter().map(|(k, x)| (k.to_string(), json!(x))).collect();
    let still = !v.anim;
    json!({
        "css": css,
        "backdrop": backdrop::draw(worn.backdrop.as_ref(), &worn.colors, &v.id),
        "hover": worn.hover.unwrap_or(Hover::None).name(),
        "markHover": worn.mark_hover.unwrap_or(MarkHover::None).name(),
        "enter": if still { Enter::None } else { worn.enter.unwrap_or(Enter::Grow) }.name(),
        "ms": worn.enter_ms.unwrap_or(ENTER_MS),
        "ease": worn.ease.unwrap_or(Ease::Out).name(),
        "idle": if still { Idle::None } else { worn.idle.unwrap_or(Idle::None) }.name(),
    })
}

/// How long an entrance and an update take when the look does not say, in milliseconds.
const ENTER_MS: f64 = 600.0;

/// What [`Player::draw`] is asked to draw: one visual, its answer, its card's size and the frame.
#[derive(Debug, Default)]
pub struct DrawRequest {
    pub page: String,
    pub visual: String,
    /// The visual is a model's, not one of the page's ([`asked`]).
    pub plan: Option<cobolt_insight::ask::Plan>,
    pub answer: Answered,
    pub width: f64,
    pub height: f64,
    /// 0 to 1; a host that does not animate sends 1.
    pub t: f64,
    pub previous: Option<Answered>,
    /// The selected categories (none: the open selection, when it was made in this visual).
    pub highlight: Vec<String>,
    /// The selection is a brushed period.
    pub brushed: bool,
    pub reduce_motion: bool,
    /// The reader's clock and language, for a narrative's parameters.
    pub now: String,
    pub language: String,
}

impl DrawRequest {
    /// Read `{"page", "visual", "plan"?, "answer", "width", "height", "t"?, "previous"?, "highlight"?, "reduceMotion"?, "now"?,
    /// "language"?}`;
    /// `answer` and `previous` are what [`answer`] reads.
    pub fn from_json(v: &Value) -> Result<DrawRequest, String> {
        let answered = |key: &str| -> Result<Option<Answered>, String> {
            match v.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(a) => serde_json::from_value(a.clone()).map(Some).map_err(|e| format!("The draw request's {key} is not an answer: {e}")),
            }
        };
        let size = |key: &str| v.get(key).and_then(Value::as_f64).ok_or_else(|| format!("The draw request has no {key}."));
        Ok(DrawRequest {
            page: text_of(v, "page"),
            visual: text_of(v, "visual"),
            plan: asked::plan_of(v)?,
            answer: answered("answer")?.ok_or("The draw request has no answer.")?,
            width: size("width")?,
            height: size("height")?,
            t: v.get("t").and_then(Value::as_f64).unwrap_or(1.0),
            previous: answered("previous")?,
            highlight: match v.get("highlight") {
                Some(Value::String(s)) => vec![s.clone()],
                Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string)).collect(),
                _ => Vec::new(),
            },
            brushed: v.get("brushed").and_then(Value::as_bool).unwrap_or(false),
            reduce_motion: v.get("reduceMotion").and_then(Value::as_bool).unwrap_or(false),
            now: text_of(v, "now"),
            language: text_of(v, "language"),
        })
    }
}

impl Player {
    /// Draw one visual of the open insight (T22): its markup and how many elements it has.
    pub fn draw(&self, r: &DrawRequest) -> Result<visuals::Drawn, String> {
        let page = self.doc.page(&r.page).map_err(|e| e.message)?;
        let planned = r.plan.as_ref().map(|p| Visual { id: r.visual.clone(), ..p.visual() });
        let v = planned.as_ref().or_else(|| page.visuals.iter().find(|v| v.id == r.visual)).ok_or_else(|| format!("Page {} has no visual {}.", page.id, r.visual))?;
        let fields = self.doc.fields.get(&v.query).map(Vec::as_slice).unwrap_or_default();
        let paint = visuals::Paint::of(&self.doc.insight.theme, v);
        // No highlight asked: the selection this visual made, if it made the open one.
        let (highlight, band) = if r.highlight.is_empty() { self.session.highlight(page, &v.id) } else { (r.highlight.clone(), r.brushed) };
        let turned = match self.session.views.get(&v.id) {
            Some(view) => Some(Visual { view: Some(*view), ..v.clone() }),
            None if v.kind == VisualKind::Pivot => Some(Visual { seen: Seen { folded: self.session.folded.get(&v.id).cloned().unwrap_or_default(), level: self.session.level(v) }, ..v.clone() }),
            None if v.kind == VisualKind::Narrative => Some(self.told(page, v, &r.now, &r.language)),
            None => None,
        };
        let v = turned.as_ref().unwrap_or(v);
        let motion = visuals::Motion { t: r.t, previous: r.previous.as_ref(), highlight: &highlight, band, reduce: r.reduce_motion };
        visuals::draw(v, fields, &r.answer, r.width, r.height, &paint, &motion)
    }
}

impl Player {
    /// The narrative `v` of `page` with its text's parameters written in for this reader.
    fn told(&self, page: &cobolt_insight::model::Page, v: &Visual, now: &str, language: &str) -> Visual {
        let (cross, slicers) = self.session.filters(&self.doc, page);
        let reader = Reader { now: now.into(), language: language.into(), insight: self.doc.insight.name.clone(), page: page.name.clone(), filters: visuals::board::narrowed(&cross, &slicers), parameters: cobolt_insight::parameters::told(&self.doc.insight.parameters, &self.doc.given, language) };
        Visual { text: Some(reader.write_in(narrative::text_of(v))), ..v.clone() }
    }

    /// What the visual of `{"page", "visual", "answer"}` shows, in sentences, each with the rows it was worked out from.
    pub fn explain(&self, arg: &Value) -> Result<visuals::explain::Explained, String> {
        let page = self.doc.page(&text_of(arg, "page")).map_err(|e| e.message)?;
        let id = text_of(arg, "visual");
        let v = page.visuals.iter().find(|v| v.id == id).ok_or_else(|| format!("Page {} has no visual {id}.", page.id))?;
        let answer: Answered = serde_json::from_value(arg["answer"].clone()).map_err(|e| format!("The answer is not one of the part's: {e}"))?;
        visuals::explain::explain(v, self.doc.fields.get(&v.query).map(Vec::as_slice).unwrap_or_default(), &answer)
    }

    /// Folds the row `place` of the pivot table `visual` for this reader, or opens it again. Answers whether it is open.
    pub fn fold(&mut self, visual: &str, place: &str) -> Result<bool, String> {
        let v = self.doc.insight.pages.iter().flat_map(|p| &p.visuals).find(|v| v.id == visual).ok_or_else(|| format!("The insight has no visual {visual}."))?;
        if v.kind != VisualKind::Pivot {
            return Err(format!("“{}” is not a pivot table: it has no rows to fold.", v.title));
        }
        let folded = self.session.folded.entry(visual.to_string()).or_default();
        let open = folded.remove(place);
        if !open {
            folded.insert(place.to_string());
        }
        Ok(open)
    }

    /// Turn the 3D chart `visual` for this reader: by `x` pixels to the right and `y` down, or, with neither, back to
    /// the angle it opens at. Answers the angle it is seen from now.
    pub fn turn(&mut self, visual: &str, by: Option<(f64, f64)>) -> Result<View3d, String> {
        let v = self.doc.insight.pages.iter().flat_map(|p| &p.visuals).find(|v| v.id == visual).ok_or_else(|| format!("The insight has no visual {visual}."))?;
        if v.kind != VisualKind::Bar3d {
            return Err(format!("“{}” is not a 3D chart: it cannot be turned.", v.title));
        }
        let Some((x, y)) = by else {
            self.session.views.remove(visual);
            return Ok(v.seen_from());
        };
        let now = self.session.views.get(visual).copied().unwrap_or_else(|| v.seen_from()).dragged(x, y);
        self.session.views.insert(visual.to_string(), now);
        Ok(now)
    }
}

/// Read the `RETURNING` group of a call to `INSIGHT-SERVICE` (its JSON text).
pub fn read_answer(text: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("The answer is not JSON: {e}"))?;
    let a = Answered::read(&v).map_err(|e| e.message)?;
    serde_json::to_value(a).map_err(|e| e.to_string())
}

/// The form factor an argument names: `formFactor`, else the one `width` falls in, else Desktop.
fn form_factor(arg: &Value) -> Result<FormFactor, String> {
    if let Some(name) = arg.get("formFactor").and_then(Value::as_str) {
        return FormFactor::from_name(name).ok_or_else(|| format!("{name} is not a form factor: use desktop, tablet, phone or paper."));
    }
    Ok(arg.get("width").and_then(Value::as_u64).map_or(FormFactor::Desktop, |w| FormFactor::for_width(w.min(u32::MAX as u64) as u32)))
}

fn argument(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("The part's argument is not JSON: {e}"))
}

fn text_of(arg: &Value, key: &str) -> String {
    arg.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Text for HTML: the five characters that end a text or an attribute, escaped.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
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

thread_local! {
    static OPEN: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn with_open<T>(f: impl FnOnce(&Player) -> Result<T, String>) -> Result<T, String> {
    OPEN.with(|o| match o.borrow().as_ref() {
        Some(p) => f(p),
        None => Err("No insight is open: call open with its document first.".into()),
    })
}

fn with_open_mut<T>(f: impl FnOnce(&mut Player) -> Result<T, String>) -> Result<T, String> {
    OPEN.with(|o| match o.borrow_mut().as_mut() {
        Some(p) => f(p),
        None => Err("No insight is open: call open with its document first.".into()),
    })
}

/// Run the gesture `kind` on the open insight: the argument's `page`, `version` (default `draft`)
/// and the gesture's own members (see [`cross`]).
fn gesture_export(kind: &str, arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let version = text_of(&arg, "version");
        let version = if version.trim().is_empty() { "draft".to_string() } else { version };
        let page = text_of(&arg, "page");
        let visual = text_of(&arg, "visual");
        let null = Value::Null;
        let at = |k: &str| arg.get(k).unwrap_or(&null);
        let answer: Answered = match arg.get("answer") {
            Some(a) => serde_json::from_value(a.clone()).map_err(|e| format!("The answer is not one the part read: {e}"))?,
            None => Answered::default(),
        };
        let values = arg.get("values").and_then(Value::as_array).cloned().unwrap_or_default();
        let what = text_of(&arg, "what");
        let field = text_of(&arg, "field");
        let g = match kind {
            "select" => cross::Gesture::Select { visual: &visual, value: at("value"), level: at("level").as_u64().unwrap_or(0) as usize, add: at("add").as_bool().unwrap_or(false) },
            "brush" => cross::Gesture::Brush { visual: &visual, from: at("from"), to: at("to"), answer: &answer },
            "slice" => cross::Gesture::Slice { field: &field, values: &values, from: at("from").as_str(), to: at("to").as_str() },
            "rise" => cross::Gesture::Rise { visual: &visual, to: at("to").as_u64().unwrap_or(0) as usize },
            _ => cross::Gesture::Clear { what: &what },
        };
        with_open_mut(|p| p.gesture(&page, &version, g)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Click (or Shift-click, `"add": true`) a value of a visual: `{"page", "visual", "value", "add"?, "level"?, "version"?}`,
/// `level` being the one of a pivot table's row.
#[wasm_bindgen]
pub fn select(arg: &str) -> Result<String, JsError> {
    gesture_export("select", arg)
}

/// Brush a period of a line or area chart: `{"page", "visual", "from", "to", "answer", "version"?}`,
/// `answer` being the one it was drawn from (its axis, in order).
#[wasm_bindgen]
pub fn brush(arg: &str) -> Result<String, JsError> {
    gesture_export("brush", arg)
}

/// A level of the trail on a card, or its chip's clear button: `{"page", "visual", "to", "version"?}`, `to` being the level to
/// go back up to, 0 the top.
#[wasm_bindgen]
pub fn rise(arg: &str) -> Result<String, JsError> {
    gesture_export("rise", arg)
}

/// Turn a 3D chart: `{"visual", "x", "y"}`, the pixels the pointer was dragged, or `{"visual"}` to put it back. Answers
/// `{"turn", "tilt"}`, in degrees; [`draw`] then draws it from there.
#[wasm_bindgen]
pub fn turn(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let at = |k: &str| arg.get(k).and_then(Value::as_f64);
        let by = (at("x").is_some() || at("y").is_some()).then(|| (at("x").unwrap_or(0.0), at("y").unwrap_or(0.0)));
        let view = with_open_mut(|p| p.turn(&text_of(&arg, "visual"), by))?;
        serde_json::to_string(&view).map_err(|e| e.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Fold a row of a pivot table, or open it again: `{"visual", "row"}`, the row as its button names it (`data-fold`).
/// Answers `{"open"}`; [`draw`] then draws it so.
#[wasm_bindgen]
pub fn fold(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let open = with_open_mut(|p| p.fold(&text_of(&arg, "visual"), &text_of(&arg, "row")))?;
        Ok(json!({ "open": open }).to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Set a slicer of the filter bar: `{"page", "field", "values" | "from"?, "to"?, "version"?}`; nothing removes it.
#[wasm_bindgen]
pub fn slice(arg: &str) -> Result<String, JsError> {
    gesture_export("slice", arg)
}

/// A chip's clear button: `{"page", "what", "version"?}`, `what` being `selection`, a slicer's field or `all`.
#[wasm_bindgen]
pub fn clear(arg: &str) -> Result<String, JsError> {
    gesture_export("clear", arg)
}

fn version_of(arg: &Value) -> String {
    Some(text_of(arg, "version")).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "draft".to_string())
}

/// The reader goes to a page: `{"page"}`. Its selections stay behind; the insight's own filters come along.
#[wasm_bindgen]
pub fn visit(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        with_open_mut(|p| p.visit(&text_of(&arg, "page"))).map(|()| "{}".to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// The reader looks at the insight in another theme: `{"theme"}`, one of the summary's `themes`, or none for its own.
#[wasm_bindgen]
pub fn wear(arg: &str) -> Result<String, JsError> {
    argument(arg).and_then(|a| with_open_mut(|p| p.wear(a["theme"].as_str()))).map(|()| "{}".to_string()).map_err(|e| JsError::new(&e))
}

/// The filters of a page: `{"page", "words"?, "now"?}` (`now`: the reader's clock, which may have gone past midnight) answers `{"at", "set", "again", "html", "rail"?, "words"?}` ([`bar::shown_as`]), `html`
/// empty when the insight has no filter.
#[wasm_bindgen]
pub fn filters(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let words = match arg.get("words") {
            Some(w) => serde_json::from_value(w.clone()).map_err(|e| format!("The filters' words cannot be read: {e}"))?,
            None => bar::Words::default(),
        };
        with_open_mut(|p| {
            if arg.get("now").is_some() {
                p.set_clock(text_of(&arg, "now"));
            }
            p.filters_shown(&text_of(&arg, "page"), &words)
        })
        .map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// The frames that ask the values a filter offers: `{"filter", "version"?, "counts"?}`; with `counts`, only their rows now.
#[wasm_bindgen]
pub fn offer(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        with_open_mut(|p| p.offer(&text_of(&arg, "filter"), &version_of(&arg), arg["counts"] == true)).map(|f| json!(f).to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Keep what a filter offers: `{"filter", "answers", "counts"?}`, `counts` as it was asked, each answer as [`answer`] reads it. Answers what was kept:
/// `{"values", "cut", "problem"}`.
#[wasm_bindgen]
pub fn offered(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let answers: Vec<Answered> = serde_json::from_value(arg.get("answers").cloned().unwrap_or_default()).map_err(|e| format!("The answers are not ones the part read: {e}"))?;
        with_open_mut(|p| p.offered(&text_of(&arg, "filter"), &answers, arg["counts"] == true)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Open an insight's document; answers its summary. `parameters` is what the address gives, `{"region": ["North"]}`.
#[wasm_bindgen]
pub fn open(document: &str, now: Option<String>, parameters: Option<String>) -> Result<String, JsError> {
    let given = parameters.and_then(|p| serde_json::from_str(&p).ok()).unwrap_or_default();
    let p = Player::open_with(document, now.as_deref().unwrap_or_default(), &given).map_err(|e| JsError::new(&e))?;
    let summary = p.summary().to_string();
    OPEN.with(|o| *o.borrow_mut() = Some(p));
    Ok(summary)
}

/// The skeleton of a page of the open insight: `{"page", "formFactor"}` or `{"page", "width"}`. The form factor `paper`
/// is the page's sheets.
#[wasm_bindgen]
pub fn skeleton(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        if text_of(&arg, "formFactor") == "paper" {
            return with_open(|p| p.paper_skeleton(&text_of(&arg, "page"))).map(|v| v.to_string());
        }
        let ff = form_factor(&arg)?;
        with_open(|p| p.skeleton(&text_of(&arg, "page"), ff)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// The frames a page's visuals send: `{"page", "version"}`.
#[wasm_bindgen]
pub fn requests(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let version = text_of(&arg, "version");
        let version = if version.trim().is_empty() { "draft".to_string() } else { version };
        with_open(|p| p.requests(&text_of(&arg, "page"), &version)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// Draw a visual of the open insight: see [`DrawRequest::from_json`]. Answers `{"markup", "nodes"}`.
#[wasm_bindgen]
pub fn draw(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let req = DrawRequest::from_json(&argument(arg)?)?;
        let drawn = with_open(|p| p.draw(&req))?;
        Ok(json!({ "markup": drawn.markup, "nodes": drawn.nodes, "colors": drawn.colors }).to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// What a visual shows, in sentences: see [`Player::explain`]. Answers `{"facts": [{"text", "rows"}], "columns", "rows"}`.
#[wasm_bindgen]
pub fn explain(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        with_open(|p| p.explain(&arg)).map(|e| json!(e).to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// One step of a paper report page: `{"page", "version", "returning"?, "printed", "language"}`, `returning` being what
/// the last frame answered ([`Player::paper`]).
#[wasm_bindgen]
pub fn paper(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let answer = match arg.get("returning").and_then(Value::as_str) {
            Some(text) => Some(Answered::read(&serde_json::from_str(text).map_err(|e| format!("The answer is not JSON: {e}"))?).map_err(|e| e.message)?),
            None => None,
        };
        with_open_mut(|p| p.paper(&text_of(&arg, "page"), &version_of(&arg), answer, &text_of(&arg, "printed"), &text_of(&arg, "language"))).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// A dashboard page as it prints: see [`Player::board`].
#[wasm_bindgen]
pub fn board(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        with_open_mut(|p| p.board(&arg)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// A sheet of the page laid out last by [`paper`] or [`board`], from 0, as SVG.
#[wasm_bindgen]
pub fn sheet(at: usize) -> Result<String, JsError> {
    with_open(|p| p.sheet(at)).map_err(|e| JsError::new(&e))
}

/// The page's data as files: see [`Player::export`], a name JavaScript keeps for itself.
#[wasm_bindgen]
pub fn files(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        with_open(|p| p.export(&arg)).map(|v| v.to_string())
    };
    run().map_err(|e| JsError::new(&e))
}

/// The frame that asks the insight's notes, or changes one: `{"version", "ask"}`, `ask` being a
/// [`cobolt_insight::notes::NotesAsk`]. One that is not is said here, before anything is sent.
#[wasm_bindgen]
pub fn notes(arg: &str) -> Result<String, JsError> {
    let run = || -> Result<String, String> {
        let arg = argument(arg)?;
        let ask = cobolt_insight::notes::NotesAsk::from_json(&arg.get("ask").map(Value::to_string).unwrap_or_default())?;
        with_open(|p| Ok(Value::String(cobolt_insight::player::call_frame(&p.doc.notes_record(&version_of(&arg), &ask))).to_string()))
    };
    run().map_err(|e| JsError::new(&e))
}

/// The frame that asks a question in words: see [`Player::ask`].
#[wasm_bindgen]
pub fn ask(arg: &str) -> Result<String, JsError> {
    argument(arg).and_then(|a| with_open(|p| p.ask(&a))).map(|f| Value::String(f).to_string()).map_err(|e| JsError::new(&e))
}

/// The answer to one: see [`asked::read_reply`].
#[wasm_bindgen]
pub fn planned(returning: &str) -> Result<String, JsError> {
    asked::read_reply(returning).map(|v| v.to_string()).map_err(|e| JsError::new(&e))
}

/// The visual a plan describes: see [`Player::asked`].
#[wasm_bindgen]
pub fn asked(arg: &str) -> Result<String, JsError> {
    argument(arg).and_then(|a| with_open(|p| p.asked(&a))).map(|v| v.to_string()).map_err(|e| JsError::new(&e))
}

/// An `INSIGHT-ANSWER` read: `{"status", "truncated", "message", "columns", "rows"}`.
#[wasm_bindgen]
pub fn answer(returning: &str) -> Result<String, JsError> {
    read_answer(returning).map(|v| v.to_string()).map_err(|e| JsError::new(&e))
}
