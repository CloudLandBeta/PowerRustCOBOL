// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! How a visual looks in the end (spec 125): the themes, the cascade, and what a host sets on a card and on the page.
//!
//! **The cascade.** A visual wears the theme it names ([`Style::theme`]), or else the insight's ([`Theme::look`]) with
//! the insight's own card and text colors over it. Its own settings go over that ([`resolve`]). A theme replaces the
//! other whole, never mixes with it. A visual that sets its own background leaves the theme's gradients behind.
//!
//! **Themes** are CSS ([`css`]): the built-in ones ([`BUILT_IN`]) and the insight's own ([`Theme::themes`]), which win
//! by name. One that does not read is worn as if it said nothing; Check and Publish say why ([`problems`]).
//!
//! **Nothing here reaches a page as text it could run.** Every value is a number, a word from a list or a color,
//! written back as CSS by this module.

pub mod color;
pub mod css;
pub mod svg;

use crate::contrast::{blend, hex, luminance, Rgb, DEFAULT_CARD};
use crate::model::insight::{Anim, Canvas, CanvasImage, CanvasKind, Theme};
use crate::model::{Backdrop, Border, Color, Glow, Gradient, GradientKind, Page, Shadow, StopColor, Style};

/// A theme, read: how visuals look, and the page behind them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub style: Style,
    pub canvas: Canvas,
}

/// The themes that ship with the Studio, in the order it offers them: a name and its CSS.
pub const BUILT_IN: [(&str, &str); 8] = [
    ("glass", include_str!("../../themes/glass.css")),
    ("midnight", include_str!("../../themes/midnight.css")),
    ("aurora", include_str!("../../themes/aurora.css")),
    ("neon", include_str!("../../themes/neon.css")),
    ("ocean", include_str!("../../themes/ocean.css")),
    ("sunset", include_str!("../../themes/sunset.css")),
    ("executive", include_str!("../../themes/executive.css")),
    ("paper", include_str!("../../themes/paper.css")),
];

/// The page nobody colored: the dark screen of the Studio and of the forms that show an insight.
pub const DEFAULT_CANVAS: Rgb = [0x0a, 0x0f, 0x1d];

/// A background animation's colors, when neither it nor the visual says any.
pub const BACKDROP_COLORS: [&str; 3] = ["#4cc9f0", "#7c3aed", "#f72585"];

/// The CSS of theme `name`: the insight's own, else a built-in one.
pub fn theme_css<'a>(theme: &'a Theme, name: &str) -> Option<&'a str> {
    theme.themes.iter().find(|t| t.name == name).map(|t| t.css.as_str()).or_else(|| BUILT_IN.iter().find(|(n, _)| *n == name).map(|(_, c)| *c))
}

/// Theme `name`, read. One the insight has not, or whose CSS does not read, says nothing.
pub fn named(theme: &Theme, name: Option<&str>) -> Look {
    name.and_then(|n| theme_css(theme, n)).and_then(|c| css::read(c).ok()).unwrap_or_default()
}

/// `over` where it says something, else `under`.
fn merge(over: Style, under: Style) -> Style {
    macro_rules! first {
        ($($f:ident),+) => { Style { $($f: over.$f.or(under.$f),)+ ..Style::default() } };
    }
    let own_background = over.bg.is_some() || !over.layers.is_empty();
    let own_ink = over.ink.is_some();
    let pick = |a: Vec<Gradient>, b: Vec<Gradient>| if a.is_empty() { b } else { a };
    let mut s = Style {
        layers: if own_background { over.layers } else { under.layers },
        bg_alpha: if over.bg.is_some() { over.bg_alpha } else { over.bg_alpha.or(under.bg_alpha) },
        colors: if over.colors.is_empty() { under.colors } else { over.colors },
        fills: pick(over.fills, under.fills),
        ..first!(theme, bg, ink, opacity, blur, radius, border, shadow, glow, mark_opacity, mark_radius, mark_shadow, mark_glow, hover, mark_hover, enter, enter_ms, ease, stagger, idle, backdrop)
    };
    // The theme's text color was chosen for the theme's background.
    if own_background && !own_ink {
        s.ink = None;
    }
    s
}

/// The whole look of a visual whose own settings are `own`, under `theme`.
pub fn resolve(theme: &Theme, own: Option<&Style>) -> Style {
    let own = own.cloned().unwrap_or_default();
    let mut base = match &own.theme {
        Some(name) => named(theme, Some(name)).style,
        None => {
            let insight = Style { bg: theme.card.clone(), ink: theme.ink.clone(), ..Style::default() };
            merge(insight, named(theme, theme.look.as_deref()).style)
        }
    };
    let insight_ink = if own.theme.is_none() { theme.ink.clone() } else { None };
    base.theme = None;
    let mut s = merge(own, base);
    if s.ink.is_none() {
        s.ink = insight_ink;
    }
    s
}

/// The names of the themes `theme` offers: the insight's own, then the built-in ones it has no other of the same name for.
pub fn names(theme: &Theme) -> Vec<&str> {
    let own = theme.themes.iter().map(|t| t.name.as_str());
    own.chain(BUILT_IN.iter().map(|(n, _)| *n).filter(|n| theme.themes.iter().all(|t| t.name != *n))).collect()
}

/// How an insight was designed to look, kept while its reader looks at it in another theme.
#[derive(Debug, Clone)]
pub struct Dress {
    theme: Theme,
    styles: Vec<Option<Style>>,
}

impl Dress {
    pub fn of(theme: &Theme, pages: &[Page]) -> Dress {
        Dress { theme: theme.clone(), styles: pages.iter().flat_map(|p| &p.visuals).map(|v| v.style.clone()).collect() }
    }

    /// Dress `pages`, the ones this was made of, and their `theme` in the theme `name`, or as they were designed. Every
    /// visual and the page behind them wear it, whatever they wore. The colors chosen for another theme go, for its text must be
    /// read on these; corners and movement that a visual has of its own stay.
    pub fn wear(&self, theme: &mut Theme, pages: &mut [Page], name: Option<&str>) -> Result<(), String> {
        if let Some(problem) = unknown(&self.theme, name) {
            return Err(problem);
        }
        *theme = match name {
            Some(n) => Theme { look: Some(n.to_string()), themes: self.theme.themes.clone(), ..Theme::default() },
            None => self.theme.clone(),
        };
        for (v, own) in pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).zip(&self.styles) {
            v.style = match own {
                Some(s) if name.is_some() => Some(Style {
                    radius: s.radius,
                    mark_radius: s.mark_radius,
                    hover: s.hover,
                    mark_hover: s.mark_hover,
                    enter: s.enter,
                    enter_ms: s.enter_ms,
                    ease: s.ease,
                    stagger: s.stagger,
                    idle: s.idle,
                    ..Style::default()
                }),
                own => own.clone(),
            };
        }
        Ok(())
    }

    /// The themes a reader chooses among, each with three of its colors: the page, a card, and the first series.
    pub fn offers(&self) -> Vec<(&str, [String; 3])> {
        names(&self.theme)
            .into_iter()
            .map(|name| {
                let theme = Theme { look: Some(name.to_string()), themes: self.theme.themes.clone(), ..Theme::default() };
                let style = resolve(&theme, None);
                let card = crate::contrast::look_colors(&theme, &style);
                let series = style.colors.first().map_or_else(|| hex(card.ink), |c| c.to_string());
                (name, [hex(page_colors(&canvas(&theme)).0), hex(card.card), series])
            })
            .collect()
    }
}

/// The page behind the visuals: the insight's own canvas, or the theme's when the insight set none.
pub fn canvas(theme: &Theme) -> Canvas {
    let own = &theme.canvas;
    if own.kind == CanvasKind::Color && own.color.is_none() && own.layers.is_empty() {
        let mut c = named(theme, theme.look.as_deref()).canvas;
        c.image = own.image.clone();
        return c;
    }
    own.clone()
}

/// The canvas's animation, when it has one that shows.
pub fn canvas_backdrop(c: &Canvas) -> Option<Backdrop> {
    let anim = c.anim.filter(|_| c.kind == CanvasKind::Anim)?;
    let d = Backdrop::new(anim);
    Some(Backdrop { anim, colors: c.colors.clone(), seconds: c.seconds.unwrap_or(d.seconds), strength: c.strength.unwrap_or(d.strength), stars: c.stars }).filter(|b| b.strength > 0.0)
}

/// The vector image of the page `c`, when that is what it shows.
pub fn canvas_image(c: &Canvas) -> Option<&CanvasImage> {
    c.image.as_ref().filter(|i| c.kind == CanvasKind::Image && i.opacity > 0.0)
}

/// The colors an animation is drawn with: its own, the visual's series', or the default ones.
pub fn backdrop_colors(b: &Backdrop, series: &[Color]) -> Vec<Color> {
    let list = if b.colors.is_empty() { series } else { &b.colors };
    if list.is_empty() {
        BACKDROP_COLORS.iter().filter_map(|c| Color::parse(c)).collect()
    } else {
        list.iter().take(4).cloned().collect()
    }
}

// ── what lies under the text ────────────────────────────────────────────────

/// What text on a card may have under it: the card's color as one, and its darkest and lightest places.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    pub color: Rgb,
    pub dark: Rgb,
    pub light: Rgb,
}

fn rgb(c: &Color) -> Rgb {
    let (r, g, b) = c.rgb();
    [r, g, b]
}

impl Ground {
    pub fn flat(c: Rgb) -> Ground {
        Ground { color: c, dark: c, light: c }
    }

    /// This ground under one of `paints` (a color and its opacity) at any place.
    fn under(self, paints: &[(Rgb, f64)]) -> Ground {
        if paints.is_empty() {
            return self;
        }
        let (mut dark, mut light) = (None::<Rgb>, None::<Rgb>);
        let mut sum = [0.0f64; 3];
        for (c, a) in paints {
            for g in [self.dark, self.light] {
                let x = blend(*c, g, *a);
                if dark.is_none_or(|d| luminance(x) < luminance(d)) {
                    dark = Some(x);
                }
                if light.is_none_or(|l| luminance(x) > luminance(l)) {
                    light = Some(x);
                }
            }
            let mid = blend(*c, self.color, *a);
            for k in 0..3 {
                sum[k] += f64::from(mid[k]);
            }
        }
        let color = sum.map(|v| (v / paints.len() as f64).round() as u8);
        Ground { color, dark: dark.unwrap_or(color), light: light.unwrap_or(color) }
    }

    fn layers(self, layers: &[Gradient], opacity: f64, series: Rgb) -> Ground {
        // The last layer is the lowest.
        layers.iter().rev().fold(self, |g, l| {
            let paints: Vec<(Rgb, f64)> = l.stops.iter().map(|s| (match &s.color { StopColor::Fixed(c) => rgb(c), StopColor::Series => series }, s.alpha * opacity)).collect();
            g.under(&paints)
        })
    }

    /// An animation passes over the ground, or does not.
    fn animated(self, b: Option<&Backdrop>, series: &[Color]) -> Ground {
        // A star is a dot or little more: it passes a letter without hiding it.
        let Some(b) = b.filter(|b| b.strength > 0.0 && b.anim != Anim::Stars) else { return self };
        let mut paints: Vec<(Rgb, f64)> = backdrop_colors(b, series).iter().map(|c| (rgb(c), b.strength)).collect();
        paints.push((self.color, 0.0));
        self.under(&paints)
    }

    /// A picture is over the ground in some places.
    fn pictured(self, image: Option<&CanvasImage>) -> Ground {
        let Some(image) = image else { return self };
        let mut paints: Vec<(Rgb, f64)> = svg::colors(image).into_iter().map(|c| (c, image.opacity)).collect();
        paints.push((self.color, 0.0));
        self.under(&paints)
    }

    /// The lowest contrast `ink` has anywhere on it.
    pub fn ratio(&self, ink: Rgb) -> f64 {
        let (l, lo, hi) = (luminance(ink), luminance(self.dark), luminance(self.light));
        if l > lo && l < hi {
            return 1.0; // somewhere between the two, the ground is the ink's own tone
        }
        crate::contrast::ratio(ink, self.dark).min(crate::contrast::ratio(ink, self.light))
    }

    /// The place of it `ink` reads worst on.
    pub fn worst(&self, ink: Rgb) -> Rgb {
        if crate::contrast::ratio(ink, self.dark) < crate::contrast::ratio(ink, self.light) {
            self.dark
        } else {
            self.light
        }
    }
}

/// The page's own color, which the host paints under its backgrounds and around them, and the ink of what it writes on
/// it: the pages' tabs, the filters and the chips.
pub fn page_colors(c: &Canvas) -> (Rgb, Rgb) {
    let ground = c.color.as_ref().map_or(DEFAULT_CANVAS, rgb);
    (ground, crate::contrast::auto_ink(ground))
}

/// What the page shows behind the visuals.
pub fn canvas_ground(theme: &Theme) -> Ground {
    let c = canvas(theme);
    let base = Ground::flat(c.color.as_ref().map_or(DEFAULT_CANVAS, rgb));
    base.layers(&c.layers, 1.0, DEFAULT_CANVAS).pictured(canvas_image(&c)).animated(canvas_backdrop(&c).as_ref(), &[])
}

/// What a card of look `s` shows under its text, on the page of `theme`.
pub fn card_ground(theme: &Theme, s: &Style) -> Ground {
    let opacity = s.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let alpha = s.bg_alpha.unwrap_or(1.0).clamp(0.0, 1.0) * opacity;
    let bg = s.bg.as_ref().map_or(DEFAULT_CARD, rgb);
    let base = if alpha >= 1.0 { Ground::flat(bg) } else { canvas_ground(theme).under(&[(bg, alpha)]) };
    let series = s.colors.first().map_or(bg, rgb);
    base.layers(&s.layers, opacity, series).animated(s.backdrop.as_ref(), &s.colors)
}

// ── what a host sets ────────────────────────────────────────────────────────

/// The CSS properties a host sets on a card through the CSSOM. Only what the look says: a card with no look has none,
/// and keeps `insight.css`'s. `series` is the color of the visual's first series.
pub fn card_css(s: &Style, series: &Color) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let opacity = s.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let alpha = s.bg_alpha.unwrap_or(1.0) * opacity;
    if !s.layers.is_empty() || alpha < 1.0 {
        let bg = s.bg.clone().or_else(|| Color::parse(&crate::contrast::hex(DEFAULT_CARD))).expect("a color");
        let layers = s.layers.iter().map(|g| css::gradient_css(g, opacity, Some(series)));
        out.push(("background", layers.chain([color::css(&bg, alpha)]).collect::<Vec<_>>().join(", ")));
    }
    if let Some(b) = s.blur.filter(|b| *b > 0.0) {
        out.push(("backdrop-filter", format!("blur({}px)", color::num(b))));
    }
    if let Some(r) = s.radius {
        out.push(("border-radius", format!("{}px", color::num(r))));
    }
    if let Some(b) = &s.border {
        out.push(("border", if b.width > 0.0 { format!("{}px solid {}", color::num(b.width), color::css(&b.color, b.alpha)) } else { "0".into() }));
    }
    if s.shadow.is_some() || s.glow.is_some() {
        let shadow = s.shadow.iter().filter(|x| x.alpha > 0.0).map(|x| format!("{}px {}px {}px {}", color::num(x.x), color::num(x.y), color::num(x.blur), color::css(&x.color, x.alpha)));
        let glow = s.glow.iter().filter(|g| g.alpha > 0.0).map(|g| {
            let c = match &g.color { StopColor::Fixed(c) => c, StopColor::Series => series };
            format!("0 0 {}px {}", color::num(g.size), color::css(c, g.alpha))
        });
        let all: Vec<String> = shadow.chain(glow).collect();
        out.push(("box-shadow", if all.is_empty() { "none".into() } else { all.join(", ") }));
    }
    out
}

/// The `background` of the page, when the insight or its theme gives it one.
pub fn canvas_css(c: &Canvas) -> Option<String> {
    // The picture is on top: a theme's gradients are often opaque.
    let image = canvas_image(c).and_then(svg::paint);
    let parts: Vec<String> = image.into_iter().chain(c.layers.iter().map(|g| css::gradient_css(g, 1.0, None))).chain(c.color.as_ref().map(|c| c.to_string())).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

// ── the checks ──────────────────────────────────────────────────────────────

fn within(out: &mut Vec<(String, String)>, at: &str, v: Option<f64>, lo: f64, hi: f64) {
    if let Some(v) = v.filter(|v| !(lo..=hi).contains(v)) {
        out.push((at.to_string(), format!("{} is not between {} and {}.", color::num(v), color::num(lo), color::num(hi))));
    }
}

fn gradient_problems(out: &mut Vec<(String, String)>, at: &str, list: &[Gradient], mark: bool) {
    if list.len() > 6 {
        out.push((at.to_string(), format!("{} gradients; at most 6 are layered.", list.len())));
    }
    for (i, g) in list.iter().enumerate() {
        if !(2..=8).contains(&g.stops.len()) {
            out.push((format!("{at}[{i}].stops"), format!("{} colors; a gradient has 2 to 8.", g.stops.len())));
        }
        if mark && g.kind == GradientKind::Conic {
            out.push((format!("{at}[{i}].kind"), "A mark's gradient is linear or radial.".into()));
        }
        for (k, s) in g.stops.iter().enumerate() {
            within(out, &format!("{at}[{i}].stops[{k}].alpha"), Some(s.alpha), 0.0, 1.0);
            within(out, &format!("{at}[{i}].stops[{k}].at"), Some(s.at), 0.0, 100.0);
            if k > 0 && s.at < g.stops[k - 1].at {
                out.push((format!("{at}[{i}].stops[{k}].at"), "A stop comes before the one above it.".into()));
            }
        }
        within(out, &format!("{at}[{i}].angle"), Some(g.angle), -360.0, 720.0);
        for (k, c) in g.center.iter().enumerate() {
            within(out, &format!("{at}[{i}].center[{k}]"), Some(*c), -100.0, 200.0);
        }
    }
}

fn effect_problems(out: &mut Vec<(String, String)>, at: [&str; 2], shadow: Option<&Shadow>, glow: Option<&Glow>) {
    if let Some(s) = shadow {
        within(out, &format!("{}.x", at[0]), Some(s.x), -60.0, 60.0);
        within(out, &format!("{}.y", at[0]), Some(s.y), -60.0, 60.0);
        within(out, &format!("{}.blur", at[0]), Some(s.blur), 0.0, 120.0);
        within(out, &format!("{}.alpha", at[0]), Some(s.alpha), 0.0, 1.0);
    }
    if let Some(g) = glow {
        within(out, &format!("{}.size", at[1]), Some(g.size), 0.0, 120.0);
        within(out, &format!("{}.alpha", at[1]), Some(g.alpha), 0.0, 1.0);
    }
}

fn backdrop_problems(out: &mut Vec<(String, String)>, at: &str, seconds: Option<f64>, strength: Option<f64>, stars: Option<u32>) {
    let (few, many) = Backdrop::STARS_RANGE;
    within(out, &format!("{at}.stars"), stars.map(f64::from), few.into(), many.into());
    within(out, &format!("{at}.seconds"), seconds, 2.0, 600.0);
    within(out, &format!("{at}.strength"), strength, 0.0, 1.0);
}

/// What is out of range in `s`: the setting's path in it, and why.
pub fn style_problems(s: &Style) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (at, v, hi) in [("bgAlpha", s.bg_alpha, 1.0), ("opacity", s.opacity, 1.0), ("markOpacity", s.mark_opacity, 1.0), ("blur", s.blur, 60.0), ("radius", s.radius, 80.0), ("markRadius", s.mark_radius, 40.0)] {
        within(&mut out, at, v, 0.0, hi);
    }
    within(&mut out, "enterMs", s.enter_ms, 0.0, 5000.0);
    if let Some(Border { alpha, width, .. }) = &s.border {
        within(&mut out, "border.alpha", Some(*alpha), 0.0, 1.0);
        within(&mut out, "border.width", Some(*width), 0.0, 12.0);
    }
    gradient_problems(&mut out, "layers", &s.layers, false);
    gradient_problems(&mut out, "fills", &s.fills, true);
    effect_problems(&mut out, ["shadow", "glow"], s.shadow.as_ref(), s.glow.as_ref());
    effect_problems(&mut out, ["markShadow", "markGlow"], s.mark_shadow.as_ref(), s.mark_glow.as_ref());
    if let Some(b) = &s.backdrop {
        backdrop_problems(&mut out, "backdrop", Some(b.seconds), Some(b.strength), b.stars);
    }
    out
}

/// What is wrong with a theme's CSS: what does not read, then what is out of range.
pub fn css_problems(text: &str) -> Vec<String> {
    match css::read(text) {
        Err(p) => p.iter().map(ToString::to_string).collect(),
        Ok(look) => {
            let mut p = style_problems(&look.style);
            canvas_problems(&mut p, &look.canvas);
            p.into_iter().map(|(at, m)| format!("{at}: {m}")).collect()
        }
    }
}

fn canvas_problems(out: &mut Vec<(String, String)>, c: &Canvas) {
    gradient_problems(out, "canvas.layers", &c.layers, false);
    backdrop_problems(out, "canvas", c.seconds, c.strength, c.stars);
}

/// Every problem of the insight's theme (spec 125 R8), by its path under `theme`.
pub fn problems(theme: &Theme) -> Vec<(String, String)> {
    let mut out = Vec::new();
    canvas_problems(&mut out, &theme.canvas);
    if let Some(image) = &theme.canvas.image {
        out.extend(svg::problems(image).into_iter().map(|(at, m)| (format!("canvas.image.{at}"), m)));
    }
    if let Some(p) = unknown(theme, theme.look.as_deref()) {
        out.push(("look".into(), p));
    }
    for (i, t) in theme.themes.iter().enumerate() {
        if t.name.trim().is_empty() || t.name.trim() != t.name || t.name.chars().count() > 40 {
            out.push((format!("themes[{i}].name"), "A theme's name has 1 to 40 characters, with no space at its ends.".into()));
        } else if theme.themes[..i].iter().any(|o| o.name == t.name) {
            out.push((format!("themes[{i}].name"), format!("Another theme is named \"{}\".", t.name)));
        }
        out.extend(css_problems(&t.css).into_iter().map(|m| (format!("themes[{i}].css"), m)));
    }
    out
}

/// Why `name` is not a theme here.
pub fn unknown(theme: &Theme, name: Option<&str>) -> Option<String> {
    let name = name.filter(|n| theme_css(theme, n).is_none())?;
    let have: Vec<&str> = theme.themes.iter().map(|t| t.name.as_str()).chain(BUILT_IN.iter().map(|(n, _)| *n)).collect();
    Some(format!("\"{name}\" is not a theme (themes: {}).", have.join(", ")))
}
