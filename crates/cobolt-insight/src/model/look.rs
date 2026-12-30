// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! How a visual looks and moves (spec 125): the settings a visual, a theme and the page's canvas share.
//!
//! Everything is optional. Unset follows the level below ([`crate::look`]: the theme, then the defaults). What a lower
//! level turns on is turned off with a value that shows nothing: a shadow or a glow of `alpha` 0, a border of `width`
//! 0, a background animation of `strength` 0, a movement `none`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::insight::{Anim, Color};

fn one() -> f64 {
    1.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}
fn down() -> f64 {
    180.0
}
fn middle() -> [f64; 2] {
    [50.0, 50.0]
}

/// A gradient stop's or a glow's color: a fixed one, or the series' own (`"series"`; `currentColor` in a CSS theme).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopColor {
    Series,
    Fixed(Color),
}

impl StopColor {
    pub fn parse(text: &str) -> Option<StopColor> {
        if text == "series" {
            Some(StopColor::Series)
        } else {
            Color::parse(text).map(StopColor::Fixed)
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            StopColor::Series => "series",
            StopColor::Fixed(c) => c.as_str(),
        }
    }
}

impl Serialize for StopColor {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StopColor {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        StopColor::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("`{s}` is not a color; write #rrggbb, or series for the series' own")))
    }
}

/// One stop: its color, its opacity (0 to 1) and where it is, in percent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    pub color: StopColor,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub alpha: f64,
    pub at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Conic,
}

/// A gradient, as CSS has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    #[serde(default)]
    pub kind: GradientKind,
    /// Degrees, as CSS counts them: 0 up, 90 to the right, 180 down. A radial one has none.
    #[serde(default = "down")]
    pub angle: f64,
    /// The center of a radial or conic one, in percent.
    #[serde(default = "middle")]
    pub center: [f64; 2],
    pub stops: Vec<Stop>,
}

impl Gradient {
    /// From `a` to `b` at `angle`.
    pub fn linear(angle: f64, a: StopColor, b: StopColor) -> Gradient {
        Gradient { kind: GradientKind::Linear, angle, center: middle(), stops: vec![Stop { color: a, alpha: 1.0, at: 0.0 }, Stop { color: b, alpha: 1.0, at: 100.0 }] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Border {
    pub color: Color,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub alpha: f64,
    /// Pixels; 0 is no border.
    pub width: f64,
}

/// A drop shadow, in pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    #[serde(default)]
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub color: Color,
    /// 0 is no shadow.
    pub alpha: f64,
}

/// Light around the edges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    pub color: StopColor,
    /// How far it reaches, in pixels.
    pub size: f64,
    /// 0 is no glow.
    pub alpha: f64,
}

/// A background animation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backdrop {
    pub anim: Anim,
    /// Its colors; none takes the series' colors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    /// One turn of the movement, in seconds.
    #[serde(default = "turn")]
    pub seconds: f64,
    /// Its opacity; 0 is no animation.
    #[serde(default = "faint")]
    pub strength: f64,
    /// How many stars pass, when `anim` is `stars`; unset is [`Backdrop::STARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stars: Option<u32>,
}

fn turn() -> f64 {
    24.0
}
fn faint() -> f64 {
    0.45
}

impl Backdrop {
    /// How many stars pass when nothing says, and the fewest and the most there may be.
    pub const STARS: u32 = 60;
    pub const STARS_RANGE: (u32, u32) = (5, 200);

    /// Stars are small and are seen only when they are bright; the others cover the whole page and are faint.
    pub fn new(anim: Anim) -> Backdrop {
        Backdrop { anim, colors: Vec::new(), seconds: turn(), strength: if anim == Anim::Stars { 0.85 } else { faint() }, stars: None }
    }
}

macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $($v:ident = $w:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $w)] $v),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            /// The word the file and a CSS theme use.
            pub fn name(self) -> &'static str { match self { $($name::$v => $w),+ } }
            pub fn from_name(s: &str) -> Option<$name> { Self::ALL.iter().copied().find(|v| v.name() == s) }
        }
    };
}

words!(
    /// What a card does under the pointer.
    Hover { None = "none", Lift = "lift", Grow = "grow", Tilt = "tilt" }
);
words!(
    /// What a mark does under the pointer.
    MarkHover { None = "none", Lift = "lift", Grow = "grow", Bright = "bright" }
);
words!(
    /// How a visual enters. `grow` draws its values from zero; the others move the finished picture in.
    Enter { None = "none", Grow = "grow", Fade = "fade", Rise = "rise", Slide = "slide", Zoom = "zoom" }
);
words!(
    /// How a movement's speed changes. `spring` goes a little too far and comes back.
    Ease { Out = "ease-out", InOut = "ease-in-out", Linear = "linear", Spring = "spring" }
);
words!(
    /// A movement that goes on while the visual is on screen.
    Idle { None = "none", Float = "float", Pulse = "pulse" }
);

/// A visual's look. Unset follows the theme (spec 117 §4.4, spec 125).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Style {
    /// The theme this visual wears in place of the insight's: a built-in one, or one of [`super::Theme::themes`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,

    // ── the card ──
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<Color>,
    /// The opacity of `bg` alone, under the gradients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_alpha: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Color>,
    /// Gradients over `bg`, the first on top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Gradient>,
    /// The opacity of the whole background: 0 shows the page behind the visual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// How much a see-through card blurs what is behind it, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,

    // ── the marks: bars, lines, slices ──
    /// The series' colors, in order, in place of the scheme's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    /// The marks' gradients: the first series takes the first, and so on, around again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Gradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_opacity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_shadow: Option<Shadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_glow: Option<Glow>,

    // ── movement ──
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover: Option<Hover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_hover: Option<MarkHover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Enter>,
    /// How long the entrance and an update take, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Ease>,
    /// The categories grow one after another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stagger: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle: Option<Idle>,
    /// The animation behind the visual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<Backdrop>,
}

/// A theme of the insight's own: a name, and CSS ([`crate::look::css`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CssTheme {
    pub name: String,
    pub css: String,
}

/// A visual placed off the grid (spec 125 R2): `x` and `w` in percent of the page's width, `y` and `h` in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Free {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Front to back: a higher one is in front.
    #[serde(default)]
    pub z: u32,
}
