// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The visuals: the eight of Phase 1 (spec 117 T22, plan D8), KPI card, gauge, column, bar, line, area, donut and
//! table, and the four of M15, treemap, scatter, heatmap and 3D columns, the word cloud, the map, the pivot table, and the narrative, which is a text.
//!
//! A visual is drawn from its answer's rows, for the size its card has, as SVG (the table as an HTML
//! table: its text stays text, for selection and screen readers). The slots name the answer's columns
//! (spec §15: Axis `dim`, Stack by `dim2`, Value `measure`, Reference `measure2`, Size `measure3`).
//! Bars, curves and arcs are placed with `cobolt_insight::shapes`, the arithmetic the player's own charts
//! use, so an insight's column chart and a form's are built the same way.
//!
//! **Motion** is a frame, not a timer: the host steps [`Motion::t`] from 0 to 1 and draws each frame.
//! - *Enter*: with no previous answer, values grow from zero (bars from the baseline, slices sweep,
//!   the KPI counts up).
//! - *Update tween*: with the previous answer, each value moves from its old value to its new one,
//!   matched by category and series.
//! - *Highlight*: the marks of every other category are dimmed (`pr-iv-dim`, opacity 0.35); their text
//!   takes the muted tone instead, which keeps 4.5:1 (A18).
//! - *Reduce motion* (the viewer's system asks for it) or a visual whose `anim` is off is drawn at
//!   `t = 1` with no tween: the final picture, at once.
//!
//! [`board`] puts the visuals of a dashboard page on the sheets it prints on.
//!
//! Every mark carries `data-key` (its category) for the cross-filter (T24) and a `<title>` for its tip.

mod axes;
mod bar3d;
mod bars;
pub mod board;
mod cloud;
mod donut;
mod fx;
mod gauge;
mod heatmap;
mod kpi;
mod lines;
mod map;
mod narrative;
pub mod explain;
mod scatter;
mod table;
mod pivot;
mod treemap;

use std::fmt::Write as _;

use cobolt_insight::fields::{answer_name, slot_caption, PageField, Slot};
use cobolt_insight::model::semantic::Better;
pub(crate) use cobolt_insight::contrast;
use cobolt_insight::look;
use cobolt_insight::model::{Color, Ease, Enter, Scheme, Style, Theme, Visual, VisualKind};
use cobolt_insight::player::Answered;
use serde_json::Value;

/// A color: red, green, blue, alpha.
pub type Rgba = [u8; 4];

/// The colors a visual is drawn with: its card's colors (the visual's own over the theme's), with the
/// ink chosen for contrast when it is Auto, and its scheme's palette ([`cobolt_insight::contrast`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub card: Rgba,
    /// Titles, values, legends, table cells.
    pub ink: Rgba,
    /// Axis text, captions, a dimmed category's labels: the tone of the ink that keeps 4.5:1.
    pub muted: Rgba,
    /// Grid lines, axes, the gauge's track.
    pub rule: Rgba,
    /// The series and slices, in order.
    pub palette: Vec<Rgba>,
    /// Above target, below target: a green and a red that read on the card.
    pub good: Rgba,
    pub bad: Rgba,
    /// The marks' gradients, opacity, corners, shadow and glow (spec 125).
    pub marks: fx::Marks,
    /// How the values move to where they are.
    ease: Ease,
    stagger: bool,
    /// The values grow from zero on enter; else the host moves the finished picture in.
    grow: bool,
}

/// The series' colors under `look`: its own, or the scheme's.
pub fn palette(look: &Style, scheme: Scheme) -> Vec<Rgba> {
    if look.colors.is_empty() {
        contrast::palette(scheme).into_iter().map(rgba).collect()
    } else {
        look.colors.iter().map(|c| c.rgb()).map(|(r, g, b)| [r, g, b, 255]).collect()
    }
}

fn rgba(c: contrast::Rgb) -> Rgba {
    [c[0], c[1], c[2], 255]
}

pub(crate) fn rgb3(c: Rgba) -> contrast::Rgb {
    [c[0], c[1], c[2]]
}

impl Paint {
    /// The colors of `visual` under `theme`.
    pub fn of(theme: &Theme, visual: &Visual) -> Paint {
        let look = look::resolve(theme, visual.style.as_ref());
        let ground = look::card_ground(theme, &look);
        Paint::build(contrast::look_colors(theme, &look), visual.scheme, &look, &visual.id, ground)
    }

    /// The default colors (a white card, Auto ink) with `scheme`'s palette.
    pub fn for_scheme(scheme: Scheme) -> Paint {
        let c = contrast::card_colors(&Theme::default(), None);
        Paint::build(c, scheme, &Style::default(), "", look::Ground::flat(c.card))
    }

    /// The colors `visual` prints with (spec 117 §12): dark text on white whatever the theme, with no gradient, shadow
    /// or glow. The series keep their colors, darker where they would be lost on the paper.
    pub fn printed(theme: &Theme, visual: &Visual) -> Paint {
        let worn = Paint::of(theme, visual);
        let colors = (0..worn.palette.len()).map(|i| {
            let c = contrast::mark_on(rgb3(worn.known_by(i)), contrast::WHITE, PRINTED_MARK);
            Color::parse(&contrast::hex(c)).expect("#rrggbb is a color")
        });
        let look = Style { bg: Color::parse("#ffffff"), colors: colors.collect(), mark_radius: look::resolve(theme, visual.style.as_ref()).mark_radius, ..Style::default() };
        let plain = Theme::default();
        // Its own name: the page on the screen has the same visual, and a name is one element's.
        Paint::build(contrast::look_colors(&plain, &look), visual.scheme, &look, &format!("{}-print", visual.id), look::card_ground(&plain, &look))
    }

    fn build(c: contrast::CardColors, scheme: Scheme, look: &Style, id: &str, ground: look::Ground) -> Paint {
        // Read on the card's worst place for its ink, which is the worst for a green and a red of that tone.
        let (good, bad) = contrast::status_colors(ground.worst(c.ink));
        Paint {
            card: rgba(c.card),
            ink: rgba(c.ink),
            muted: rgba(c.muted),
            rule: rgba(contrast::rule(&c)),
            palette: palette(look, scheme),
            good: rgba(good),
            bad: rgba(bad),
            marks: fx::Marks::of(id, look),
            ease: look.ease.unwrap_or(Ease::Out),
            stagger: look.stagger.unwrap_or(false),
            grow: matches!(look.enter, None | Some(Enter::Grow)),
        }
    }

    /// The card's color, `#rrggbb`.
    pub fn card_hex(&self) -> String {
        contrast::hex(rgb3(self.card))
    }

    /// The ink, `#rrggbb`.
    pub fn ink_hex(&self) -> String {
        contrast::hex(rgb3(self.ink))
    }

    fn series(&self, i: usize) -> Rgba {
        self.palette[i % self.palette.len().max(1)]
    }

    /// The paint of series `i`'s marks: its gradient, or its color.
    fn fill(&self, i: usize) -> String {
        self.marks.paint(i, self.series(i))
    }

    /// The color series `i` is known by: in the legend, on a line.
    fn known_by(&self, i: usize) -> Rgba {
        self.marks.known_by(i, self.series(i))
    }
}

/// One frame of a visual's motion.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion<'a> {
    /// How far the enter or the update has gone, 0 to 1 (eased here).
    pub t: f64,
    /// The answer drawn before this one: the update tweens from it. `None` is the enter.
    pub previous: Option<&'a Answered>,
    /// The selected categories: every other category's marks are dimmed. Empty: none.
    pub highlight: &'a [String],
    /// The selection is a brushed period: a line or area chart shades it.
    pub band: bool,
    /// The viewer asked the system to reduce motion.
    pub reduce: bool,
}

impl Motion<'_> {
    /// The final picture: no motion at all.
    pub fn still() -> Motion<'static> {
        Motion { t: 1.0, previous: None, highlight: &[], band: false, reduce: true }
    }
}

/// What [`draw`] made: the markup, how many elements it has, and the card's colors as `#rrggbb`, for
/// the host to set as `--pr-iv-card`, `--pr-iv-ink`, `--pr-iv-muted` and `--pr-iv-rule` (the table's
/// HTML takes them from `insight.css`).
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub markup: String,
    pub nodes: usize,
    pub colors: Colors,
}

/// A card's colors, `#rrggbb`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Colors {
    pub card: String,
    pub ink: String,
    pub muted: String,
    pub rule: String,
}

impl Paint {
    /// The colors the host sets on the card.
    pub fn colors(&self) -> Colors {
        let h = |c: Rgba| contrast::hex(rgb3(c));
        Colors { card: h(self.card), ink: h(self.ink), muted: h(self.muted), rule: h(self.rule) }
    }
}

/// The kinds the player draws: every kind an insight can name.
pub const DRAWN: [VisualKind; 16] = [
    VisualKind::Kpi,
    VisualKind::Gauge,
    VisualKind::Column,
    VisualKind::Bar,
    VisualKind::Line,
    VisualKind::Area,
    VisualKind::Donut,
    VisualKind::Table,
    VisualKind::Treemap,
    VisualKind::Scatter,
    VisualKind::Heatmap,
    VisualKind::Bar3d,
    VisualKind::Cloud,
    VisualKind::Narrative,
    VisualKind::Map,
    VisualKind::Pivot,
];

/// The height of the line of credits.
const CREDIT: f64 = 14.0;

/// The least contrast of a printed mark with the paper (WCAG's for a graphic).
const PRINTED_MARK: f64 = 3.0;

/// Draw `visual` from `answer`, for a card body `w` × `h` CSS pixels.
pub fn draw(visual: &Visual, fields: &[PageField], answer: &Answered, w: f64, h: f64, paint: &Paint, motion: &Motion) -> Result<Drawn, String> {
    // A field kept from another kind (a Stack by, on a treemap) is not in the answer.
    let visual = &*Slot::only_drawn(visual);
    let still = motion.reduce || !visual.anim || (motion.previous.is_none() && !paint.grow);
    let m = Motion { t: if still { 1.0 } else { motion.t.clamp(0.0, 1.0) }, previous: if still { None } else { motion.previous }, highlight: motion.highlight, band: motion.band, reduce: motion.reduce };
    // What a licence asks to show has a line of its own under the visual, whatever its kind.
    let credit = if answer.credits.is_empty() { 0.0 } else { CREDIT };
    let cx = Cx { visual, fields, w: w.max(40.0), h: (h - credit).max(30.0), paint, motion: m };
    let mut markup = match visual.kind {
        VisualKind::Kpi => kpi::draw(&cx, answer)?,
        VisualKind::Gauge => gauge::draw(&cx, answer)?,
        VisualKind::Column => bars::draw(&cx, answer, false)?,
        VisualKind::Bar => bars::draw(&cx, answer, true)?,
        VisualKind::Line => lines::draw(&cx, answer, false)?,
        VisualKind::Area => lines::draw(&cx, answer, true)?,
        VisualKind::Donut => donut::draw(&cx, answer)?,
        VisualKind::Table => table::draw(&cx, answer)?,
        VisualKind::Pivot => pivot::draw(&cx, answer)?,
        VisualKind::Treemap => treemap::draw(&cx, answer)?,
        VisualKind::Scatter => scatter::draw(&cx, answer)?,
        VisualKind::Heatmap => heatmap::draw(&cx, answer)?,
        VisualKind::Bar3d => bar3d::draw(&cx, answer)?,
        VisualKind::Cloud => cloud::draw(&cx, answer)?,
        VisualKind::Narrative => narrative::draw(&cx, answer)?,
        VisualKind::Map => map::draw(&cx, answer)?,
    };
    if credit > 0.0 {
        markup.push_str(&credits(answer, cx.w, None, paint));
    }
    let nodes = markup.matches('<').count() - markup.matches("</").count();
    Ok(Drawn { markup, nodes, colors: paint.colors() })
}

/// The line of credits under a visual `w` wide: after it, or `down` px from the top of the picture it is drawn in.
fn credits(answer: &Answered, w: f64, down: Option<f64>, paint: &Paint) -> String {
    let line = answer.credits.join(" · ");
    // Smaller when the visual is narrow; whole on hover whatever its size.
    let size = (w / (line.chars().count() as f64 * 0.52)).clamp(6.0, 9.0);
    format!(
        "<svg class=\"pr-iv pr-iv-credit\" xmlns=\"http://www.w3.org/2000/svg\"{down} viewBox=\"0 0 {w} {CREDIT}\" width=\"{w}\" height=\"{CREDIT}\"><title>{line}</title><text x=\"{x}\" y=\"{y}\" text-anchor=\"end\" font-size=\"{size:.1}\" fill=\"{fill}\">{line}</text></svg>",
        down = down.map_or_else(String::new, |y| format!(" y=\"{}\"", num(y))),
        line = esc(&line),
        x = w - 2.0,
        y = CREDIT - 4.0,
        fill = rgb(paint.muted)
    )
}

/// `visual` as it prints, `w` × `h`: the finished picture, all of it SVG. A table and a pivot
/// table show the rows that fit, and how many they have besides; a narrative the lines that fit.
pub fn printed(visual: &Visual, fields: &[PageField], answer: &Answered, w: f64, h: f64, paint: &Paint, highlight: &[String], band: bool) -> Result<String, String> {
    let motion = Motion { highlight, band, ..Motion::still() };
    let credit = if answer.credits.is_empty() { 0.0 } else { CREDIT };
    let bare = Answered { credits: Vec::new(), ..answer.clone() };
    let cx = Cx { visual, fields, w: w.max(40.0), h: (h - credit).max(30.0), paint, motion };
    let mut out = match visual.kind {
        VisualKind::Table => table::printed(&cx, &bare)?,
        VisualKind::Pivot => pivot::printed(&cx, &bare)?,
        VisualKind::Narrative => narrative::printed(&cx, &bare)?,
        _ => draw(visual, fields, &bare, w, h - credit, paint, &motion)?.markup,
    };
    if credit > 0.0 {
        out.push_str(&credits(answer, w, Some(h - credit), paint));
    }
    Ok(out)
}

/// The name the files use for a kind.
pub fn kind_name(kind: VisualKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// How far along a movement is at `t`, as `how` goes.
fn ease(how: Ease, t: f64) -> f64 {
    match how {
        // Cubic: fast, then settling.
        Ease::Out => 1.0 - (1.0 - t).powi(3),
        Ease::InOut if t < 0.5 => 4.0 * t.powi(3),
        Ease::InOut => 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0,
        Ease::Linear => t,
        // A little past the end, and back.
        Ease::Spring => {
            let b = 1.4;
            1.0 + (b + 1.0) * (t - 1.0).powi(3) + b * (t - 1.0).powi(2)
        }
    }
}

/// What every visual draws with.
pub(crate) struct Cx<'a> {
    pub visual: &'a Visual,
    pub fields: &'a [PageField],
    pub w: f64,
    pub h: f64,
    pub paint: &'a Paint,
    pub motion: Motion<'a>,
}

impl Cx<'_> {
    /// What people see for field `name`.
    pub fn label(&self, name: &str) -> String {
        self.fields.iter().find(|f| f.name == name).map_or_else(|| name.to_string(), |f| f.label.clone())
    }

    /// What people see for field `name` in this visual's slots (T53): its label, said with the visual's own
    /// aggregation when a measure slot holding it adds it up another way ("Average of Revenue").
    pub fn named(&self, name: &str) -> String {
        let label = self.label(name);
        let v = self.visual;
        for slot in [Slot::Measure, Slot::Measure2, Slot::Measure3] {
            if slot.get(v) == Some(name) && (v.agg.contains_key(slot.key()) || slot.calculation(v).is_some()) {
                return slot_caption(v, slot.key(), &label);
            }
        }
        label
    }

    /// What is written after a value of field `name`: `%` when the visual shows it as a percentage.
    pub fn sign(&self, name: &str) -> &'static str {
        let of = |s: &Slot| s.calculation(self.visual).is_some_and(|c| c.percent());
        if Slot::ALL.iter().any(|s| s.get(self.visual) == Some(name) && of(s)) { "%" } else { "" }
    }

    /// Which way field `name` is good (the model's *Better when*); up when the page does not say.
    pub fn better(&self, name: &str) -> Better {
        self.fields.iter().find(|f| f.name == name).map_or(Better::Up, |f| f.better)
    }

    /// The value `now` has reached in this frame, from `before` (`None`: from zero).
    pub fn tween(&self, before: Option<f64>, now: f64) -> f64 {
        self.tween_at(before, now, 0, 1)
    }

    /// The same for category `i` of `n`, which starts after the ones before it when the look has them follow each other.
    pub fn tween_at(&self, before: Option<f64>, now: f64, i: usize, n: usize) -> f64 {
        let from = before.unwrap_or(0.0);
        from + (now - from) * self.eased(i, n)
    }

    /// The number written while `now` is on its way: never past it, and with no more decimals than it has.
    pub fn count(&self, before: Option<f64>, now: f64) -> f64 {
        self.count_at(before, now, 0, 1)
    }

    /// The same for category `i` of `n`.
    pub fn count_at(&self, before: Option<f64>, now: f64, i: usize, n: usize) -> f64 {
        let along = self.eased(i, n).clamp(0.0, 1.0);
        if along == 1.0 {
            return now;
        }
        let from = before.unwrap_or(0.0);
        let unit = [1.0, 10.0, 100.0].into_iter().find(|u| ((now * u).round() - now * u).abs() < 1e-6).unwrap_or(100.0);
        ((from + (now - from) * along) * unit).round() / unit
    }

    /// How far category `i` of `n` has moved in this frame.
    pub fn eased(&self, i: usize, n: usize) -> f64 {
        let mut t = self.motion.t;
        if self.paint.stagger && n > 1 {
            // The last one starts half way through.
            t = ((t - 0.5 * i as f64 / (n - 1) as f64) / 0.5).clamp(0.0, 1.0);
        }
        ease(self.paint.ease, t)
    }

    /// Categories are selected and `key` is not one of them.
    pub fn dimmed(&self, key: &str) -> bool {
        !self.motion.highlight.is_empty() && !self.motion.highlight.iter().any(|h| h == key)
    }

    /// The `class` of an element of category `key`: `base`, and `pr-iv-dim` with its opacity while another
    /// category is highlighted. One attribute, so the markup stays well-formed XML.
    pub fn class(&self, base: &str, key: &str) -> String {
        if self.dimmed(key) {
            format!(" class=\"{base} pr-iv-dim\" opacity=\"{}\"", contrast::DIM_ALPHA)
        } else {
            format!(" class=\"{base}\"")
        }
    }

    /// The color and `class` of text about category `key` on the card. A dimmed category's text is not
    /// faded (it would fall below 4.5:1): it takes the muted tone, which keeps it.
    pub fn text(&self, base: &str, key: &str) -> (Rgba, String) {
        if self.dimmed(key) {
            (self.paint.muted, format!(" class=\"{base} pr-iv-dim\""))
        } else {
            (self.paint.ink, format!(" class=\"{base}\""))
        }
    }

    /// The color and `class` of text about category `key` drawn on its mark of color `fill`: white or black,
    /// whichever reads on the mark as it shows (dimmed or not) over the card.
    pub fn text_on(&self, base: &str, key: &str, series: usize) -> (Rgba, String) {
        self.text_over(base, key, &self.paint.marks.shown(series, self.paint.series(series)))
    }

    /// The same on a mark that shows `colors`, each with its opacity.
    pub fn text_over(&self, base: &str, key: &str, colors: &[(Rgba, f64)]) -> (Rgba, String) {
        let dim = self.dimmed(key);
        let alpha = if dim { contrast::DIM_ALPHA } else { 1.0 };
        let under = fx::over(colors, self.paint.card, alpha);
        let low = |ink: contrast::Rgb| under.iter().map(|u| contrast::ratio(ink, *u)).fold(f64::MAX, f64::min);
        let ink = rgba(if low(contrast::WHITE) >= low(contrast::BLACK) { contrast::WHITE } else { contrast::BLACK });
        (ink, if dim { format!(" class=\"{base} pr-iv-dim\"") } else { format!(" class=\"{base}\"") })
    }

    /// The `<defs>` the marks of `series` series need, for right after [`Cx::svg_open`].
    pub fn defs(&self, series: usize) -> String {
        self.paint.marks.defs(series, |i| self.paint.series(i), self.w, self.h)
    }

    /// The opening `<g>` of the marks.
    pub fn marks_open(&self) -> String {
        format!("<g class=\"pr-iv-marks\"{}>", self.paint.marks.filter())
    }

    /// The opening `<svg>` of the visual.
    pub fn svg_open(&self, kind: &str) -> String {
        format!(
            "<svg class=\"pr-iv pr-iv-{kind}\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" aria-label=\"{label}\" font-family=\"inherit\">",
            w = num(self.w),
            h = num(self.h),
            label = esc(&self.visual.title)
        )
    }
}

// ── the data ────────────────────────────────────────────────────────────────

/// The index of column `name` in `a`.
pub(crate) fn column(a: &Answered, name: &str) -> Result<usize, String> {
    a.columns.iter().position(|c| c.eq_ignore_ascii_case(name)).ok_or_else(|| format!("The answer has no column {name} (it has {}).", a.columns.join(", ")))
}

/// The index of the column of a measure slot that holds `name` in `a`, an answer for `v`. A Backend from before 2.1.298
/// gives a dimension counted beside itself its own name twice, the count the last.
pub(crate) fn measured(v: &Visual, a: &Answered, name: &str) -> Result<usize, String> {
    let own = answer_name(v, name);
    let last = |n: &str| a.columns.iter().rposition(|c| c.eq_ignore_ascii_case(n));
    last(&own).or_else(|| last(name)).ok_or_else(|| format!("The answer has no column {name} (it has {}).", a.columns.join(", ")))
}

/// A cell as a number: a JSON number, or text that reads as one. `NULL` and anything else is none.
pub(crate) fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A cell as text: `NULL` is "(blank)".
pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::Null => "(blank)".into(),
        Value::String(s) => s.trim_end().to_string(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), full),
        other => other.to_string(),
    }
}

/// The values of one measure by category and series: what the column, bar, line, area and donut draw.
pub(crate) struct Grid {
    pub cats: Vec<String>,
    /// The series: the Stack by values, or the measure's label alone.
    pub series: Vec<String>,
    /// `[series][category]`.
    pub values: Vec<Vec<Option<f64>>>,
    /// The numbers written beside them in this frame ([`Cx::count_at`]).
    pub said: Vec<Vec<Option<f64>>>,
    /// The Reference measure, by category.
    pub reference: Option<Vec<Option<f64>>>,
    pub measure: String,
    pub reference_label: String,
    /// What is written after a value and after a reference ([`Cx::sign`]).
    pub sign: &'static str,
    pub reference_sign: &'static str,
}

impl Grid {
    pub fn of(cx: &Cx, a: &Answered) -> Result<Grid, String> {
        let v = cx.visual;
        let dim = v.dim.as_deref().ok_or("Choose the visual's Axis.")?;
        let measure = v.measure.as_deref().ok_or("Choose the visual's Value.")?;
        let (d, m) = (column(a, dim)?, measured(v, a, measure)?);
        let d2 = v.dim2.as_deref().map(|n| column(a, n)).transpose()?;
        let r = v.measure2.as_deref().map(|n| measured(v, a, n)).transpose()?;
        let mut cats: Vec<String> = Vec::new();
        let mut series: Vec<String> = Vec::new();
        if d2.is_none() {
            series.push(cx.named(measure));
        }
        let mut cells: Vec<(usize, usize, Option<f64>)> = Vec::new();
        let mut reference: Vec<Option<f64>> = Vec::new();
        for row in &a.rows {
            let cat = text(&row[d]);
            let ci = cats.iter().position(|c| *c == cat).unwrap_or_else(|| {
                cats.push(cat);
                reference.push(None);
                cats.len() - 1
            });
            let si = match d2 {
                Some(i) => {
                    let s = text(&row[i]);
                    series.iter().position(|x| *x == s).unwrap_or_else(|| {
                        series.push(s);
                        series.len() - 1
                    })
                }
                None => 0,
            };
            cells.push((si, ci, number(&row[m])));
            if let Some(ri) = r {
                if reference[ci].is_none() {
                    reference[ci] = number(&row[ri]);
                }
            }
        }
        let mut values = vec![vec![None; cats.len()]; series.len()];
        for (si, ci, val) in cells {
            if let Some(x) = val {
                values[si][ci] = Some(values[si][ci].unwrap_or(0.0) + x);
            }
        }
        Ok(Grid {
            cats,
            series,
            said: values.clone(),
            values,
            reference: r.map(|_| reference),
            measure: cx.named(measure),
            reference_label: v.measure2.as_deref().map(|n| cx.named(n)).unwrap_or_default(),
            sign: cx.sign(measure),
            reference_sign: v.measure2.as_deref().map(|n| cx.sign(n)).unwrap_or_default(),
        })
    }

    /// The series in the order the rows give them within each category. The order they are first met in is another one
    /// when the first category has not them all: *East, West* then *East, South, West* is *East, South, West*. Rows that
    /// contradict each other keep the order they are met in.
    pub fn in_order(mut self, cx: &Cx, a: &Answered) -> Result<Grid, String> {
        let Some(name) = cx.visual.dim2.as_deref() else { return Ok(self) };
        let (d, d2) = (column(a, cx.visual.dim.as_deref().ok_or("Choose the visual's Axis.")?)?, column(a, name)?);
        let k = self.series.len();
        let mut after = vec![vec![false; k]; k]; // [s][t]: t is met right after s in some category
        let mut last: Option<(String, usize)> = None;
        for row in &a.rows {
            let (cat, s) = (text(&row[d]), text(&row[d2]));
            let Some(si) = self.series.iter().position(|x| *x == s) else { continue };
            if let Some((_, was)) = last.as_ref().filter(|(c, was)| *c == cat && *was != si) {
                after[*was][si] = true;
            }
            last = Some((cat, si));
        }
        let mut order: Vec<usize> = Vec::with_capacity(k);
        while order.len() < k {
            let left = |s: &usize| !order.contains(s);
            match (0..k).filter(left).find(|t| !(0..k).filter(left).any(|s| after[s][*t])) {
                Some(next) => order.push(next),
                None => return Ok(self),
            }
        }
        self.series = order.iter().map(|i| self.series[*i].clone()).collect();
        self.values = order.iter().map(|i| self.values[*i].clone()).collect();
        self.said = order.iter().map(|i| self.said[*i].clone()).collect();
        Ok(self)
    }

    /// The value of series `s`, category `c`, if the grid has it.
    pub fn get(&self, s: &str, c: &str) -> Option<f64> {
        let si = self.series.iter().position(|x| x == s)?;
        let ci = self.cats.iter().position(|x| x == c)?;
        self.values[si][ci]
    }

    /// This grid as the frame shows it: every value tweened from the previous answer's (or from zero).
    pub fn framed(mut self, cx: &Cx) -> Grid {
        let before = cx.motion.previous.and_then(|p| Grid::of(cx, p).ok());
        let n = self.cats.len();
        for (si, s) in self.series.clone().iter().enumerate() {
            for (ci, c) in self.cats.clone().iter().enumerate() {
                if let Some(now) = self.values[si][ci] {
                    let was = before.as_ref().and_then(|b| b.get(s, c));
                    self.values[si][ci] = Some(cx.tween_at(was, now, ci, n));
                    self.said[si][ci] = Some(cx.count_at(was, now, ci, n));
                }
            }
        }
        let was = |cat: &str| {
            let b = before.as_ref()?;
            let i = b.cats.iter().position(|c| c == cat)?;
            b.reference.as_ref()?[i]
        };
        if let Some(r) = self.reference.as_mut() {
            for (ci, v) in r.iter_mut().enumerate() {
                if let Some(now) = *v {
                    *v = Some(cx.tween_at(was(&self.cats[ci]), now, ci, n));
                }
            }
        }
        self
    }
}

// ── the value axis ─────────────────────────────────────────────────────────

/// A value axis: its ends and its ticks, on round numbers (1, 2 or 5 times a power of ten), and the one
/// unit all its labels are written in (`K` from ten thousand, `M`, `B`), so an axis never mixes `5,000`
/// with `10K`.
pub(crate) struct Scale {
    pub lo: f64,
    pub hi: f64,
    pub ticks: Vec<f64>,
    unit: (f64, &'static str),
    /// What follows every number of the axis.
    sign: &'static str,
}

impl Scale {
    /// The axis that holds every value in `values` and zero, with about `count` ticks.
    pub fn of(values: impl IntoIterator<Item = f64>, count: usize) -> Scale {
        let (mut min, mut max) = (0.0f64, 0.0f64);
        for v in values.into_iter().filter(|v| v.is_finite()) {
            min = min.min(v);
            max = max.max(v);
        }
        if (max - min).abs() < f64::EPSILON {
            max = min + 1.0;
        }
        Scale::between(min, max, count)
    }

    /// The axis that holds the values with `pad` of their span free at each end, and zero only when it is among them:
    /// for marks that are placed, not measured from a baseline.
    pub fn around(values: impl IntoIterator<Item = f64>, pad: f64, count: usize) -> Scale {
        let (mut min, mut max) = (f64::MAX, f64::MIN);
        for v in values.into_iter().filter(|v| v.is_finite()) {
            min = min.min(v);
            max = max.max(v);
        }
        if min > max {
            return Scale::of([], count);
        }
        let span = if max > min { max - min } else if max == 0.0 { 1.0 } else { max.abs() * 0.2 };
        let room = span * pad.clamp(0.05, 0.4);
        // Values that are never negative do not get an axis that is.
        let lo = if min >= 0.0 { (min - room).max(0.0) } else { min - room };
        let hi = if max <= 0.0 { (max + room).min(0.0) } else { max + room };
        Scale::between(lo, if hi > lo { hi } else { lo + 1.0 }, count)
    }

    fn between(min: f64, max: f64, count: usize) -> Scale {
        let step = nice_step((max - min) / count.max(1) as f64);
        let lo = (min / step).floor() * step;
        let hi = (max / step).ceil() * step;
        let ticks = (0..).map(|k| lo + k as f64 * step).take_while(|t| *t <= hi + step * 1e-9).collect();
        let top = lo.abs().max(hi.abs());
        let unit = if top >= 1e9 {
            (1e9, "B")
        } else if top >= 1e6 {
            (1e6, "M")
        } else if top >= 1e4 {
            (1e3, "K")
        } else {
            (1.0, "")
        };
        Scale { lo, hi, ticks, unit, sign: "" }
    }

    /// This axis with `sign` after its numbers.
    pub fn signed(self, sign: &'static str) -> Scale {
        Scale { sign, ..self }
    }

    /// `v` in the axis's unit, one decimal at most: `5K`, `12.5K`.
    pub fn short(&self, v: f64) -> String {
        if self.unit.0 == 1.0 || v == 0.0 {
            return format!("{}{}", full(v), self.sign);
        }
        let x = ((v / self.unit.0) * 10.0).round() / 10.0;
        format!("{}{}{}", full(x), self.unit.1, self.sign)
    }

    /// The label of the axis's tick `t`: as [`Scale::short`], with the decimals its step needs, so no two ticks read alike.
    pub fn tick(&self, t: f64) -> String {
        let step = match self.ticks[..] {
            [a, b, ..] => (b - a) / self.unit.0,
            _ => 1.0,
        };
        let needed = (-step.abs().max(1e-12).log10().floor()).max(0.0) as usize;
        let least = if self.unit.0 == 1.0 { 2 } else { 1 };
        if needed <= least || t.abs() < step.abs() * self.unit.0 * 1e-6 {
            return self.short(t);
        }
        format!("{}{}{}", decimals(t / self.unit.0, needed.min(9)), self.unit.1, self.sign)
    }

    /// A value's label: in full when it fits in `room` pixels at `size`, else in the axis's unit.
    pub fn value_label(&self, v: f64, size: f64, room: f64) -> String {
        let whole = format!("{}{}", full(v), self.sign);
        if text_width(&whole, size) <= room {
            whole
        } else {
            self.short(v)
        }
    }

    /// Where `v` falls between the ends, 0 to 1.
    pub fn frac(&self, v: f64) -> f64 {
        ((v - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0)
    }
}

/// The round step nearest above `raw`.
pub(crate) fn nice_step(raw: f64) -> f64 {
    let p = 10f64.powf(raw.abs().max(1e-12).log10().floor());
    let m = raw / p;
    let n = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    n * p
}

// ── text ───────────────────────────────────────────────────────────────────

/// A number in full, with thousands separators and at most two decimals: `72,225`, `4.25`.
pub(crate) fn full(v: f64) -> String {
    decimals(v, 2)
}

/// A number with thousands separators and at most `places` decimals, 9 or fewer.
fn decimals(v: f64, places: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let neg = v < 0.0;
    let parts = 10f64.powi(places as i32);
    let r = (v.abs() * parts).round() / parts;
    let int = r.trunc() as u64;
    let frac = ((r - r.trunc()) * parts).round() as u64;
    let digits = int.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let mut s = if neg && (int > 0 || frac > 0) { format!("-{grouped}") } else { grouped };
    if frac > 0 {
        let f = format!("{frac:0places$}");
        let _ = write!(s, ".{}", f.trim_end_matches('0'));
    }
    s
}

/// A number short enough for an axis or a label: `950`, `72.2K`, `1.5M`, `2B`.
pub(crate) fn compact(v: f64) -> String {
    let a = v.abs();
    let (d, unit) = if a >= 1e9 {
        (1e9, "B")
    } else if a >= 1e6 {
        (1e6, "M")
    } else if a >= 1e4 {
        (1e3, "K")
    } else {
        return full(v);
    };
    let x = ((v / d) * 10.0).round() / 10.0;
    let s = if x.fract() == 0.0 { format!("{}", x as i64) } else { format!("{x:.1}") };
    format!("{s}{unit}")
}

/// A coordinate: two decimals at most, no trailing zeros.
pub(crate) fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let r = (v * 100.0).round() / 100.0;
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A color for an attribute.
pub(crate) fn rgb(c: Rgba) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("rgba({},{},{},{})", c[0], c[1], c[2], num(c[3] as f64 / 255.0))
    }
}

/// Text for markup: the five characters that end a text or an attribute, escaped.
pub(crate) fn esc(s: &str) -> String {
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

/// A `<text>` element.
pub(crate) fn label(x: f64, y: f64, anchor: &str, size: f64, fill: Rgba, s: &str, extra: &str) -> String {
    format!("<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" font-size=\"{}\" fill=\"{}\"{extra}>{}</text>", num(x), num(y), num(size), rgb(fill), esc(s))
}

/// The width text of `size` takes, as the player's charts measure it.
pub(crate) fn text_width(s: &str, size: f64) -> f64 {
    cobolt_insight::shapes::category_label_width(s, size as f32) as f64
}

/// `s` shortened with an ellipsis to fit `max` pixels.
pub(crate) fn fit(s: &str, size: f64, max: f64) -> String {
    cobolt_insight::shapes::fit_category_label(s, size as f32, max as f32)
}

/// The legend: one swatch and name per entry, laid out in rows across `w` from `y`. Answers the
/// markup and the height it takes.
pub(crate) fn legend(entries: &[(String, Rgba, bool)], x0: f64, y: f64, w: f64, ink: Rgba) -> (String, f64) {
    const SIZE: f64 = 11.0;
    const ROW: f64 = 16.0;
    let mut out = String::from("<g class=\"pr-iv-legend\">");
    let (mut x, mut row) = (x0, 0.0);
    for (name, color, dashed) in entries {
        let item = 14.0 + text_width(name, SIZE).min(w * 0.6) + 12.0;
        if x > x0 && x + item > x0 + w {
            x = x0;
            row += ROW;
        }
        let cy = y + row + ROW / 2.0;
        if *dashed {
            let _ = write!(out, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"3 2\"/>", num(x), num(cy), num(x + 10.0), num(cy), rgb(*color));
        } else {
            let _ = write!(out, "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{}\"/>", num(x), num(cy - 5.0), rgb(*color));
        }
        out.push_str(&label(x + 14.0, cy + 4.0, "start", SIZE, ink, &fit(name, SIZE, w * 0.6), ""));
        x += item;
    }
    out.push_str("</g>");
    (out, if entries.is_empty() { 0.0 } else { row + ROW })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!([full(72225.0), full(4.25), full(-1234.5), full(0.0), full(1e6)], ["72,225", "4.25", "-1,234.5", "0", "1,000,000"]);
        assert_eq!([compact(950.0), compact(72225.0), compact(1_500_000.0), compact(2e9), compact(-12_000.0)], ["950", "72.2K", "1.5M", "2B", "-12K"]);
        assert_eq!([num(1.0), num(1.006), num(-0.001), num(12.5)], ["1", "1.01", "0", "12.5"]);
    }

    #[test]
    fn a_scatter_axis_holds_the_values_and_not_zero() {
        let s = Scale::around([24023.0, 25100.0], 0.1, 5);
        assert!(s.lo >= 23000.0 && s.lo <= 24023.0 && s.hi >= 25100.0, "{} {}", s.lo, s.hi);
        assert_eq!(Scale::around([1.0, 50.0], 0.3, 5).lo, 0.0, "values that are never negative");
        assert!(Scale::around([-3.0, 5.0], 0.1, 5).lo < -3.0);
        for alone in [0.0, 7.0, -7.0] {
            let s = Scale::around([alone], 0.1, 4);
            assert!(s.lo <= alone && s.hi >= alone && s.hi > s.lo && s.ticks.len() > 1, "{alone}: {} {}", s.lo, s.hi);
        }
        assert_eq!((Scale::around([], 0.1, 5).lo, Scale::around([], 0.1, 5).hi), (0.0, 1.0));
    }

    #[test]
    fn an_axis_ends_on_round_numbers_and_holds_zero() {
        let s = Scale::of([1180.0, 3300.0], 5);
        assert_eq!((s.lo, s.hi, s.ticks.len()), (0.0, 4000.0, 5));
        let s = Scale::of([-40.0, 90.0], 4);
        assert_eq!((s.lo, s.hi), (-50.0, 100.0));
        let s = Scale::of([], 5);
        assert_eq!((s.lo, s.hi), (0.0, 1.0));
        assert_eq!(nice_step(0.37), 0.5);
        let s = Scale::of([72225.0], 4);
        assert_eq!(s.ticks.iter().map(|t| s.short(*t)).collect::<Vec<_>>(), ["0", "20K", "40K", "60K", "80K"], "one unit, and zero is 0");
        assert_eq!(s.short(42859.71), "42.9K");
        assert_eq!((s.value_label(24023.0, 10.0, 200.0), s.value_label(24023.0, 10.0, 10.0)), ("24,023".into(), "24K".into()), "in full where it fits");
    }

    #[test]
    fn no_two_ticks_of_an_axis_read_alike() {
        let ticks = |s: Scale| s.ticks.iter().map(|t| s.tick(*t)).collect::<Vec<_>>();
        assert_eq!(ticks(Scale::around([24_020.0, 24_130.0], 0.1, 4)), ["24K", "24.05K", "24.1K", "24.15K"]);
        assert_eq!(ticks(Scale::of([0.004, 0.009], 5)), ["0", "0.002", "0.004", "0.006", "0.008", "0.01"], "small values too");
        assert_eq!(ticks(Scale::of([72225.0], 4)), ["0", "20K", "40K", "60K", "80K"], "no more decimals than it needs");
        for (from, span) in [(24_000.0, 90.0), (1_000_000.0, 3.0), (-0.0301, 0.0007), (9_990.0, 30.0), (2.5e9, 4e6)] {
            let t = ticks(Scale::around([from, from + span], 0.1, 5));
            assert_eq!(t.iter().collect::<std::collections::BTreeSet<_>>().len(), t.len(), "{t:?}");
        }
    }
}
