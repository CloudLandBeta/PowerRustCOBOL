// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The print layout of a dashboard page (spec 117 §12): its Desktop grid scaled onto landscape sheets.
//!
//! A sheet ends between two rows of visuals and never through one. Visuals side by side, or one over another, are one
//! row; a row taller than a sheet has a sheet of its own and is made smaller to fit it. Nobody edits this layout: it
//! follows the page.

use crate::layout::{cards, GAP, ROW};
use crate::model::{FormFactor, Orientation, Page, SheetSetup, SheetSize};

/// The width of the Desktop page that is scaled, in CSS pixels.
pub const WIDTH: f64 = 1200.0;

/// The room above the visuals, for the page's name and its filters, and below them, for the date and the sheet's number.
pub const HEAD: f64 = 44.0;
pub const FOOT: f64 = 24.0;

/// The sheets of a dashboard page, in px at 96 to the inch.
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub setup: SheetSetup,
    pub width: f64,
    pub height: f64,
    pub sheets: Vec<Vec<Frame>>,
}

/// A visual on a sheet: its corner on the sheet, its size on the Desktop page, and how much smaller it is here.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub visual: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

/// The sheet of a language tag's country: Letter where it is the custom, else A4.
pub fn sheet_size(language: &str) -> SheetSize {
    let tag = language.to_ascii_lowercase();
    let mut parts = tag.split(['-', '_', '.']);
    let language = parts.next().unwrap_or_default();
    match parts.find(|p| p.len() == 2) {
        Some("us" | "ca" | "mx" | "cl" | "co" | "cr" | "gt" | "ni" | "pa" | "ph" | "pr" | "sv" | "ve" | "bz") => SheetSize::Letter,
        None if language == "en" => SheetSize::Letter,
        _ => SheetSize::A4,
    }
}

/// `page` as sheets for a reader of `language`. A page with no visual has one sheet, empty.
pub fn board(page: &Page, language: &str) -> Board {
    let setup = SheetSetup { size: sheet_size(language), orientation: Orientation::Landscape, ..SheetSetup::default() };
    let (width, height) = setup.px();
    let [top, _, bottom, left] = setup.margins;
    let (across, down) = (setup.printable(), height - top - bottom - HEAD - FOOT);
    let scale = across / WIDTH;

    let column = (WIDTH + GAP) / f64::from(FormFactor::Desktop.columns());
    let placed: Vec<(&str, [f64; 4])> = cards(page, FormFactor::Desktop)
        .into_iter()
        .map(|c| {
            let at = match c.free {
                Some(f) => [f.x / 100.0 * WIDTH, f.y, f.w / 100.0 * WIDTH, f.h],
                None => [f64::from(c.cell.x) * column, f64::from(c.cell.y) * (ROW + GAP), f64::from(c.cell.w) * column - GAP, f64::from(c.cell.h) * (ROW + GAP) - GAP],
            };
            (c.visual.id.as_str(), at)
        })
        .collect();

    let mut sheets: Vec<Vec<Frame>> = vec![Vec::new()];
    // How far down the sheet the last row ended, and where that was on the page.
    let (mut used, mut ended) = (0.0, 0.0);
    for row in rows(&placed) {
        let (from, to) = (row.iter().map(|i| placed[*i].1[1]).fold(f64::MAX, f64::min), row.iter().map(|i| placed[*i].1[1] + placed[*i].1[3]).fold(0.0, f64::max));
        let first = sheets.last().is_some_and(Vec::is_empty);
        let gap = if first { 0.0 } else { (from - ended) * scale };
        let tall = (to - from) * scale;
        let start = if first || used + gap + tall <= down + 1e-6 {
            used + gap
        } else {
            sheets.push(Vec::new());
            0.0
        };
        let fit = if tall > down { scale * down / tall } else { scale };
        // A row made smaller stands in the middle.
        let indent = left + (across - WIDTH * fit) / 2.0;
        let sheet = sheets.last_mut().expect("there is always a sheet");
        for i in row {
            let (visual, [x, y, w, h]) = placed[i];
            sheet.push(Frame { visual: visual.to_owned(), x: indent + x * fit, y: top + HEAD + start + (y - from) * fit, w, h, scale: fit });
        }
        (used, ended) = (start + (to - from) * fit, to);
    }
    Board { setup, width, height, sheets }
}

/// The rows of visuals, top to bottom: those whose heights overlap are one. Inside a row they keep the page's order,
/// which draws one that lies over another after it.
fn rows(placed: &[(&str, [f64; 4])]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..placed.len()).collect();
    order.sort_by(|a, b| placed[*a].1[1].total_cmp(&placed[*b].1[1]));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut end = f64::MIN;
    for i in order {
        let [_, y, _, h] = placed[i].1;
        match rows.last_mut() {
            Some(row) if y < end - 1e-6 => row.push(i),
            _ => rows.push(vec![i]),
        }
        end = end.max(y + h);
    }
    for row in &mut rows {
        row.sort_unstable();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// A page of visuals at `[x, y, w, h]` on the Desktop grid.
    fn page(at: &[[u32; 4]]) -> Page {
        let visuals: Vec<Value> = at.iter().enumerate().map(|(i, [x, y, w, h])| json!({ "id": format!("v{i}"), "type": "column", "title": "V", "query": "q", "layout": { "desktop": { "x": x, "y": y, "w": w, "h": h } } })).collect();
        serde_json::from_value(json!({ "id": "p", "name": "P", "visuals": visuals })).unwrap()
    }

    fn on(b: &Board) -> Vec<Vec<&str>> {
        b.sheets.iter().map(|s| s.iter().map(|f| f.visual.as_str()).collect()).collect()
    }

    /// Every frame lies between the margins, below the head and above the foot.
    fn inside(b: &Board) {
        for f in b.sheets.iter().flatten() {
            let (right, below) = (f.x + f.w * f.scale, f.y + f.h * f.scale);
            assert!(f.x >= 48.0 - 1e-6 && right <= b.width - 48.0 + 1e-6 && f.y >= 48.0 + HEAD - 1e-6 && below <= b.height - 48.0 - FOOT + 1e-6, "{f:?} on {} × {}", b.width, b.height);
        }
    }

    #[test]
    fn a_sheet_ends_between_rows_of_visuals() {
        // Two rows fit; the third, of two visuals, goes whole to the next sheet.
        let b = board(&page(&[[0, 0, 12, 5], [0, 5, 6, 4], [6, 5, 6, 4], [0, 9, 6, 5], [6, 9, 6, 3]]), "en-US");
        assert_eq!((b.width, b.height), (1056.0, 816.0), "Letter, landscape");
        assert_eq!(on(&b), [vec!["v0", "v1", "v2"], vec!["v3", "v4"]]);
        inside(&b);
        assert_eq!(b.sheets[1][0].y, 48.0 + HEAD, "a new sheet starts at its top");
        assert_eq!(b.sheets[0][0].x, 48.0, "a whole row goes from margin to margin");
        assert!((b.sheets[0][0].w - WIDTH).abs() < 1e-6 && (b.sheets[0][0].scale - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_visual_beside_two_others_keeps_them_together() {
        // v0 stands beside v1 and v2: no sheet ends between those two, or v0 would be cut.
        let b = board(&page(&[[0, 0, 12, 6], [0, 6, 6, 8], [6, 6, 6, 4], [6, 10, 6, 4]]), "pt-BR");
        assert_eq!(on(&b), [vec!["v0"], vec!["v1", "v2", "v3"]]);
        assert_eq!(b.setup.size, SheetSize::A4);
        inside(&b);
    }

    #[test]
    fn a_row_taller_than_a_sheet_is_made_smaller() {
        let b = board(&page(&[[0, 0, 12, 2], [0, 2, 12, 30], [0, 32, 12, 2]]), "fr");
        assert_eq!(on(&b), [vec!["v0"], vec!["v1"], vec!["v2"]]);
        inside(&b);
        let (tall, usual) = (&b.sheets[1][0], &b.sheets[0][0]);
        assert!(tall.scale < usual.scale / 2.0);
        assert!((tall.x + tall.w * tall.scale / 2.0 - b.width / 2.0).abs() < 1e-6, "in the middle");
    }

    #[test]
    fn a_visual_off_the_grid_is_drawn_over_its_row() {
        let mut p = page(&[[0, 0, 12, 4], [0, 0, 12, 4]]);
        p.visuals[0].free.insert(FormFactor::Desktop, crate::model::Free { x: 10.0, y: 100.0, w: 20.0, h: 100.0, z: 3 });
        let b = board(&p, "de");
        assert_eq!(on(&b), [vec!["v1", "v0"]]);
        inside(&b);
    }

    #[test]
    fn hidden_visuals_and_empty_pages() {
        let mut p = page(&[[0, 0, 12, 4]]);
        p.visuals[0].hide.insert(FormFactor::Desktop, true);
        assert_eq!(on(&board(&p, "")), [Vec::<&str>::new()]);
    }

    #[test]
    fn the_sheet_is_the_readers_own() {
        for (tag, size) in [("en-US", SheetSize::Letter), ("en", SheetSize::Letter), ("es-MX", SheetSize::Letter), ("en_US.UTF-8", SheetSize::Letter), ("en-GB", SheetSize::A4), ("zh-Hant-TW", SheetSize::A4), ("pt", SheetSize::A4), ("", SheetSize::A4)] {
            assert_eq!(sheet_size(tag), size, "{tag}");
        }
    }
}
