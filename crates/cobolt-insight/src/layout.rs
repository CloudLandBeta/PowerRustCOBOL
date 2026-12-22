// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Where each card of a page goes on a form factor's grid (spec 117 T21).
//!
//! A visual placed on a form factor keeps its cell. One that is not **flows from Desktop**
//! (*proposed*, plan §9): the page's visuals are taken in Desktop reading order (top to bottom, then
//! left to right) and packed in rows below the placed ones, each at its Desktop height and at a
//! width the form factor gives it:
//! - Desktop keeps its Desktop width (12 columns, a visual with no cell at all takes a full row);
//! - Tablet (8 columns) makes a card half the grid when its Desktop width was half or less, else
//!   the whole row;
//! - Phone (4 columns) makes a KPI card or a gauge half the grid, two to a row, and every other
//!   visual the whole row.
//!
//! A visual placed **freely** on a form factor (spec 125 R2) takes no cells there: the others flow as if it were not
//! on the page, and it lies over them. It comes last, back to front.
//!
//! A visual hidden on a form factor has no card there. The Studio, the player and the Viewer all
//! lay a page out with [`cards`], so a page looks the same in each.

use crate::model::{Cell, FormFactor, Free, Page, Visual, VisualKind};

/// The height, in grid rows, of a visual placed nowhere.
pub const DEFAULT_ROWS: u32 = 4;

/// One card: the visual and its cell on the form factor's grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card<'a> {
    pub visual: &'a Visual,
    pub cell: Cell,
    /// The visual has no cell of its own on this form factor: it was flowed from Desktop.
    pub flowed: bool,
    /// Where it lies when it is off the grid; its `cell` is then the one that covers it.
    pub free: Option<Free>,
}

/// A grid row's height and the space between two, in CSS pixels, as `insight.css` lays them out.
pub const ROW: f64 = 64.0;
pub const GAP: f64 = 12.0;

/// Why a visual cannot be placed at `f`.
pub fn free_problem(f: &Free) -> Option<String> {
    if !(0.0..=100.0).contains(&f.x) || f.w <= 0.0 || f.x + f.w > 100.01 {
        return Some("\"x\" and \"w\" are percents of the page's width, and it ends within it (x + w up to 100).".into());
    }
    if !(0.0..=20_000.0).contains(&f.y) || !(24.0..=4_000.0).contains(&f.h) {
        return Some("\"y\" is 0 to 20000 pixels from the top, and \"h\" 24 to 4000 pixels.".into());
    }
    (f.z > 99).then(|| "\"z\" is 0 to 99.".into())
}

/// `f` kept on the page.
pub fn free_clamp(f: Free) -> Free {
    let w = f.w.clamp(4.0, 100.0);
    Free { x: f.x.clamp(0.0, 100.0 - w), y: f.y.clamp(0.0, 20_000.0), w, h: f.h.clamp(24.0, 4_000.0), z: f.z.min(99) }
}

/// The cells of `cols` columns a freely placed visual covers.
fn covered(f: &Free, cols: u32) -> Cell {
    let col = 100.0 / f64::from(cols);
    let x = (f.x / col + 0.01).floor() as u32;
    let y = (f.y / (ROW + GAP)).floor() as u32;
    let x1 = ((f.x + f.w) / col - 0.01).ceil() as u32;
    let y1 = ((f.y + f.h + GAP) / (ROW + GAP) - 0.01).ceil() as u32;
    clamp(Cell { x, y, w: x1.saturating_sub(x), h: y1.saturating_sub(y) }, cols)
}

/// Where the card in `cell` of `ff`'s grid lies, as a free place: what a visual starts from when it leaves the grid.
pub fn free_of(cell: Cell, ff: FormFactor, z: u32) -> Free {
    let col = 100.0 / f64::from(ff.columns());
    let r = |v: f64| (v * 100.0).round() / 100.0;
    free_clamp(Free { x: r(f64::from(cell.x) * col), y: f64::from(cell.y) * (ROW + GAP), w: r(f64::from(cell.w) * col), h: f64::from(cell.h) * (ROW + GAP) - GAP, z })
}

impl FormFactor {
    /// The form factor a page `width` CSS pixels wide is shown in when the host leaves it to the page
    /// (*proposed*): Phone below 600, Tablet below 1024, Desktop from there.
    pub fn for_width(width: u32) -> FormFactor {
        match width {
            0..=599 => FormFactor::Phone,
            600..=1023 => FormFactor::Tablet,
            _ => FormFactor::Desktop,
        }
    }

    /// The name the files use: `desktop`, `tablet` or `phone`.
    pub fn name(self) -> &'static str {
        match self {
            FormFactor::Desktop => "desktop",
            FormFactor::Tablet => "tablet",
            FormFactor::Phone => "phone",
        }
    }

    /// The form factor named `name` (`desktop`, `tablet` or `phone`, in any case).
    pub fn from_name(name: &str) -> Option<FormFactor> {
        match name.trim().to_ascii_lowercase().as_str() {
            "desktop" => Some(FormFactor::Desktop),
            "tablet" => Some(FormFactor::Tablet),
            "phone" => Some(FormFactor::Phone),
            _ => None,
        }
    }
}

/// The cards of `page` on `ff`, in reading order (top to bottom, then left to right).
pub fn cards(page: &Page, ff: FormFactor) -> Vec<Card<'_>> {
    let cols = ff.columns();
    let (off, shown): (Vec<&Visual>, Vec<&Visual>) = page.visuals.iter().filter(|v| !v.hide.get(&ff).copied().unwrap_or(false)).partition(|v| v.free.contains_key(&ff));

    let mut out: Vec<Card> = shown
        .iter()
        .filter_map(|v| v.layout.get(&ff).map(|c| Card { visual: v, cell: clamp(*c, cols), flowed: false, free: None }))
        .collect();

    // The rest, in Desktop reading order; one with no Desktop cell keeps its place in the page after them.
    let mut rest: Vec<(usize, &Visual)> = shown.iter().copied().enumerate().filter(|(_, v)| !v.layout.contains_key(&ff)).collect();
    rest.sort_by_key(|(i, v)| match v.layout.get(&FormFactor::Desktop) {
        Some(c) => (0, c.y, c.x, *i),
        None => (1, 0, 0, *i),
    });

    let mut y = out.iter().map(|c| c.cell.y + c.cell.h).max().unwrap_or(0);
    let mut x = 0;
    let mut row_end = y;
    for (_, v) in rest {
        let desktop = v.layout.get(&FormFactor::Desktop);
        let h = desktop.map_or(DEFAULT_ROWS, |c| c.h.max(1));
        let w = flowed_width(v.kind, desktop.map(|c| c.w), ff);
        if x + w > cols {
            y = row_end;
            x = 0;
        }
        out.push(Card { visual: v, cell: Cell { x, y, w, h }, flowed: true, free: None });
        x += w;
        row_end = row_end.max(y + h);
    }
    out.sort_by_key(|c| (c.cell.y, c.cell.x));
    let mut free: Vec<Card> = off.iter().filter_map(|v| v.free.get(&ff).map(|f| free_clamp(*f)).map(|f| Card { visual: v, cell: covered(&f, cols), flowed: false, free: Some(f) })).collect();
    free.sort_by_key(|c| c.free.map_or(0, |f| f.z));
    out.extend(free);
    out
}

/// The width a visual flowed onto `ff` takes, from its Desktop width (`None`: it has none).
fn flowed_width(kind: VisualKind, desktop: Option<u32>, ff: FormFactor) -> u32 {
    let cols = ff.columns();
    let half = cols / 2;
    match ff {
        FormFactor::Desktop => desktop.unwrap_or(cols).clamp(1, cols),
        FormFactor::Tablet => match desktop {
            Some(w) if w * 2 <= FormFactor::Desktop.columns() => half,
            _ => cols,
        },
        FormFactor::Phone => match kind {
            VisualKind::Kpi | VisualKind::Gauge => half,
            _ => cols,
        },
    }
}

/// A placed cell kept inside its grid: a card never starts past the last column or runs off it.
fn clamp(c: Cell, cols: u32) -> Cell {
    let x = c.x.min(cols - 1);
    Cell { x, y: c.y, w: c.w.clamp(1, cols - x), h: c.h.max(1) }
}
