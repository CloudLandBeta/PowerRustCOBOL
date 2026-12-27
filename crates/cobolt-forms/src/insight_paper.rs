// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! An insight's page written as a PDF by a form's Viewer (spec 117 §12), with the fonts the form has read.

use std::path::Path;

use cobolt_insight::model::Pictures;
use cobolt_insight::paper::{Document, Problem};
pub use cobolt_insight_pdf::{clock, now, said, sheets};

/// [`cobolt_insight_pdf::write`] with this program's fonts.
pub fn write(document: &Document, title: &str, pictures: &Pictures, language: &str, out: &Path) -> Result<Vec<Problem>, String> {
    cobolt_insight_pdf::write(document, title, pictures, language, crate::fonts::db(), out)
}

/// [`cobolt_insight_pdf::write_drawn`] with this program's fonts.
pub fn write_drawn(sheets: &[String], size: (f64, f64), title: &str, language: &str, out: &Path) -> Result<Vec<Problem>, String> {
    cobolt_insight_pdf::write_drawn(sheets, size, title, language, crate::fonts::db(), out)
}

/// A sheet drawn as SVG, as a PNG at twice its size, so that its small text can be read.
pub fn picture(svg: &str) -> Result<Vec<u8>, String> {
    let image = crate::paint::decode_svg_at(svg.as_bytes(), 2.0).ok_or("the page cannot be drawn as a picture")?;
    crate::raster::to_png(&image)
}
