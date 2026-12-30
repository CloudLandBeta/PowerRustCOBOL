// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Styles tab** (spec 125): the theme gallery, and how the selected visuals look and move, or, with none selected,
//! the insight's page.
//!
//! A control names the setting it changes by its path in the file (`shadow.alpha`, `fills.0.stops.1.color`), and shows
//! what the visual wears now, whichever level says it: its own setting, its theme, the insight's. Changing a part of
//! something a theme gave takes the theme's as the start. One change of several visuals is one JSON Patch, so one undo.
//!
//! A theme put on a visual replaces its whole style, so what the tile shows is what it gets.

use cobolt_insight::contrast::{self, card_colors};
use cobolt_insight::layout::{cards, free_clamp, free_of, Card};
use cobolt_insight::look::{self, css, svg, Look, BUILT_IN};
use cobolt_insight::model::insight::{Anim, Canvas, CanvasImage, CanvasKind, CssTheme, Fit, Theme};
use cobolt_insight::model::{Backdrop, Cell, Color, Ease, Enter, FormFactor, Free, Gradient, Hover, Idle, MarkHover, StopColor, Style};
use serde_json::{json, Map, Value};

use crate::doc::Doc;
use crate::esc;
use crate::format::Changed;
use crate::look_texts::word;
use crate::texts::Texts;

/// The most gradients and colors a control lets one add; the file's own limits ([`look::style_problems`]).
const MAX_LAYERS: usize = 6;
const MAX_STOPS: usize = 8;

fn locate(doc: &Doc, id: &str) -> Option<(usize, usize)> {
    doc.insight.pages.iter().enumerate().find_map(|(pi, p)| p.visuals.iter().position(|v| v.id == id).map(|vi| (pi, vi)))
}

fn own<'a>(doc: &'a Doc, id: &str) -> Option<&'a Style> {
    locate(doc, id).and_then(|(p, v)| doc.insight.pages[p].visuals[v].style.as_ref())
}

fn n(v: f64) -> String {
    look::color::num(v)
}

// ── the pane ────────────────────────────────────────────────────────────────

/// A theme being written: its name, its CSS, and the name it had.
#[derive(Debug, Clone, Default)]
pub struct Editing {
    pub name: String,
    pub css: String,
    pub was: String,
}

struct Pane<'a> {
    code: &'static str,
    off: &'a str,
    out: String,
}

impl Pane<'_> {
    fn w(&self, key: &'static str) -> &'static str {
        word(self.code, key)
    }

    fn open(&mut self, key: &'static str, title: &str) {
        self.out.push_str(&format!("<details class=\"sect\" data-sect=\"{key}\"><summary>{}</summary>", esc(title)));
    }

    fn close(&mut self) {
        self.out.push_str("</details>");
    }

    /// `path`'s slider. `unit` is what follows the number; `%` shows a 0 to 1 value as a percentage.
    #[allow(clippy::too_many_arguments)]
    fn range(&mut self, path: &str, key: &'static str, value: f64, lo: f64, hi: f64, step: f64, unit: &str) {
        let shown = if unit == "%" { format!("{}%", (value * 100.0).round()) } else { format!("{}{unit}", n(value)) };
        self.out.push_str(&format!(
            "<div class=\"row rng\"><label><span>{0}</span><output>{shown}</output><input type=\"range\" data-look=\"{path}\" data-unit=\"{unit}\" aria-label=\"{0}\" min=\"{1}\" max=\"{2}\" step=\"{3}\" value=\"{4}\"{5}></label></div>",
            esc(self.w(key)), n(lo), n(hi), n(step), n(value), self.off
        ));
    }

    fn color(&mut self, path: &str, key: &'static str, value: &str, reset: bool) {
        self.out.push_str(&format!("<div class=\"row\"><label>{0} <input type=\"color\" data-look=\"{path}\" aria-label=\"{0}\" value=\"{1}\"{2}></label>", esc(self.w(key)), esc(value), self.off));
        if reset {
            self.button(path, "", "reset", "reset");
        }
        self.out.push_str("</div>");
    }

    fn button(&mut self, path: &str, value: &str, class: &str, key: &'static str) {
        self.out.push_str(&format!("<button type=\"button\" class=\"{class}\" data-look=\"{path}\" data-value=\"{value}\"{}>{}</button>", self.off, esc(self.w(key))));
    }

    fn check(&mut self, path: &str, label: &str, on: bool, yes: &str, no: &str) {
        self.out.push_str(&format!(
            "<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-look=\"{path}\" data-on=\"{yes}\" data-off=\"{}\"{}{}> {}</label></div>",
            esc(no), if on { " checked" } else { "" }, self.off, esc(label)
        ));
    }

    fn choice(&mut self, path: &str, key: &'static str, options: &[(&'static str, &'static str)], chosen: &str) {
        self.out.push_str(&format!("<div class=\"row\"><label>{0} <select data-look=\"{path}\" aria-label=\"{0}\"{1}>", esc(self.w(key)), self.off));
        for (value, name) in options {
            self.out.push_str(&format!("<option value=\"{value}\"{}>{}</option>", if *value == chosen { " selected" } else { "" }, esc(self.w(name))));
        }
        self.out.push_str("</select></label></div>");
    }

    fn number(&mut self, what: &str, key: &'static str, value: f64) {
        self.out.push_str(&format!("<label>{0} <input type=\"number\" data-place=\"{what}\" aria-label=\"{0}\" value=\"{1}\" min=\"0\" step=\"any\"{2}></label>", esc(self.w(key)), n(value), self.off));
    }

    /// A color that may be the series' own.
    fn stop_color(&mut self, path: &str, c: &StopColor, series: bool) {
        match c {
            StopColor::Fixed(c) => self.color(path, "color", c.as_str(), false),
            StopColor::Series => {}
        }
        if series {
            self.check(path, self.w("series_color"), *c == StopColor::Series, "series", "#4cc9f0");
        }
    }

    /// The gradients at `path`; `mark` ones may take the series' color and are linear or radial.
    fn gradients(&mut self, path: &str, list: &[Gradient], mark: bool) {
        self.out.push_str(&format!("<h4>{}</h4>", esc(self.w("gradients"))));
        for (i, g) in list.iter().enumerate() {
            let at = format!("{path}.{i}");
            self.out.push_str(&format!("<fieldset class=\"grad\"><legend>{}</legend>", esc(&self.w("gradient").replacen("{}", &(i + 1).to_string(), 1))));
            let kinds: &[(&str, &str)] = &[("linear", "linear"), ("radial", "radial"), ("conic", "conic")];
            let kind = serde_json::to_value(g.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            self.choice(&format!("{at}.kind"), "shape", &kinds[..if mark { 2 } else { 3 }], &kind);
            if kind != "radial" {
                self.range(&format!("{at}.angle"), "angle", g.angle.rem_euclid(360.0), 0.0, 360.0, 5.0, "°");
            }
            if kind != "linear" {
                self.range(&format!("{at}.center.0"), "center_x", g.center[0], 0.0, 100.0, 1.0, " %");
                self.range(&format!("{at}.center.1"), "center_y", g.center[1], 0.0, 100.0, 1.0, " %");
            }
            for (k, s) in g.stops.iter().enumerate() {
                let sp = format!("{at}.stops.{k}");
                self.out.push_str("<div class=\"stop\">");
                self.stop_color(&format!("{sp}.color"), &s.color, mark);
                self.range(&format!("{sp}.alpha"), "opacity", s.alpha, 0.0, 1.0, 0.01, "%");
                self.range(&format!("{sp}.at"), "at", s.at, 0.0, 100.0, 1.0, " %");
                if g.stops.len() > 2 {
                    self.button(&format!("-{sp}"), "", "reset", "remove");
                }
                self.out.push_str("</div>");
            }
            self.out.push_str("<div class=\"row\">");
            if g.stops.len() < MAX_STOPS {
                self.button(&format!("+{at}.stops"), "", "reset", "add_color");
            }
            self.button(&format!("-{at}"), "", "reset", "remove");
            self.out.push_str("</div></fieldset>");
        }
        if list.len() < MAX_LAYERS {
            self.out.push_str("<div class=\"row\">");
            self.button(&format!("+{path}"), "", "reset", "add_gradient");
            self.out.push_str("</div>");
        }
    }

    fn color_list(&mut self, path: &str, key: &'static str, list: &[Color], reset: bool) {
        self.out.push_str(&format!("<h4>{}</h4><div class=\"swatches\">", esc(self.w(key))));
        for (i, c) in list.iter().enumerate() {
            self.out.push_str(&format!("<input type=\"color\" data-look=\"{path}.{i}\" aria-label=\"{} {}\" value=\"{c}\"{}>", esc(self.w(key)), i + 1, self.off));
        }
        self.out.push_str("</div>");
        if reset {
            self.out.push_str("<div class=\"row\">");
            self.button(path, "", "reset", "reset");
            self.out.push_str("</div>");
        }
    }

    fn backdrop(&mut self, prefix: &str, b: Option<&Backdrop>, own_colors: bool) {
        let shown = b.filter(|b| b.strength > 0.0);
        let kinds = [("none", "none"), ("aurora", "aurora"), ("waves", "waves"), ("constellation", "constellation"), ("drift", "drift"), ("stars", "stars")];
        self.choice(&format!("{prefix}.anim"), "backdrop", &kinds, shown.map_or("none", |b| b.anim.name()));
        let Some(b) = shown else { return };
        self.range(&format!("{prefix}.strength"), "strength", b.strength, 0.05, 1.0, 0.01, "%");
        if b.anim == Anim::Stars {
            let (few, many) = Backdrop::STARS_RANGE;
            self.range(&format!("{prefix}.speed"), "speed", USUAL_TURN / b.seconds, 0.2, 6.0, 0.1, "%");
            self.range(&format!("{prefix}.stars"), "star_count", b.stars.unwrap_or(Backdrop::STARS).into(), few.into(), many.into(), 5.0, "");
        } else {
            self.range(&format!("{prefix}.seconds"), "seconds", b.seconds, 4.0, 120.0, 1.0, " s");
        }
        self.color_list(&format!("{prefix}.colors"), "colors", &look::backdrop_colors(b, &[]), own_colors);
    }
}

/// A theme's tile: the page, a card on it and three of its bars, drawn from what it says.
fn swatch(l: &Look, id: usize) -> String {
    use cobolt_insight::look::color::num;
    let mut defs = String::new();
    let mut paint = |g: Option<&Gradient>, series: &str, flat: &str, name: String| -> String {
        let Some(g) = g else { return flat.to_string() };
        let a = g.angle.to_radians();
        let (dx, dy) = (a.sin() / 2.0, -a.cos() / 2.0);
        defs.push_str(&format!("<linearGradient id=\"{name}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">", num(0.5 - dx), num(0.5 - dy), num(0.5 + dx), num(0.5 + dy)));
        for s in &g.stops {
            let c = match &s.color { StopColor::Series => series, StopColor::Fixed(c) => c.as_str() };
            defs.push_str(&format!("<stop offset=\"{}%\" stop-color=\"{c}\" stop-opacity=\"{}\"/>", num(s.at.clamp(0.0, 100.0)), num(s.alpha)));
        }
        defs.push_str("</linearGradient>");
        format!("url(#{name})")
    };
    let (s, c) = (&l.style, &l.canvas);
    let page_flat = c.color.as_ref().map_or("#0a0f1d", Color::as_str);
    let page = paint(c.layers.last(), page_flat, page_flat, format!("sw{id}p"));
    let bg = s.bg.as_ref().map_or_else(|| contrast::hex(contrast::DEFAULT_CARD), |c| c.to_string());
    let card = paint(s.layers.first(), &bg, "none", format!("sw{id}c"));
    let colors: Vec<String> = cobolt_insight::contrast::palette(Default::default()).into_iter().map(contrast::hex).collect();
    let mut bars = String::new();
    for (i, h) in [14.0, 22.0, 17.0].into_iter().enumerate() {
        let series = s.colors.get(i).map_or(colors[i % colors.len()].clone(), |c| c.to_string());
        let fill = paint(s.fills.get(i % s.fills.len().max(1)), &series, &series, format!("sw{id}m{i}"));
        bars.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"{h}\" rx=\"{}\" fill=\"{fill}\"/>", 22 + i * 15, num(41.0 - h), num(s.mark_radius.unwrap_or(2.0).min(5.0))));
    }
    let r = num((s.radius.unwrap_or(10.0) / 2.5).min(12.0));
    let line = s.border.as_ref().filter(|b| b.width > 0.0).map_or(String::new(), |b| format!(" stroke=\"{}\" stroke-opacity=\"{}\"", b.color, num(b.alpha.max(0.25))));
    let alpha = num(s.bg_alpha.unwrap_or(1.0) * s.opacity.unwrap_or(1.0));
    format!(
        "<svg viewBox=\"0 0 84 54\" aria-hidden=\"true\" focusable=\"false\"><defs>{defs}</defs><rect width=\"84\" height=\"54\" fill=\"{page_flat}\"/><rect width=\"84\" height=\"54\" fill=\"{page}\"/><rect x=\"12\" y=\"7\" width=\"60\" height=\"40\" rx=\"{r}\" fill=\"{bg}\" fill-opacity=\"{alpha}\"/><rect x=\"12\" y=\"7\" width=\"60\" height=\"40\" rx=\"{r}\" fill=\"{card}\"{line}/>{bars}</svg>"
    )
}

/// The Styles tab for the visuals `ids` on form factor `ff`; with none, the insight's look, for the Page panel.
pub fn pane(doc: &Doc, ids: &[&str], ff: FormFactor, editing: Option<&Editing>, t: &Texts) -> String {
    let theme = &doc.insight.theme;
    let ids: Vec<&str> = ids.iter().copied().filter(|id| locate(doc, id).is_some()).collect();
    let mut p = Pane { code: t.code, off: if doc.read_only.is_some() { " disabled" } else { "" }, out: String::from("<div class=\"fmt look\">") };
    if let Some(e) = editing {
        css_editor(&mut p, e);
        p.out.push_str("</div>");
        return p.out;
    }
    match ids.as_slice() {
        [] => {}
        [id] => {
            let title = locate(doc, id).map_or("", |(pi, vi)| doc.insight.pages[pi].visuals[vi].title.as_str());
            p.out.push_str(&format!("<h3 class=\"of\">{} <b>{}</b></h3>", esc(crate::design_texts::word(t.code, "style_of")), esc(title)));
        }
        many => p.out.push_str(&format!("<h3 class=\"of\">{}</h3>", esc(&p.w("selected").replacen("{}", &many.len().to_string(), 1)))),
    }
    gallery(&mut p, doc, &ids);
    let Some(first) = ids.first() else {
        page_sections(&mut p, theme);
        p.out.push_str("</div>");
        return p.out;
    };
    let none = Style::default();
    let mine = own(doc, first).unwrap_or(&none);
    let s = look::resolve(theme, Some(mine));
    let colors = card_colors(theme, Some(mine));

    p.open("card", p.w("card"));
    p.color("bg", "color", &contrast::hex(s.bg.as_ref().map_or(contrast::DEFAULT_CARD, |c| { let (r, g, b) = c.rgb(); [r, g, b] })), mine.bg.is_some());
    p.range("opacity", "opacity", s.opacity.unwrap_or(1.0), 0.0, 1.0, 0.01, "%");
    p.color("ink", "text", &contrast::hex(colors.ink), mine.ink.is_some());
    let low = if colors.flagged() { " low" } else { "" };
    p.out.push_str(&format!("<p class=\"contrast{low}\">{}</p>", esc(&crate::format::contrast_text(colors.ratio, t))));
    p.range("radius", "corners", s.radius.unwrap_or(10.0), 0.0, 40.0, 1.0, " px");
    p.range("blur", "blur_behind", s.blur.unwrap_or(0.0), 0.0, 40.0, 1.0, " px");
    p.out.push_str(&format!("<h4>{}</h4>", esc(p.w("border"))));
    let width = s.border.as_ref().map_or(0.0, |b| b.width);
    p.range("border.width", "width", width, 0.0, 8.0, 0.5, " px");
    if let Some(b) = s.border.as_ref().filter(|b| b.width > 0.0) {
        p.color("border.color", "color", b.color.as_str(), false);
        p.range("border.alpha", "opacity", b.alpha, 0.0, 1.0, 0.01, "%");
    }
    p.gradients("layers", &s.layers, false);
    p.close();

    p.open("marks", p.w("marks"));
    let scheme = locate(doc, first).map(|(pi, vi)| doc.insight.pages[pi].visuals[vi].scheme).unwrap_or_default();
    p.color_list("colors", "series_colors", &palette(&s, scheme), !mine.colors.is_empty());
    p.range("markOpacity", "opacity", s.mark_opacity.unwrap_or(1.0), 0.0, 1.0, 0.01, "%");
    p.range("markRadius", "corners", s.mark_radius.unwrap_or(2.0), 0.0, 24.0, 1.0, " px");
    p.gradients("fills", &s.fills, true);
    p.close();

    p.open("shadow_glow", p.w("shadow_glow"));
    for (key, v) in [("shadow", &s.shadow), ("markShadow", &s.mark_shadow)] {
        let v = v.as_ref().filter(|v| v.alpha > 0.0);
        p.check(key, p.w(key), v.is_some(), "on", "off");
        if let Some(v) = v {
            p.color(&format!("{key}.color"), "color", v.color.as_str(), false);
            p.range(&format!("{key}.alpha"), "opacity", v.alpha, 0.01, 1.0, 0.01, "%");
            p.range(&format!("{key}.blur"), "softness", v.blur, 0.0, 80.0, 1.0, " px");
            p.range(&format!("{key}.x"), "across", v.x, -40.0, 40.0, 1.0, " px");
            p.range(&format!("{key}.y"), "down", v.y, -40.0, 40.0, 1.0, " px");
        }
    }
    for (key, v) in [("glow", &s.glow), ("markGlow", &s.mark_glow)] {
        let v = v.as_ref().filter(|v| v.alpha > 0.0);
        p.check(key, p.w(key), v.is_some(), "on", "off");
        if let Some(v) = v {
            p.stop_color(&format!("{key}.color"), &v.color, true);
            p.range(&format!("{key}.size"), "size", v.size, 1.0, 80.0, 1.0, " px");
            p.range(&format!("{key}.alpha"), "opacity", v.alpha, 0.01, 1.0, 0.01, "%");
        }
    }
    p.close();

    p.open("motion", p.w("motion"));
    fn options<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<(&'static str, &'static str)> {
        // A linear pace is not a linear gradient: "Even".
        all.iter().map(|v| name(*v)).map(|w| (w, if w == "linear" { "even" } else { w })).collect()
    }
    p.choice("hover", "hover", &options(Hover::ALL, Hover::name), s.hover.unwrap_or(Hover::None).name());
    p.choice("markHover", "markHover", &options(MarkHover::ALL, MarkHover::name), s.mark_hover.unwrap_or(MarkHover::None).name());
    p.choice("enter", "enter", &options(Enter::ALL, Enter::name), s.enter.unwrap_or(Enter::Grow).name());
    p.choice("ease", "ease", &options(Ease::ALL, Ease::name), s.ease.unwrap_or(Ease::Out).name());
    p.range("enterMs", "enterMs", s.enter_ms.unwrap_or(600.0), 100.0, 3000.0, 50.0, " ms");
    p.check("stagger", p.w("stagger"), s.stagger.unwrap_or(false), "true", "false");
    p.choice("idle", "idle", &options(Idle::ALL, Idle::name), s.idle.unwrap_or(Idle::None).name());
    let play = esc(p.w("play"));
    p.out.push_str(&format!("<div class=\"row\"><button type=\"button\" class=\"btn\" data-act=\"play\">{play}</button></div>"));
    p.close();

    p.open("backdrop", p.w("backdrop"));
    p.backdrop("backdrop", s.backdrop.as_ref(), mine.backdrop.as_ref().is_some_and(|b| !b.colors.is_empty()));
    p.close();

    if let ([id], Some((pi, _))) = (ids.as_slice(), locate(doc, first)) {
        position(&mut p, &cards(&doc.insight.pages[pi], ff), id, ff, t);
    }
    if ids.len() == 1 && doc.insight.pages.iter().map(|p| p.visuals.len()).sum::<usize>() > 1 {
        p.out.push_str(&format!("<div class=\"row\"><button type=\"button\" class=\"btn every\" data-look=\"every\" data-value=\"\"{}>{}</button></div>", p.off, esc(crate::design_texts::word(t.code, "every"))));
    }
    p.out.push_str("</div>");
    p.out
}

fn palette(s: &Style, scheme: cobolt_insight::model::Scheme) -> Vec<Color> {
    if s.colors.is_empty() {
        contrast::palette(scheme).into_iter().filter_map(|c| Color::parse(&contrast::hex(c))).take(8).collect()
    } else {
        s.colors.clone()
    }
}

fn gallery(p: &mut Pane, doc: &Doc, ids: &[&str]) {
    let theme = &doc.insight.theme;
    let hint = match ids.len() {
        0 => p.w("themes_all").to_string(),
        1 => p.w("themes_one").to_string(),
        k => p.w("themes_many").replacen("{}", &k.to_string(), 1),
    };
    // On when every selected visual wears it.
    let worn = |id: &&str| own(doc, id).and_then(|s| s.theme.clone()).unwrap_or_default();
    let now = match ids {
        [] => theme.look.clone().unwrap_or_default(),
        [first, rest @ ..] => if rest.iter().all(|r| worn(r) == worn(first)) { worn(first) } else { "\u{0}".into() },
    };
    p.out.push_str(&format!("<h3>{}</h3><p class=\"hint\">{}</p><div class=\"themes\">", esc(p.w("themes")), esc(&hint)));
    let none = if ids.is_empty() { (p.w("no_theme"), Look::default()) } else { (p.w("inherit"), look::named(theme, theme.look.as_deref())) };
    let mut tiles = vec![(String::new(), none.0.to_string(), none.1)];
    tiles.extend(theme.themes.iter().map(|t| (t.name.clone(), t.name.clone(), look::named(theme, Some(&t.name)))));
    // One of the insight's own hides a built-in of its name.
    tiles.extend(BUILT_IN.iter().filter(|(b, _)| !theme.themes.iter().any(|t| t.name == *b)).map(|(b, _)| {
        let mut shown = b.to_string();
        shown[..1].make_ascii_uppercase();
        (b.to_string(), shown, look::named(theme, Some(b)))
    }));
    for (i, (name, shown, l)) in tiles.iter().enumerate() {
        let on = *name == now;
        p.out.push_str(&format!(
            "<button type=\"button\" class=\"theme{}\" data-look=\"theme\" data-value=\"{}\" aria-pressed=\"{on}\" title=\"{2}\"{3}>{4}<span>{2}</span></button>",
            if on { " on" } else { "" }, esc(name), esc(shown), p.off, swatch(l, i)
        ));
    }
    p.out.push_str("</div>");
    if !p.off.is_empty() {
        return;
    }
    p.out.push_str(&format!("<div class=\"row acts\"><button type=\"button\" class=\"reset\" data-act=\"save-as\">{}</button><button type=\"button\" class=\"reset\" data-act=\"new-css\">{}</button><label class=\"reset file\">{}<input type=\"file\" accept=\".css,text/css\" data-act=\"import-css\"></label></div>",
        esc(p.w("save_as")), esc(p.w("new_css")), esc(p.w("import_css"))));
    for t in &theme.themes {
        p.out.push_str(&format!("<div class=\"row acts\"><button type=\"button\" class=\"reset\" data-act=\"edit-css\" data-name=\"{0}\">{1}</button><button type=\"button\" class=\"reset\" data-act=\"delete-css\" data-name=\"{0}\">{2}</button></div>",
            esc(&t.name), esc(&p.w("edit_css").replacen("{}", &t.name, 1)), esc(&p.w("delete_css").replacen("{}", &t.name, 1))));
    }
}

/// The insight's page: its color, gradients and animation.
fn page_sections(p: &mut Pane, theme: &Theme) {
    let c = look::canvas(theme);
    let set = theme.canvas != Canvas { image: theme.canvas.image.clone(), ..Canvas::default() };
    p.open("page", p.w("page"));
    p.color("canvas.color", "color", c.color.as_ref().map_or("#0a0f1d", Color::as_str), false);
    p.gradients("canvas.layers", &c.layers, false);
    p.backdrop("canvas", look::canvas_backdrop(&c).as_ref(), false);
    page_image(p, &c);
    if set {
        p.out.push_str("<div class=\"row\">");
        p.button("canvas", "", "reset", "reset");
        p.out.push_str("</div>");
    }
    p.close();
}

/// The vector image behind the page (§4.4): none, one of the Studio's patterns, or the person's own SVG file.
fn page_image(p: &mut Pane, c: &Canvas) {
    let shown = look::canvas_image(c);
    let own = c.image.as_ref().filter(|i| svg::pattern_of(i).is_none());
    let now = shown.map_or("none", |i| svg::pattern_of(i).unwrap_or("own"));
    p.out.push_str(&format!("<div class=\"row\"><label>{0} <select data-look=\"canvas.picture\" aria-label=\"{0}\"{1}>", esc(p.w("picture")), p.off));
    let names = std::iter::once(("none", p.w("none"))).chain(svg::PATTERNS.map(|n| (n, p.w(n)))).chain(own.map(|i| ("own", i.name.as_str())));
    let options: String = names.map(|(value, name)| format!("<option value=\"{value}\"{}>{}</option>", if value == now { " selected" } else { "" }, esc(name))).collect();
    p.out.push_str(&options);
    p.out.push_str("</select></label></div>");
    if let Some(i) = shown {
        let fit = match i.fit { Fit::Cover => "cover", Fit::Contain => "contain", Fit::Tile => "tile" };
        p.choice("canvas.fit", "fit", &[("cover", "cover"), ("contain", "contain"), ("tile", "tile")], fit);
        p.range("canvas.pictureOpacity", "opacity", i.opacity, 0.05, 1.0, 0.01, "%");
    }
    if p.off.is_empty() {
        p.out.push_str(&format!("<div class=\"row acts\"><label class=\"reset file\">{}<input type=\"file\" accept=\".svg,image/svg+xml\" data-act=\"import-svg\"></label></div>", esc(p.w("import_svg"))));
    }
    p.out.push_str(&format!("<p class=\"fnote\">{}</p>", esc(p.w("picture_note"))));
}

fn css_editor(p: &mut Pane, e: &Editing) {
    p.out.push_str(&format!(
        "<h3>{0}</h3><div class=\"row\"><label>{1} <input type=\"text\" data-css=\"name\" maxlength=\"40\" value=\"{2}\"></label></div><div class=\"row\"><label>{0} <textarea data-css=\"text\" rows=\"24\" spellcheck=\"false\" wrap=\"off\">{3}</textarea></label></div>{4}",
        esc(p.w("theme_css")), esc(p.w("theme_name")), esc(&e.name), esc(&e.css), verdict(p.code, &e.css)
    ));
    p.out.push_str(&format!("<div class=\"row acts\"><button type=\"button\" class=\"btn pri\" data-act=\"save-css\">{}</button><button type=\"button\" class=\"btn\" data-act=\"cancel-css\">{}</button></div>", esc(p.w("save")), esc(p.w("cancel"))));
}

/// What a theme's CSS has wrong, or that it reads.
pub fn verdict(code: &str, text: &str) -> String {
    let problems = look::css_problems(text);
    if problems.is_empty() {
        return format!("<p class=\"contrast css-says\" role=\"status\">{}</p>", esc(word(code, "css_ok")));
    }
    let list: String = problems.iter().map(|m| format!("<li>{}</li>", esc(m))).collect();
    format!("<ul class=\"needs css-says\" role=\"status\">{list}</ul>")
}

fn position(p: &mut Pane, all: &[Card], id: &str, ff: FormFactor, t: &Texts) {
    let Some(c) = all.iter().find(|c| c.visual.id == id) else { return };
    let name = match ff { FormFactor::Desktop => t.ff_desktop, FormFactor::Tablet => t.ff_tablet, FormFactor::Phone => t.ff_phone };
    p.open("position", &p.w("position").replacen("{}", name, 1));
    let label = p.w("free");
    p.out.push_str(&format!("<div class=\"row\"><label class=\"check\"><input type=\"checkbox\" data-place=\"free\"{}{}> {}</label></div><div class=\"place\">", if c.free.is_some() { " checked" } else { "" }, p.off, esc(label)));
    if let Some(f) = c.free {
        p.number("x", "left_pct", f.x);
        p.number("y", "top_px", f.y);
        p.number("w", "width_pct", f.w);
        p.number("h", "height_px", f.h);
    } else {
        p.number("x", "column", f64::from(c.cell.x) + 1.0);
        p.number("y", "row", f64::from(c.cell.y) + 1.0);
        p.number("w", "columns", f64::from(c.cell.w));
        p.number("h", "rows", f64::from(c.cell.h));
    }
    p.out.push_str("</div>");
    if c.free.is_some() {
        p.out.push_str(&format!("<div class=\"row\"><button type=\"button\" class=\"reset\" data-place=\"front\"{2}>{0}</button><button type=\"button\" class=\"reset\" data-place=\"back\"{2}>{1}</button></div>", esc(p.w("front")), esc(p.w("back")), p.off));
    }
    p.out.push_str(&format!("<p class=\"hint\">{}</p>", esc(p.w("drag_hint"))));
    p.close();
}

// ── the changes ─────────────────────────────────────────────────────────────

/// What a part of the look starts as when nothing under it says.
fn start_of(top: &str, shown: &Style, scheme: cobolt_insight::model::Scheme) -> Value {
    match top {
        "shadow" => json!({"x": 0, "y": 12, "blur": 28, "color": "#000000", "alpha": 0.4}),
        "markShadow" => json!({"x": 0, "y": 4, "blur": 6, "color": "#000000", "alpha": 0.45}),
        "glow" => json!({"color": "series", "size": 24, "alpha": 0.45}),
        "markGlow" => json!({"color": "series", "size": 12, "alpha": 0.6}),
        "border" => json!({"color": "#94aad2", "alpha": 0.35, "width": 1}),
        "backdrop" => json!(Backdrop::new(Anim::Aurora)),
        "colors" => json!(palette(shown, scheme)),
        _ => json!([]),
    }
}

/// One turn at a speed of 100 %, in seconds. The file holds the turn; a control for stars shows how fast they are.
const USUAL_TURN: f64 = 24.0;

/// The strength an animation starts with after `was`: stars need more of it than what covers the page.
fn strength_after(was: Option<Anim>, now: Anim, strength: f64) -> f64 {
    if (was == Some(Anim::Stars)) == (now == Anim::Stars) { strength } else { Backdrop::new(now).strength }
}

/// A control's text as the file holds it: numbers and yes or no by the setting's name.
fn typed(path: &[&str], value: &str) -> Result<Value, String> {
    let leaf = path.last().copied().unwrap_or_default();
    let number = matches!(leaf, "alpha" | "at" | "angle" | "x" | "y" | "blur" | "size" | "width" | "opacity" | "bgAlpha" | "markOpacity" | "radius" | "markRadius" | "enterMs" | "seconds" | "strength")
        || (path.len() > 1 && path[path.len() - 2] == "center");
    Ok(match leaf {
        "stagger" => json!(value == "true"),
        "stars" => json!(value.trim().parse::<u32>().map_err(|_| format!("{value} is not a number of stars"))?),
        _ if number => json!(value.trim().parse::<f64>().map_err(|_| format!("{value} is not a number"))?),
        _ => json!(value),
    })
}

fn at<'v>(root: &'v mut Value, path: &[&str]) -> Result<&'v mut Value, String> {
    path.iter().try_fold(root, |v, k| match v {
        Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
        Value::Object(o) => o.get_mut(*k),
        _ => None,
    }).ok_or_else(|| format!("the style has no {}", path.join(".")))
}

/// Changes `path` in `root`: sets it, or with a leading `+` adds an item to the list there, or with `-` removes the item.
fn edit(root: &mut Value, how: char, path: &[&str], value: &str) -> Result<(), String> {
    let (leaf, parent) = path.split_last().ok_or("no setting named")?;
    if how == '+' {
        let list = at(root, path)?.as_array_mut().ok_or("not a list")?;
        let new = match *leaf {
            "layers" => json!({"kind": "linear", "angle": 135, "stops": [{"color": "#4cc9f0", "alpha": 0.35, "at": 0}, {"color": "#7c3aed", "alpha": 0.08, "at": 100}]}),
            "fills" => json!({"kind": "linear", "angle": 180, "stops": [{"color": "series", "at": 0}, {"color": "series", "alpha": 0.35, "at": 100}]}),
            "stops" => list.last().cloned().ok_or("no color to follow")?,
            other => return Err(format!("nothing is added to {other}")),
        };
        list.push(new);
        if *leaf == "stops" {
            // Spread evenly again: the new one at the end.
            let last = (list.len() - 1) as f64;
            for (i, s) in list.iter_mut().enumerate() {
                s["at"] = json!((i as f64 / last * 100.0).round());
            }
        }
        return Ok(());
    }
    let holder = at(root, parent)?;
    if how == '-' {
        let i: usize = leaf.parse().map_err(|_| "no such item")?;
        let list = holder.as_array_mut().filter(|a| i < a.len()).ok_or("no such item")?;
        list.remove(i);
        return Ok(());
    }
    let new = typed(path, value)?;
    match holder {
        Value::Object(o) => {
            o.insert(leaf.to_string(), new);
        }
        Value::Array(a) => *leaf.parse::<usize>().ok().and_then(|i| a.get_mut(i)).ok_or("no such item")? = new,
        _ => return Err("no such setting".into()),
    }
    // Colors stay in the order of their places.
    if *leaf == "at" {
        if let Some(stops) = at(root, &parent[..parent.len() - 1])?.as_array_mut() {
            stops.sort_by(|a, b| a["at"].as_f64().partial_cmp(&b["at"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        }
    }
    Ok(())
}

/// One visual's style after `what` = `value`.
fn restyle(theme: &Theme, own: Option<&Style>, scheme: cobolt_insight::model::Scheme, what: &str, value: &str) -> Result<Option<Style>, String> {
    if what == "theme" {
        return Ok((!value.is_empty()).then(|| Style { theme: Some(value.to_string()), ..Style::default() }));
    }
    let how = what.chars().next().filter(|c| "+-".contains(*c)).unwrap_or('=');
    let path: Vec<&str> = what.trim_start_matches(['+', '-']).split('.').collect();
    let top = path[0];
    let mine = own.cloned().unwrap_or_default();
    let shown = look::resolve(theme, Some(&mine));
    let mut v = serde_json::to_value(&mine).map_err(|e| e.to_string())?;
    let o = v.as_object_mut().ok_or("a style is an object")?;
    let shown_top = serde_json::to_value(&shown).ok().and_then(|s| s.get(top).cloned());
    let seen = |s: &Style| match top {
        "shadow" => s.shadow.as_ref().is_some_and(|x| x.alpha > 0.0),
        "markShadow" => s.mark_shadow.as_ref().is_some_and(|x| x.alpha > 0.0),
        "glow" => s.glow.as_ref().is_some_and(|x| x.alpha > 0.0),
        "markGlow" => s.mark_glow.as_ref().is_some_and(|x| x.alpha > 0.0),
        _ => s.backdrop.as_ref().is_some_and(|x| x.strength > 0.0),
    };
    let toggle = path.len() == 1 && ["on", "off"].contains(&value) && ["shadow", "markShadow", "glow", "markGlow"].contains(&top);
    let anim = top == "backdrop" && path.get(1) == Some(&"anim");
    if toggle || (anim && value == "none") {
        o.remove(top);
        let without: Style = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        let theme_has = seen(&look::resolve(theme, Some(&without)));
        let wanted = value == "on";
        if wanted != theme_has {
            // On where the theme has none, or off where it has one: its own, or one that shows nothing.
            let mut new = start_of(top, &shown, scheme);
            if !wanted {
                new[if anim { "strength" } else { "alpha" }] = json!(0);
            }
            v[top] = new;
        }
    } else if path.len() == 1 && how == '=' {
        if value.is_empty() {
            o.remove(top);
        } else {
            o.insert(top.to_string(), typed(&path, value)?);
        }
    } else {
        if !o.contains_key(top) {
            let start = shown_top.filter(|s| !s.is_null() && (top == "colors" || s.as_array().is_none_or(|a| !a.is_empty()))).unwrap_or_else(|| start_of(top, &shown, scheme));
            o.insert(top.to_string(), start);
        }
        if anim && v[top]["strength"].as_f64() == Some(0.0) {
            v[top] = start_of(top, &shown, scheme);
        }
        if let (true, Some(now)) = (anim, Anim::from_name(value)) {
            let was = v[top]["anim"].as_str().and_then(Anim::from_name);
            v[top]["strength"] = json!(strength_after(was, now, v[top]["strength"].as_f64().unwrap_or_default()));
        }
        if path.ends_with(&["colors"]) || (path.len() == 3 && path[1] == "colors") {
            backdrop_colors(&mut v[top], shown.backdrop.as_ref(), path.len() == 2);
        }
        if !(path == ["backdrop", "colors"]) {
            edit(&mut v, how, &path, value)?;
        }
    }
    let mut s: Style = serde_json::from_value(v).map_err(|e| e.to_string())?;
    // The last gradient taken off leaves a card, or marks, with none, not the theme's again.
    if how == '-' && path.len() == 2 {
        let now = look::resolve(theme, Some(&s));
        if top == "layers" && s.layers.is_empty() && !now.layers.is_empty() {
            s.bg = shown.bg.clone().or_else(|| Color::parse(&contrast::hex(contrast::DEFAULT_CARD)));
            s.bg_alpha = shown.bg_alpha;
            s.ink = s.ink.or(shown.ink);
        } else if top == "fills" && s.fills.is_empty() && !now.fills.is_empty() {
            s.fills = vec![Gradient::linear(180.0, StopColor::Series, StopColor::Series)];
        }
    }
    if let Some((k, m)) = look::style_problems(&s).into_iter().next() {
        return Err(format!("{k}: {m}"));
    }
    Ok((s != Style::default()).then_some(s))
}

/// Before one of an animation's colors changes, the ones it shows are written; `clear` drops them.
fn backdrop_colors(v: &mut Value, shown: Option<&Backdrop>, clear: bool) {
    if clear {
        if let Some(o) = v.as_object_mut() {
            o.remove("colors");
        }
    } else if v.get("colors").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        let b = shown.cloned().unwrap_or_else(|| Backdrop::new(Anim::Aurora));
        v["colors"] = json!(look::backdrop_colors(&b, &[]));
    }
}

/// The page after `canvas.…` = `value`; the theme's, when it is the one that shows, is the start.
fn repaint(theme: &Theme, what: &str, value: &str) -> Result<Canvas, String> {
    let mut image = theme.canvas.image.clone();
    let how = what.chars().next().filter(|c| "+-".contains(*c)).unwrap_or('=');
    let full: Vec<&str> = what.trim_start_matches(['+', '-']).split('.').collect();
    let Some(path) = full.get(1..).filter(|p| !p.is_empty()) else { return Ok(Canvas { image, ..Canvas::default() }) };
    let mut c = look::canvas(theme);
    if path == ["anim"] {
        let was = look::canvas_backdrop(&c).map(|b| b.anim);
        c.anim = Anim::from_name(value);
        if let (Some(now), Some(s)) = (c.anim, c.strength) {
            c.strength = Some(strength_after(was, now, s));
        }
        c.kind = if c.anim.is_some() { CanvasKind::Anim } else { CanvasKind::Color };
    } else if path == ["picture"] {
        c.kind = if value == "none" { CanvasKind::Color } else { CanvasKind::Image };
        if let Some(p) = svg::pattern(value) {
            image = Some(p);
        }
    } else if path == ["file"] {
        let v: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
        let name = v["name"].as_str().unwrap_or_default().chars().take(120).collect();
        let svg = svg::clean(v["svg"].as_str().unwrap_or_default())?.svg;
        let shown = image.filter(|_| c.kind == CanvasKind::Image);
        image = Some(CanvasImage { name, svg, fit: shown.as_ref().map_or(Fit::Cover, |i| i.fit), opacity: shown.map_or(1.0, |i| i.opacity) });
        c.kind = CanvasKind::Image;
    } else if let (["fit"], Some(i)) = (path, &mut image) {
        i.fit = serde_json::from_value(json!(value)).map_err(|e| e.to_string())?;
    } else if let (["pictureOpacity"], Some(i)) = (path, &mut image) {
        i.opacity = value.parse().map_err(|_| format!("\"{value}\" is not a number"))?;
    } else {
        let shown = look::canvas_backdrop(&c);
        let mut v = serde_json::to_value(&c).map_err(|e| e.to_string())?;
        if path[0] == "layers" && v.get("layers").is_none() {
            v["layers"] = json!([]);
        }
        if path[0] == "colors" {
            backdrop_colors(&mut v, shown.as_ref(), false);
        }
        edit(&mut v, how, path, value)?;
        c = serde_json::from_value(v).map_err(|e| e.to_string())?;
    }
    // Nothing set is the theme's page: one taken back to nothing says its color.
    if c.color.is_none() && c.layers.is_empty() {
        c.color = Color::parse(&contrast::hex(look::DEFAULT_CANVAS));
    }
    c.image = image;
    Ok(c)
}

fn theme_patch(theme: &Theme) -> Result<Value, String> {
    Ok(json!({"op": "add", "path": "/theme", "value": serde_json::to_value(theme).map_err(|e| e.to_string())?}))
}

fn style_ops(ops: &mut Vec<Value>, doc: &Doc, id: &str, new: Option<&Style>) -> Result<(), String> {
    let (pi, vi) = locate(doc, id).ok_or_else(|| format!("the insight has no visual {id}"))?;
    let path = format!("/pages/{pi}/visuals/{vi}");
    let had = doc.insight.pages[pi].visuals[vi].style.is_some();
    if new.is_none() && !had {
        return Ok(());
    }
    ops.push(json!({"op": "test", "path": format!("{path}/id"), "value": id}));
    ops.push(match new {
        Some(s) => json!({"op": "add", "path": format!("{path}/style"), "value": s}),
        None => json!({"op": "remove", "path": format!("{path}/style")}),
    });
    Ok(())
}

/// Applies `what` = `value` to the visuals `ids`, or to the insight when there are none. `every` gives the first one's
/// style to every other visual of the insight.
pub fn change(doc: &Doc, ids: &[&str], what: &str, value: &str, t: &Texts) -> Result<Changed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let theme = &doc.insight.theme;
    // The file holds how long a star takes, not how fast it is.
    let turn;
    let (what, value) = match what.strip_suffix(".speed") {
        Some(top) => {
            let speed = value.trim().parse::<f64>().ok().filter(|v| *v > 0.0).ok_or_else(|| format!("{value} is not a speed"))?;
            turn = (format!("{top}.seconds"), n((USUAL_TURN / speed * 10.0).round() / 10.0));
            (turn.0.as_str(), turn.1.as_str())
        }
        None => (what, value),
    };
    if what == "theme" {
        if let Some(why) = look::unknown(theme, Some(value).filter(|v| !v.is_empty())) {
            return Err(why);
        }
    }
    let mut ops = Vec::new();
    let mut message = word(t.code, "changed").to_string();
    if ids.is_empty() {
        let mut new = theme.clone();
        if what == "theme" {
            new.look = Some(value.to_string()).filter(|v| !v.is_empty());
            new.card = None;
            new.ink = None;
            new.canvas = Canvas { image: theme.canvas.image.clone(), ..Canvas::default() };
        } else {
            new.canvas = repaint(theme, what, value)?;
        }
        if what == "canvas.file" {
            // What the cleaning took out of the file, said once.
            let v: Value = serde_json::from_str(value).unwrap_or_default();
            let removed = svg::clean(v["svg"].as_str().unwrap_or_default()).map_or(0, |c| c.removed);
            let name = v["name"].as_str().unwrap_or_default();
            message = match removed {
                0 => word(t.code, "picture_added").replacen("{}", name, 1),
                n => word(t.code, "picture_cleaned").replacen("{}", name, 1).replacen("{}", &n.to_string(), 1),
            };
        }
        if let Some((k, m)) = look::problems(&new).into_iter().find(|(k, _)| k.starts_with("canvas")) {
            return Err(format!("{k}: {m}"));
        }
        ops.push(theme_patch(&new)?);
    } else if what == "every" {
        // One visual's own style on every other; one that follows the insight takes the others' own away.
        let style = own(doc, ids[0]);
        for v in doc.insight.pages.iter().flat_map(|p| &p.visuals).filter(|v| v.id != ids[0] && v.style.as_ref() != style) {
            style_ops(&mut ops, doc, &v.id, style)?;
        }
        message = crate::design_texts::word(t.code, "every_done").to_string();
    } else {
        for id in ids {
            let (pi, vi) = locate(doc, id).ok_or_else(|| format!("the insight has no visual {id}"))?;
            let v = &doc.insight.pages[pi].visuals[vi];
            style_ops(&mut ops, doc, id, restyle(theme, v.style.as_ref(), v.scheme, what, value)?.as_ref())?;
        }
    }
    if what == "theme" {
        let shown = match value {
            "" if ids.is_empty() => word(t.code, "no_theme"),
            "" => word(t.code, "inherit"),
            v => v,
        };
        message = word(t.code, "applied").replacen("{}", shown, 1);
        let keep = doc.insight.pages.iter().flat_map(|p| &p.visuals).filter(|v| v.style.is_some()).count();
        if ids.is_empty() && keep > 0 {
            message = format!("{message} {}", word(t.code, "keep_own").replacen("{}", &keep.to_string(), 1));
        }
    }
    Ok(Changed { patch: Value::Array(ops), message })
}

// ── the insight's own themes ────────────────────────────────────────────────

/// What the editor opens with: `from` a theme of the insight's to change, the look of visual `visual` to save, or, with
/// neither, a theme to start from.
pub fn css_of(doc: &Doc, from: Option<&str>, visual: Option<&str>, save: bool) -> Editing {
    let theme = &doc.insight.theme;
    if let Some(t) = from.and_then(|n| theme.themes.iter().find(|t| t.name == n)) {
        return Editing { name: t.name.clone(), css: t.css.clone(), was: t.name.clone() };
    }
    let css = if save {
        let style = look::resolve(theme, visual.and_then(|id| own(doc, id)));
        css::write(&Look { style, canvas: look::canvas(theme) })
    } else {
        BUILT_IN[0].1.to_string()
    };
    let free = (1..).map(|k| if k == 1 { "my-theme".to_string() } else { format!("my-theme-{k}") }).find(|n| look::theme_css(theme, n).is_none()).unwrap_or_default();
    Editing { name: free, css, was: String::new() }
}

/// Saves theme `e`: a new one, or the one named `was` with its new name everywhere it is worn. `wear` puts a new one on
/// the visuals `ids`, or on the insight when there are none.
pub fn save_css(doc: &Doc, e: &Editing, ids: &[&str], t: &Texts) -> Result<Changed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let name = e.name.trim().to_string();
    if BUILT_IN.iter().any(|(b, _)| *b == name) {
        return Err(word(t.code, "built_in").replacen("{}", &name, 1));
    }
    let mut theme = doc.insight.theme.clone();
    let new = CssTheme { name: name.clone(), css: e.css.clone() };
    let at = theme.themes.iter().position(|x| !e.was.is_empty() && x.name == e.was);
    match at {
        Some(i) => theme.themes[i] = new,
        None => theme.themes.push(new),
    }
    if at.is_some() && theme.look.as_deref() == Some(e.was.as_str()) || at.is_none() && ids.is_empty() {
        theme.look = Some(name.clone());
    }
    if at.is_none() && ids.is_empty() {
        (theme.card, theme.ink) = (None, None);
        theme.canvas = Canvas { image: theme.canvas.image.clone(), ..Canvas::default() };
    }
    if let Some((_, m)) = look::problems(&theme).into_iter().find(|(k, _)| k.starts_with("themes")) {
        return Err(m);
    }
    let mut ops = vec![theme_patch(&theme)?];
    if at.is_none() {
        for id in ids {
            style_ops(&mut ops, doc, id, Some(&Style { theme: Some(name.clone()), ..Style::default() }))?;
        }
    } else if e.was != name {
        rewear(&mut ops, doc, &e.was, Some(&name))?;
    }
    Ok(Changed { patch: Value::Array(ops), message: word(t.code, "saved").replacen("{}", &name, 1) })
}

/// Deletes the insight's own theme `name`; what wore it goes back to the insight's theme, or to none.
pub fn delete_css(doc: &Doc, name: &str, t: &Texts) -> Result<Changed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let mut theme = doc.insight.theme.clone();
    let before = theme.themes.len();
    theme.themes.retain(|x| x.name != name);
    if theme.themes.len() == before {
        return Err(look::unknown(&theme, Some(name)).unwrap_or_else(|| word(t.code, "built_in").replacen("{}", name, 1)));
    }
    if theme.look.as_deref() == Some(name) {
        theme.look = None;
    }
    let mut ops = vec![theme_patch(&theme)?];
    rewear(&mut ops, doc, name, None)?;
    Ok(Changed { patch: Value::Array(ops), message: word(t.code, "deleted").replacen("{}", name, 1) })
}

/// Every visual that wears theme `was` wears `now`.
fn rewear(ops: &mut Vec<Value>, doc: &Doc, was: &str, now: Option<&str>) -> Result<(), String> {
    for v in doc.insight.pages.iter().flat_map(|p| &p.visuals) {
        if let Some(s) = v.style.as_ref().filter(|s| s.theme.as_deref() == Some(was)) {
            let s = Style { theme: now.map(str::to_string), ..s.clone() };
            style_ops(ops, doc, &v.id, (s != Style::default()).then_some(&s))?;
        }
    }
    Ok(())
}

// ── placement ───────────────────────────────────────────────────────────────

/// Puts visual `id` somewhere else on form factor `ff`. `what` is `free` (`true` or `false`), one of `x`, `y`, `w` and
/// `h` with its number as the tab shows it, `front`, `back`, or `rect`, all four at once as JSON, as the canvas's
/// drag gives them (a grid's counted from 0).
///
/// On the grid, what the card lands on moves down, and nothing else moves; a form factor that flowed from Desktop then
/// has a place of its own for every card.
pub fn place(doc: &Doc, id: &str, ff: FormFactor, what: &str, value: &str, t: &Texts) -> Result<Changed, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let (pi, vi) = locate(doc, id).ok_or_else(|| format!("the insight has no visual {id}"))?;
    let page = &doc.insight.pages[pi];
    let all = cards(page, ff);
    let me = all.iter().find(|c| c.visual.id == id).ok_or_else(|| format!("{id} is not shown here"))?;
    let rect: Option<Map<String, Value>> = if what == "rect" { Some(serde_json::from_str(value).map_err(|e| e.to_string())?) } else { None };
    let given = |key: &str, now: f64, from: f64| -> Result<f64, String> {
        if let Some(r) = &rect {
            return Ok(r.get(key).and_then(Value::as_f64).unwrap_or(now));
        }
        if what == key {
            return value.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v - from).ok_or_else(|| format!("{value} is not a number"));
        }
        Ok(now)
    };
    let mut ops: Vec<Value> = Vec::new();
    let mut set_free = |vi: usize, f: Option<Free>| -> Result<(), String> {
        let v = &page.visuals[vi];
        let mut map = v.free.clone();
        match f {
            Some(f) => map.insert(ff, f),
            None => map.remove(&ff),
        };
        let path = format!("/pages/{pi}/visuals/{vi}");
        ops.push(json!({"op": "test", "path": format!("{path}/id"), "value": v.id}));
        ops.push(if map.is_empty() { json!({"op": "remove", "path": format!("{path}/free")}) } else { json!({"op": "add", "path": format!("{path}/free"), "value": map}) });
        Ok(())
    };
    let index = |id: &str| page.visuals.iter().position(|v| v.id == id).unwrap_or(vi);
    match (what, me.free) {
        ("free", None) if value == "true" => {
            let z = all.iter().filter_map(|c| c.free).map(|f| f.z + 1).max().unwrap_or(0);
            set_free(vi, Some(free_of(me.cell, ff, z)))?;
        }
        ("free", Some(_)) if value != "true" => {
            set_free(vi, None)?;
            // Its old cell may be taken now: it goes where it lies, and what is there moves down.
            grid(&mut ops, doc, pi, ff, &all, id, me.cell)?;
        }
        ("free", _) => {}
        ("front" | "back", Some(_)) => {
            // The free cards are listed back to front.
            let mut order: Vec<&Card> = all.iter().filter(|c| c.free.is_some() && c.visual.id != id).collect();
            order.insert(if what == "front" { order.len() } else { 0 }, me);
            for (z, c) in order.iter().enumerate() {
                if let Some(f) = c.free.filter(|f| f.z as usize != z) {
                    set_free(index(&c.visual.id), Some(Free { z: (z as u32).min(99), ..f }))?;
                }
            }
        }
        (_, Some(f)) => {
            let r = |v: f64| (v * 100.0).round() / 100.0;
            let w = given("w", f.w, 0.0)?;
            set_free(vi, Some(free_clamp(Free { x: r(given("x", f.x, 0.0)?), y: given("y", f.y, 0.0)?.round(), w: r(w), h: given("h", f.h, 0.0)?.round(), z: f.z })))?;
        }
        (_, None) => {
            let c = me.cell;
            let whole = |v: f64, lo: f64| v.round().clamp(lo, 10_000.0) as u32;
            let cols = ff.columns();
            let w = whole(given("w", f64::from(c.w), 0.0)?, 1.0).min(cols);
            let to = Cell { x: whole(given("x", f64::from(c.x), 1.0)?, 0.0).min(cols - w), y: whole(given("y", f64::from(c.y), 1.0)?, 0.0), w, h: whole(given("h", f64::from(c.h), 0.0)?, 1.0) };
            grid(&mut ops, doc, pi, ff, &all, id, to)?;
        }
    }
    let title = &doc.insight.pages[pi].visuals[vi].title;
    Ok(Changed { patch: Value::Array(ops), message: word(t.code, "moved").replacen("{}", title, 1) })
}

fn grid(ops: &mut Vec<Value>, doc: &Doc, pi: usize, ff: FormFactor, all: &[Card], id: &str, to: Cell) -> Result<(), String> {
    let hit = |a: Cell, b: Cell| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
    let mut placed: Vec<(&str, Cell)> = vec![(id, to)];
    // Top to bottom, as they are listed: each goes down past what it lands on.
    for c in all.iter().filter(|c| c.free.is_none() && c.visual.id != id) {
        let mut cell = c.cell;
        while let Some((_, other)) = placed.iter().find(|(_, p)| hit(*p, cell)) {
            cell.y = other.y + other.h;
        }
        placed.push((&c.visual.id, cell));
    }
    for (id, cell) in placed {
        let vi = doc.insight.pages[pi].visuals.iter().position(|v| v.id == id).ok_or("no such visual")?;
        let v = &doc.insight.pages[pi].visuals[vi];
        if v.layout.get(&ff) == Some(&cell) {
            continue;
        }
        let mut layout = v.layout.clone();
        layout.insert(ff, cell);
        ops.push(json!({"op": "test", "path": format!("/pages/{pi}/visuals/{vi}/id"), "value": id}));
        ops.push(json!({"op": "add", "path": format!("/pages/{pi}/visuals/{vi}/layout"), "value": layout}));
    }
    Ok(())
}
