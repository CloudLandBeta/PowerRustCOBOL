// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A paper report page (spec 117 §12): a sheet, the rows it prints, their groups, and the bands that print them.
//!
//! Measures are in px of 1/96 inch, as the designer shows them.

use serde::{Deserialize, Serialize};

use super::insight::{Color, Sort};
use super::semantic::Aggregation;
use crate::barcode::{BarcodeType, QrLevel};

/// The paper of a page ([`super::Page::paper`]). A page that has one prints bands, and has no visuals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Paper {
    #[serde(default)]
    pub sheet: SheetSetup,
    pub rows: RowSource,
    /// Levels of grouping, the outermost first. The rows are printed in the groups' order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// The order of the rows within the innermost group; without it, the order they come in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<RowSort>,
    pub bands: Vec<Band>,
    /// How money is written, with `{}` for the amount: `"US$ {}"`. Unset writes the amount alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub money: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowSort {
    pub field: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desc: bool,
}

impl Paper {
    /// The order the rows print in: the groups' fields, then [`Paper::sort`]. Each field, and whether it descends.
    pub fn order(&self) -> impl Iterator<Item = (&str, bool)> {
        self.groups.iter().map(|g| (g.field.as_str(), g.desc)).chain(self.sort.iter().map(|s| (s.field.as_str(), s.desc)))
    }
}

/// The rows of a page: one of the insight's queries, or text kept in the insight (§12.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowSource {
    Query(String),
    Inline(InlineRows),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlineRows {
    pub fields: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetSetup {
    #[serde(default)]
    pub size: SheetSize,
    #[serde(default)]
    pub orientation: Orientation,
    /// Top, right, bottom and left.
    #[serde(default = "half_inch")]
    pub margins: [f64; 4],
}

fn half_inch() -> [f64; 4] {
    [48.0; 4]
}

impl Default for SheetSetup {
    fn default() -> Self {
        SheetSetup { size: SheetSize::A4, orientation: Orientation::Portrait, margins: half_inch() }
    }
}

impl SheetSetup {
    /// The sheet's width and height. A sheet of its own size is as wide and as high as it says, whatever the orientation.
    pub fn px(&self) -> (f64, f64) {
        if let SheetSize::Custom(c) = self.size {
            return c.px();
        }
        let (w, h) = self.size.portrait();
        if self.orientation == Orientation::Landscape { (h, w) } else { (w, h) }
    }

    /// The width between the side margins.
    pub fn printable(&self) -> f64 {
        self.px().0 - self.margins[1] - self.margins[3]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SheetSize {
    #[default]
    A4,
    Letter,
    Legal,
    /// A label, a receipt, a form of its own: `{ "custom": { "width": 100, "height": 150, "unit": "mm" } }`.
    Custom(CustomSheet),
}

/// A sheet's width and height, in the unit its maker gives them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomSheet {
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub unit: SheetUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SheetUnit {
    #[default]
    Mm,
    In,
}

impl SheetUnit {
    pub fn name(self) -> &'static str {
        match self {
            SheetUnit::Mm => "mm",
            SheetUnit::In => "in",
        }
    }

    /// One of the unit in px.
    pub fn px(self) -> f64 {
        match self {
            SheetUnit::Mm => 96.0 / 25.4,
            SheetUnit::In => 96.0,
        }
    }
}

impl CustomSheet {
    /// The shortest and the longest side, in px: 10 mm, and the 200 inches a PDF page may have.
    pub const SIDES: (f64, f64) = (10.0 / 25.4 * 96.0, 200.0 * 96.0);

    /// The sheet of `px`, in `unit` with two decimals.
    pub fn of_px((width, height): (f64, f64), unit: SheetUnit) -> CustomSheet {
        let side = |v: f64| (v / unit.px() * 100.0).round() / 100.0;
        CustomSheet { width: side(width), height: side(height), unit }
    }

    /// Its sides, kept within [`CustomSheet::SIDES`]: the check says when they are not.
    pub fn px(self) -> (f64, f64) {
        let side = |v: f64| (v * self.unit.px()).max(Self::SIDES.0).min(Self::SIDES.1);
        (side(self.width), side(self.height))
    }

    pub fn fits(self) -> bool {
        // A side rounded to two decimals may be a hair over.
        [self.width, self.height].iter().all(|v| (Self::SIDES.0 - 0.5..=Self::SIDES.1 + 0.5).contains(&(v * self.unit.px())))
    }
}

impl SheetSize {
    /// A4 is 210 × 297 mm; Letter and Legal are 8.5 inches by 11 and 14.
    fn portrait(self) -> (f64, f64) {
        match self {
            SheetSize::A4 => (210.0 / 25.4 * 96.0, 297.0 / 25.4 * 96.0),
            SheetSize::Letter => (816.0, 1056.0),
            SheetSize::Legal => (816.0, 1344.0),
            SheetSize::Custom(c) => c.px(),
        }
    }

    /// Its name for people: `Letter`, `100 × 150 mm`.
    pub fn name(self) -> String {
        match self {
            SheetSize::A4 => "A4".into(),
            SheetSize::Letter => "Letter".into(),
            SheetSize::Legal => "Legal".into(),
            SheetSize::Custom(c) => format!("{} × {} {}", c.width, c.height, c.unit.name()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Group {
    pub field: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub desc: bool,
    /// Each group starts on a new sheet, and `{gpage}` starts again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub new_page: bool,
    /// The group's header prints again at the top of a sheet that continues it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat: bool,
}

fn is_false(b: &bool) -> bool {
    !b
}

/// What a band is (§12.2). A group's bands say which level they belong to, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BandKind {
    ReportHeader,
    PageHeader,
    GroupHeader(usize),
    Detail,
    GroupFooter(usize),
    ReportFooter,
    PageFooter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub kind: BandKind,
    pub height: f64,
    /// Every other row of a group is shaded. Detail only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub zebra: bool,
    /// The band grows with its paragraphs, which may go on to the next sheet.
    #[serde(default, skip_serializing_if = "is_false")]
    pub grow: bool,
    /// The band takes no room when nothing in it has a value.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapse: bool,
    /// The band is not printed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
    #[serde(default)]
    pub elements: Vec<Element>,
}

/// Something printed in a band, in a frame measured from the band's top left corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub what: What,
}

/// The elements of §12.3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    /// One line of text with tokens.
    Text(TextElement),
    /// A field of the row.
    Field(FieldElement),
    /// A field added up over a group or the whole report.
    Summary(SummaryElement),
    /// Text with tokens that wraps to the frame's width.
    Paragraph(TextElement),
    Line(Stroke),
    Box(BoxElement),
    /// A picture of the project.
    Image(ImageElement),
    Barcode(BarcodeElement),
    Chart(ChartElement),
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextElement {
    pub text: String,
    #[serde(default)]
    pub font: Font,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldElement {
    pub field: String,
    /// Unset follows the field's type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<PaperFormat>,
    #[serde(default)]
    pub font: Font,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryElement {
    pub field: String,
    pub agg: Aggregation,
    #[serde(default)]
    pub over: Over,
    /// Multiplies the result: `"0.0825"` for a tax.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<PaperFormat>,
    #[serde(default)]
    pub font: Font,
}

/// A field added up for each value of another, over the rows a summary there would add up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartElement {
    #[serde(default, rename = "type")]
    pub kind: ChartKind,
    /// The field whose values are the categories.
    pub by: String,
    /// The field added up.
    pub field: String,
    pub agg: Aggregation,
    #[serde(default)]
    pub over: Over,
    /// The order of the categories.
    #[serde(default)]
    pub sort: Sort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<PaperFormat>,
    /// The value of each category, where all of them fit.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub labels: bool,
    /// The marks' color; unset is the palette's first. A donut has a color of the palette for each slice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The font of every text of the chart. Its place is the chart's to choose.
    #[serde(default = "chart_font")]
    pub font: Font,
}

fn chart_font() -> Font {
    Font { size: 11.0, ..Font::default() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Column,
    Bar,
    Line,
    Area,
    Donut,
}

impl ChartKind {
    pub const ALL: [ChartKind; 5] = [ChartKind::Column, ChartKind::Bar, ChartKind::Line, ChartKind::Area, ChartKind::Donut];
}

/// The rows a summary adds up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Over {
    /// The band's own group; the innermost one for a detail.
    #[default]
    Group,
    Report,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperFormat {
    /// Money in whole units.
    Money,
    /// Money with two decimals.
    Cents,
    Int,
    Dec,
    Percent,
    Date,
    Text,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Font {
    /// In px: 13.33 is 10 points.
    #[serde(default = "ten_points")]
    pub size: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default)]
    pub align: Align,
    #[serde(default, skip_serializing_if = "is_false")]
    pub upper: bool,
    /// Unset is near-black.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

fn ten_points() -> f64 {
    13.0
}

impl Default for Font {
    fn default() -> Self {
        Font { size: ten_points(), bold: false, align: Align::Left, upper: false, color: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A line across the frame: level when the frame is wider than high, else upright.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxElement {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageElement {
    /// The picture's project path.
    pub asset: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarcodeElement {
    /// The value, with tokens.
    pub value: String,
    #[serde(default, rename = "type")]
    pub kind: BarcodeType,
    /// The QR code's error correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr: Option<QrLevel>,
    /// PDF417's error correction, 0 to 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf417: Option<u8>,
    /// The value printed under a linear barcode.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub readable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Color>,
}

fn yes() -> bool {
    true
}
