// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Theme colors and automatic contrast (spec 117 §4.4, R13, R14, A18): the text color each
//! background needs.
//!
//! - A card's colors are the visual's own (`style.bg`, `style.ink`) over the theme's (`card`,
//!   `ink`); a card left unset is white ([`card_colors`]).
//! - With the ink left *Auto*, text is near-white or near-black, whichever contrasts more with the
//!   card; a card where neither reaches 4.5:1 gets pure white or black, which always does
//!   ([`auto_ink`]).
//! - Secondary text (axis labels, captions, a dimmed category's labels) is a **tone** of the ink: the
//!   one nearest the card that still keeps 4.5:1 on it ([`tone`]). Text is never dimmed by opacity.
//! - A label on a filled mark reads against the mark's color blended with the card at the mark's
//!   opacity (a cross-filter dims a mark to [`DIM_ALPHA`]), and is white or black, whichever
//!   contrasts more ([`ink_on_mark`]): one of the two always reaches 4.58:1.
//! - A custom ink below 4.5:1 is kept, as the author chose it, and [`CardColors::flagged`] says so;
//!   the inspector shows the ratio ([`describe`]) and Publish lists it as a warning.
//!
//! - The marks take the visual's scheme ([`palette`]); a KPI's gap is in a green or red that reads on
//!   the card ([`status_colors`]); grid lines are a faint tone of the ink ([`rule`]).
//!
//! The Studio, the player part and Publish all call these, so a color reads the same everywhere.

use crate::model::{Color, Scheme, Style, Theme};

/// Red, green, blue.
pub type Rgb = [u8; 3];

/// WCAG AA for normal text.
pub const AA: f64 = 4.5;
/// WCAG AAA for normal text.
pub const AAA: f64 = 7.0;
/// The opacity a cross-filter dims the other categories' marks to.
pub const DIM_ALPHA: f64 = 0.35;

pub const WHITE: Rgb = [255, 255, 255];
pub const BLACK: Rgb = [0, 0, 0];
/// The Auto inks: soft enough to read as text, not pure.
pub const NEAR_WHITE: Rgb = [246, 248, 250];
pub const NEAR_BLACK: Rgb = [31, 35, 40];
/// A card nobody colored: the approved design's dark glass panel (spec 117 T45; the Studio and the forms
/// that show an insight wear the Spatial theme's dark glass). Its ink is *Auto*, so near-white.
pub const DEFAULT_CARD: Rgb = [0x13, 0x1b, 0x2e];

/// The relative luminance of `c` (WCAG 2.x).
pub fn luminance(c: Rgb) -> f64 {
    let ch = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

/// The contrast ratio of two colors, 1 to 21.
pub fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` laid over `bg` at opacity `alpha`.
pub fn blend(fg: Rgb, bg: Rgb, alpha: f64) -> Rgb {
    let a = alpha.clamp(0.0, 1.0);
    let mix = |f: u8, b: u8| (f as f64 * a + b as f64 * (1.0 - a)).round() as u8;
    [mix(fg[0], bg[0]), mix(fg[1], bg[1]), mix(fg[2], bg[2])]
}

/// The Auto ink on `bg`: near-white or near-black, whichever contrasts more; pure white or black
/// when that one does not reach [`AA`].
pub fn auto_ink(bg: Rgb) -> Rgb {
    let (light, dark) = (ratio(NEAR_WHITE, bg), ratio(NEAR_BLACK, bg));
    let soft = if light >= dark { NEAR_WHITE } else { NEAR_BLACK };
    if light.max(dark) >= AA {
        return soft;
    }
    if ratio(WHITE, bg) >= ratio(BLACK, bg) {
        WHITE
    } else {
        BLACK
    }
}

/// The tone of `ink` nearest `bg` (at most half way) that keeps `min` on it: for secondary text.
/// An ink that does not reach `min` itself is answered as it is.
pub fn tone(ink: Rgb, bg: Rgb, min: f64) -> Rgb {
    if ratio(ink, bg) < min {
        return ink;
    }
    // The share of the card mixed in, found by halving: the contrast falls as it grows.
    let (mut lo, mut hi) = (0.0f64, 0.5f64);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if ratio(blend(ink, bg, 1.0 - mid), bg) >= min {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    // Rounding to whole channels may lose a hair of contrast: step back toward the ink until it holds.
    let mut share = lo;
    let mut out = blend(ink, bg, 1.0 - share);
    while ratio(out, bg) < min && share > 0.0 {
        share = (share - 0.005).max(0.0);
        out = blend(ink, bg, 1.0 - share);
    }
    out
}

/// `mark` as it is when it keeps `min` on `ground`, else the nearest tone of it, toward the Auto ink, that does.
pub fn mark_on(mark: Rgb, ground: Rgb, min: f64) -> Rgb {
    let ink = auto_ink(ground);
    (0..=50).map(|n| blend(ink, mark, f64::from(n) / 50.0)).find(|c| ratio(*c, ground) >= min).unwrap_or(ink)
}

/// The text color for a label drawn on a mark of color `mark` at opacity `alpha` over `card`.
pub fn ink_on_mark(mark: Rgb, alpha: f64, card: Rgb) -> Rgb {
    let under = blend(mark, card, alpha);
    if ratio(WHITE, under) >= ratio(BLACK, under) {
        WHITE
    } else {
        BLACK
    }
}

fn rgb_of(c: &Color) -> Rgb {
    let (r, g, b) = c.rgb();
    [r, g, b]
}

/// A card's colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardColors {
    pub card: Rgb,
    /// Titles, values, legends, table cells.
    pub ink: Rgb,
    /// Axis labels, captions, a dimmed category's labels: a tone of the ink.
    pub muted: Rgb,
    /// The ink is Auto (no `ink` on the visual or the theme).
    pub auto: bool,
    /// The ink's contrast on the card.
    pub ratio: f64,
}

impl CardColors {
    /// A custom ink below [`AA`]: allowed, shown in red, and a Publish warning.
    pub fn flagged(&self) -> bool {
        self.ratio < AA
    }
}

/// The colors of a card: the visual's `style` over the theme. Where gradients, transparency or an animation give the
/// card more than one color (spec 125 R11), the ink and the muted tone are the ones that read on its darkest and on
/// its lightest place, and the ratio is the lowest of the two.
pub fn card_colors(theme: &Theme, style: Option<&Style>) -> CardColors {
    look_colors(theme, &crate::look::resolve(theme, style))
}

/// [`card_colors`] of a look already resolved.
pub fn look_colors(theme: &Theme, look: &Style) -> CardColors {
    let ground = crate::look::card_ground(theme, look);
    let custom = look.ink.as_ref().map(rgb_of);
    let ink = custom.unwrap_or_else(|| ink_on(&ground));
    CardColors { card: ground.color, ink, muted: tone(ink, ground.worst(ink), AA), auto: custom.is_none(), ratio: ground.ratio(ink) }
}

/// The Auto ink on a ground of more than one color: [`auto_ink`]'s rule on its worst place.
fn ink_on(g: &crate::look::Ground) -> Rgb {
    if g.dark == g.light {
        return auto_ink(g.dark);
    }
    let best = |a: Rgb, b: Rgb| if g.ratio(a) >= g.ratio(b) { a } else { b };
    let soft = best(NEAR_WHITE, NEAR_BLACK);
    if g.ratio(soft) >= AA {
        soft
    } else {
        best(WHITE, BLACK)
    }
}

/// What the inspector says of a ratio: "Contrast 17.6:1 · passes WCAG AAA".
pub fn describe(r: f64) -> String {
    let verdict = if r >= AAA {
        "passes WCAG AAA"
    } else if r >= AA {
        "passes WCAG AA"
    } else {
        "below WCAG AA"
    };
    format!("Contrast {:.1}:1 · {verdict}", (r * 10.0).floor() / 10.0)
}

/// `#rrggbb`.
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

const fn hex3(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// The colors of a scheme's marks, in order.
pub fn palette(scheme: Scheme) -> Vec<Rgb> {
    let list: &[u32] = match scheme {
        Scheme::Spectrum => &[0x2563eb, 0x0d9488, 0xd97706, 0xdc2626, 0x7c3aed, 0x16a34a, 0xdb2777, 0x0891b2],
        Scheme::Cool => &[0x1d4ed8, 0x0891b2, 0x0d9488, 0x4f46e5, 0x7c3aed, 0x0e7490, 0x2563eb, 0x6366f1],
        Scheme::Warm => &[0xdc2626, 0xea580c, 0xd97706, 0xb45309, 0xdb2777, 0xb91c1c, 0xc2410c, 0xa16207],
    };
    list.iter().map(|c| hex3(*c)).collect()
}

/// The colors of "above target" and "below target" on `card`: a green and a red that keep [`AA`] on
/// it (darker on a light card, lighter on a dark one), or the Auto ink when none does.
pub fn status_colors(card: Rgb) -> (Rgb, Rgb) {
    let pick = |candidates: [u32; 4]| candidates.iter().map(|c| hex3(*c)).find(|c| ratio(*c, card) >= AA).unwrap_or_else(|| auto_ink(card));
    (pick([0x15803d, 0x14532d, 0x4ade80, 0xbbf7d0]), pick([0xb91c1c, 0x7f1d1d, 0xf87171, 0xfecaca]))
}

/// The grid lines and the gauge's track: the ink, faint on the card.
pub fn rule(c: &CardColors) -> Rgb {
    blend(c.ink, c.card, 0.2)
}
