// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `insight.cins`: an insight's definition (spec 117 §4, §4.4, §7.4; R12, R13, R14, R16).
//!
//! The Studio edits it as the draft, and Publish freezes a copy in each version. Its shape
//! follows the approved prototype's sample, with three changes:
//!
//! * `"format": 1` versions the file. The prototype's `$schema` and `kind` are gone: a file
//!   names its format once.
//! * The prototype's `file` is gone: an insight's path is where it is, and the manifest lists it.
//! * The prototype's `security` block is gone: row and column policies belong to the semantic
//!   model (`.csem`, spec §10, T5), where every insight that reads the model gets them.
//!
//! A visual reads one named query (`query`); the prototype's inline `data` is the Studio's
//! working state and is never written. Values a visual may leave unset are left out of the
//! file rather than written as `null`, and a `null` in a file reads as unset.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use super::json::{self, ModelError};
pub use super::look::*;

/// The one format this version reads and writes.
pub const FORMAT: u32 = 1;

/// An insight definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insight {
    /// Always [`FORMAT`]. A newer file is refused rather than half read.
    pub format: u32,
    /// The insight's id, its folder name under `insights/` (for example `sales-performance-2026`).
    pub id: String,
    /// The name people see.
    pub name: String,
    /// The semantic model it reads, as a project path (`insights/models/sales.csem`), for an insight made before
    /// queries (spec 124 R17). An insight without one reads queries only: its visuals read prep flows, whose Output
    /// carries the roles and the policies a model gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How often an open view re-reads its queries, as `15m` or `1h`; unset for never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    /// The dashboard pages, in order. At least one.
    pub pages: Vec<Page>,
    /// The named queries the visuals read (§7.4).
    #[serde(default)]
    pub queries: Vec<Query>,
    /// What an application may hand it in its address ([`crate::parameters`]): a filter starts with one, or a query's
    /// formulas read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<crate::parameters::Parameter>,
    /// The filters the page offers its readers, in the order they are shown (spec 124 R10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<InsightFilter>,
    /// Where the page shows them. Unset, as in an insight made before the panel, is the bar above the page; the first
    /// filter of an insight that says nothing asks for the panel ([`crate::filters::add_patch`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters_at: Option<FiltersAt>,
    /// The pictures its paper pages print, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pictures: super::picture::Pictures,
    /// The maps its developer added, by name, for the ones the product does not have (cities, neighborhoods).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub maps: crate::maps::Areas,
    /// Its readers may write notes to each other about it (M10, [`crate::notes`]). Off unless its developer turns it on;
    /// a version keeps what it was published with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes: bool,
    /// Its readers may ask it in words (M10, [`crate::ask`]): a model chooses a visual of any field of its queries that
    /// the reader's policies show them. Off unless its developer turns it on; a version keeps what it was published with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    /// The formats its readers may save a page's data in, from the page itself ([`crate::export::Format`]): none unless
    /// its developer lists them; a version keeps what it was published with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub export: Vec<String>,
    /// Its readers may look at it in another theme, by a button of the page ([`crate::look::Dress`]). Off unless its
    /// developer turns it on; a version keeps what it was published with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change_theme: bool,
    /// Colors and background (§4.4).
    #[serde(default)]
    pub theme: Theme,
}

/// A filter of the page (spec 124 R10, R11): a field the reader narrows the page by. It applies to
/// every visual whose query has a field of that name, as a slicer does ([`crate::cross::reach`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsightFilter {
    pub id: String,
    /// The field, by the name the queries give it. One filter to a field.
    pub field: String,
    /// The name readers see.
    pub label: String,
    pub kind: FilterKind,
    /// What the page starts with; unset starts with every row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<FilterDefault>,
    /// The parameters it starts with when they hold a value, in place of its default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<crate::parameters::FilterParameter>,
}

/// Where a page shows its filters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FiltersAt {
    /// A bar above the page.
    #[default]
    Bar,
    /// A panel at the page's left, which the reader can fold to give the visuals its width.
    Panel,
    /// The panel, folded when the page opens.
    Folded,
}

impl FiltersAt {
    pub const ALL: [FiltersAt; 3] = [FiltersAt::Panel, FiltersAt::Folded, FiltersAt::Bar];

    /// The word the file has.
    pub fn name(self) -> &'static str {
        match self {
            FiltersAt::Bar => "bar",
            FiltersAt::Panel => "panel",
            FiltersAt::Folded => "folded",
        }
    }

    pub fn from_name(name: &str) -> Option<FiltersAt> {
        FiltersAt::ALL.into_iter().find(|a| a.name() == name)
    }
}

/// What a filter lets the reader choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterKind {
    /// Some of the field's values, which the Backend lists for the reader.
    Values,
    /// From one number to another, both included; either end may be left open.
    Range,
    /// From one day to another, both included; either end may be left open.
    Period,
}

impl FilterKind {
    pub const ALL: [FilterKind; 3] = [FilterKind::Values, FilterKind::Range, FilterKind::Period];

    /// The word the file has.
    pub fn name(self) -> &'static str {
        match self {
            FilterKind::Values => "values",
            FilterKind::Range => "range",
            FilterKind::Period => "period",
        }
    }

    pub fn from_name(name: &str) -> Option<FilterKind> {
        FilterKind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Whether a field of type `ty` can have a filter of this kind: numbers have a range, dates a period, and any
    /// field a list of values.
    pub fn fits(self, ty: super::ColumnType) -> bool {
        use super::ColumnType::{Date, Decimal, Integer};
        match self {
            FilterKind::Values => true,
            FilterKind::Range => matches!(ty, Integer | Decimal),
            FilterKind::Period => ty == Date,
        }
    }

    /// The kind a new filter on a field of type `ty` starts with.
    pub fn for_type(ty: super::ColumnType) -> FilterKind {
        [FilterKind::Range, FilterKind::Period].into_iter().find(|k| k.fits(ty)).unwrap_or(FilterKind::Values)
    }
}

/// A period the calendar gives, worked out on the day the page is opened or printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    #[serde(rename = "today")]
    Today,
    #[serde(rename = "yesterday")]
    Yesterday,
    /// Seven days, today the last of them; the other two are the same.
    #[serde(rename = "last-7-days")]
    Last7Days,
    #[serde(rename = "last-30-days")]
    Last30Days,
    #[serde(rename = "last-90-days")]
    Last90Days,
    /// From the first day of the month to its last, so with the days still to come.
    #[serde(rename = "current-month")]
    CurrentMonth,
    #[serde(rename = "last-month")]
    LastMonth,
    #[serde(rename = "current-quarter")]
    CurrentQuarter,
    #[serde(rename = "last-quarter")]
    LastQuarter,
    #[serde(rename = "current-year")]
    CurrentYear,
    #[serde(rename = "last-year")]
    LastYear,
}

impl Span {
    /// Every period, in the order lists have them.
    pub const ALL: [Span; 11] = [
        Span::Today,
        Span::Yesterday,
        Span::Last7Days,
        Span::Last30Days,
        Span::Last90Days,
        Span::CurrentMonth,
        Span::LastMonth,
        Span::CurrentQuarter,
        Span::LastQuarter,
        Span::CurrentYear,
        Span::LastYear,
    ];

    /// The word the file has.
    pub fn name(self) -> &'static str {
        match self {
            Span::Today => "today",
            Span::Yesterday => "yesterday",
            Span::Last7Days => "last-7-days",
            Span::Last30Days => "last-30-days",
            Span::Last90Days => "last-90-days",
            Span::CurrentMonth => "current-month",
            Span::LastMonth => "last-month",
            Span::CurrentQuarter => "current-quarter",
            Span::LastQuarter => "last-quarter",
            Span::CurrentYear => "current-year",
            Span::LastYear => "last-year",
        }
    }

    pub fn from_name(name: &str) -> Option<Span> {
        Span::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Its first and last day, both included, on the day `now` begins with (`YYYY-MM-DD…`, the reader's own clock).
    pub fn ends(self, now: &str) -> Option<(String, String)> {
        use crate::formula::date::{add_months, format, from_ymd, parse, to_ymd};
        let today = parse(now.get(..10)?)?;
        let (y, m, _) = to_ymd(today);
        // `months` whole months from the one `back` months before the month `from` of this year.
        let whole = |from: i64, back: i64, months: i64| {
            let first = add_months(from_ymd(y, from, 1)?, -back)?;
            Some((first, add_months(first, months)? - 1))
        };
        let quarter = (m - 1) / 3 * 3 + 1;
        let (from, to) = match self {
            Span::Today => (today, today),
            Span::Yesterday => (today - 1, today - 1),
            Span::Last7Days => (today - 6, today),
            Span::Last30Days => (today - 29, today),
            Span::Last90Days => (today - 89, today),
            Span::CurrentMonth => whole(m, 0, 1)?,
            Span::LastMonth => whole(m, 1, 1)?,
            Span::CurrentQuarter => whole(quarter, 0, 3)?,
            Span::LastQuarter => whole(quarter, 3, 3)?,
            Span::CurrentYear => whole(1, 0, 12)?,
            Span::LastYear => whole(1, 12, 12)?,
        };
        Some((format(from), format(to)))
    }

    /// The period that starts and ends on these days, seen on the day `now` begins with.
    pub fn of(from: &str, to: &str, now: &str) -> Option<Span> {
        Span::ALL.into_iter().find(|s| s.ends(now).is_some_and(|(a, b)| a == from && b == to))
    }
}

/// A filter's starting value: `values` for a list, `from` and `to` for a range or a period, or `during` for a period
/// that follows the calendar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterDefault {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub during: Option<Span>,
}

impl FilterDefault {
    /// What a new filter of this kind starts with: a period, the current month; the others, every row.
    pub fn of_new(kind: FilterKind) -> Option<FilterDefault> {
        (kind == FilterKind::Period).then(|| FilterDefault { during: Some(Span::CurrentMonth), ..FilterDefault::default() })
    }

    /// Where it starts and ends on the day `now` begins with.
    pub fn ends(&self, now: &str) -> (Option<String>, Option<String>) {
        match self.during.and_then(|d| d.ends(now)) {
            Some((from, to)) => (Some(from), Some(to)),
            None => (self.from.clone(), self.to.clone()),
        }
    }
}

/// A dashboard page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub id: String,
    pub name: String,
    /// A fixed filter on every visual of the page, field to value.
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub filter: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub visuals: Vec<Visual>,
    /// What makes the page a paper report page (R11): its sheet, its rows and its bands. Such a page has no visuals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<super::paper::Paper>,
}

/// One card on a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Visual {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: VisualKind,
    /// The id of the query in [`Insight::queries`] it reads.
    pub query: String,
    pub title: String,
    /// The Studio rewrites the title from the slots while this is true.
    #[serde(default = "yes")]
    pub title_auto: bool,
    /// The slots: fields of the query. What each means depends on the kind (the axis, the
    /// slices, the rows…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dim: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dim2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure3: Option<String>,
    /// How a measure slot adds its field up, by the slot's key (`measure`, `measure2`, `measure3`), when the
    /// visual chose another aggregation than the field's own (T53). Only a choice that differs is kept, and the
    /// Backend accepts it because the version's own visual names it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agg: BTreeMap<String, super::semantic::Aggregation>,
    /// How a legend, a table's header or a reference names the field of a slot in [`Visual::agg`] or [`Visual::calc`]: a template
    /// with `{}` for the field's label, in the language the visual was made in (`"Average of {}"`). Kept only
    /// beside one of them; a slot with one and no caption is named by [`Aggregation::caption`] and [`Calculation::caption`].
    /// Under `total`, the word a pivot table heads its totals by, when it is not *Total*.
    ///
    /// [`Aggregation::caption`]: super::semantic::Aggregation::caption
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub captions: BTreeMap<String, String>,
    /// What a measure slot shows of its totals, by the slot's key: a running total, a share, a difference
    /// ([`Calculation`]). A kind it says nothing on draws the totals as they are, and the choice stays for the kind that
    /// has a use for it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub calc: BTreeMap<String, Calculation>,
    #[serde(default)]
    pub sort: Sort,
    /// Show the first `limit` rows only; 0 shows all.
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub scheme: Scheme,
    #[serde(default = "yes")]
    pub labels: bool,
    #[serde(default = "yes")]
    pub anim: bool,
    /// A fixed filter on this visual, field to value.
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub filter: Option<BTreeMap<String, String>>,
    /// Form factors the visual is hidden on.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hide: BTreeMap<FormFactor, bool>,
    /// The card's place on each form factor's grid. A form factor without one flows from Desktop.
    pub layout: BTreeMap<FormFactor, Cell>,
    /// The form factors the visual is placed freely on, off the grid (spec 125 R2). Its cell is kept, for going back.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub free: BTreeMap<FormFactor, Free>,
    /// Where a 3D chart is seen from when it opens; unset is [`View3d::START`]. A reader turns it from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<View3d>,
    /// The levels below the axis ([`Visual::dim`]), from the top: fields a reader goes down to by picking a value
    /// ([`crate::drill`]). A pivot table shows them as rows under one another ([`crate::pivot`]). A kind with nothing to
    /// pick from draws the axis, and the levels stay for one that has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drill: Vec<String>,
    /// How far down them the reader is.
    #[serde(skip)]
    pub way: crate::drill::Way,
    /// A pivot table shows its totals and subtotals. Off, only what the reader folds has its own.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub totals: bool,
    /// The rows of a pivot table a reader folded, and the level their selection is of.
    #[serde(skip)]
    pub seen: crate::pivot::Seen,
    /// A word cloud reads its dimension as text: it shows the words the values are made of, not the values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split: bool,
    /// What a narrative says ([`crate::narrative`]); unset is the text it starts with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The area a map draws: one of the insight's own ([`Insight::maps`]) or the product's
    /// ([`crate::maps::pack`]), as `US`, `europe` or `Bairros`. Unset is the world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// That area, given to the visual by the document it is read from ([`crate::player::PlayerDoc`]).
    #[serde(skip)]
    pub drawn_on: Option<std::sync::Arc<crate::maps::Area>>,
    /// The visual's own look, over the theme's (§4.4, spec 125).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
}

fn yes() -> bool {
    true
}

impl Visual {
    /// Where a 3D chart is seen from: an angle that can be drawn, whatever the file says.
    pub fn seen_from(&self) -> View3d {
        self.view.unwrap_or(View3d::START).kept()
    }
}

/// What a value shows of the totals of its visual's groups, worked out from the other groups ([`crate::calc`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Calculation {
    /// The total so far, in the order the visual shows.
    Running,
    /// The percentage it is of the whole.
    Share,
    /// How much it is above or below the one before it on the axis.
    Change,
    /// The same, as a percentage of the one before.
    Growth,
}

impl Calculation {
    pub const ALL: [Calculation; 4] = [Calculation::Running, Calculation::Share, Calculation::Change, Calculation::Growth];

    /// The word the insight file has for it.
    pub fn key(self) -> &'static str {
        match self {
            Calculation::Running => "running",
            Calculation::Share => "share",
            Calculation::Change => "change",
            Calculation::Growth => "growth",
        }
    }

    /// How a field calculated this way is named when the visual carries no caption of its own, as
    /// [`Aggregation::caption`](super::semantic::Aggregation::caption) does.
    pub fn caption(self) -> &'static str {
        match self {
            Calculation::Running => "Running total of {}",
            Calculation::Share => "{} (% of total)",
            Calculation::Change => "Change in {}",
            Calculation::Growth => "% change in {}",
        }
    }

    /// Its values are percentages.
    pub fn percent(self) -> bool {
        matches!(self, Calculation::Share | Calculation::Growth)
    }

    /// The ones a visual of `kind` has a use for: all of them where the first dimension is an axis with an order, a share
    /// alone where its values are places, tiles or the cells of a pivot table. A donut's slices are shares already.
    pub fn offered(kind: VisualKind) -> &'static [Calculation] {
        match kind {
            VisualKind::Column | VisualKind::Bar | VisualKind::Line | VisualKind::Area | VisualKind::Table | VisualKind::Heatmap | VisualKind::Bar3d => &Calculation::ALL,
            VisualKind::Treemap | VisualKind::Map | VisualKind::Pivot => &[Calculation::Share],
            VisualKind::Kpi | VisualKind::Gauge | VisualKind::Donut | VisualKind::Scatter | VisualKind::Cloud | VisualKind::Narrative => &[],
        }
    }
}

/// Where a 3D chart is seen from, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View3d {
    /// How far the chart is turned about its upright axis, -180 to 180: 0 is from the front, 90 from its left side.
    pub turn: f64,
    /// How far above the floor the eye is: 0 would be level with it and 90 straight above.
    pub tilt: f64,
}

impl View3d {
    /// From the front, a little to its right and above.
    pub const START: View3d = View3d { turn: -35.0, tilt: 28.0 };
    /// The least and the most tilt: the floor never closes to a line, nor the boxes to their tops.
    pub const TILTS: (f64, f64) = (5.0, 80.0);
    /// Degrees for each pixel dragged, across and down.
    const DRAG: (f64, f64) = (0.55, 0.45);

    /// The same angle within what can be drawn.
    pub fn kept(self) -> View3d {
        let turn = (self.turn + 180.0).rem_euclid(360.0) - 180.0;
        View3d { turn, tilt: self.tilt.clamp(View3d::TILTS.0, View3d::TILTS.1) }
    }

    /// After a drag of `x` pixels to the right and `y` down: the near side of the chart follows the pointer.
    pub fn dragged(self, x: f64, y: f64) -> View3d {
        View3d { turn: self.turn + x * View3d::DRAG.0, tilt: self.tilt + y * View3d::DRAG.1 }.kept()
    }
}

/// The kinds of visual the format knows. Phase 1's player draws eight (plan D8); the
/// others are kept so a file the prototype wrote still reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisualKind {
    Kpi,
    Gauge,
    Column,
    Bar,
    Line,
    Area,
    Donut,
    Table,
    Scatter,
    Heatmap,
    Treemap,
    Pivot,
    Bar3d,
    /// A word cloud: the values of a dimension, each as large as its measure.
    Cloud,
    /// Words about the data, from a text with its fields in it ([`crate::narrative`]).
    Narrative,
    /// An area by its regions, each as dark as its measure ([`crate::maps`]).
    Map,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// The dimension's own order: numbers by value; days, months, quarters, years and weekdays by the calendar
    /// ([`crate::calendar`]). Any other value in the order the query's rows bring it.
    #[default]
    Natural,
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    #[default]
    Spectrum,
    Cool,
    Warm,
}

/// Desktop (12 columns), Tablet (8) and Phone (4). Paper has its own layout (Phase 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormFactor {
    Desktop,
    Tablet,
    Phone,
}

impl FormFactor {
    /// Grid columns.
    pub fn columns(self) -> u32 {
        match self {
            FormFactor::Desktop => 12,
            FormFactor::Tablet => 8,
            FormFactor::Phone => 4,
        }
    }
}

/// A card's place on the grid, in columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A named query (§7.4). `text` is checked against the grammar by validation (T11), not here.
///
/// It is stored as `text`, which only the IDE and the Backend read. The Studio in the browser holds its `dataset`
/// instead, and no text (T52, the rule of 2026-12-11): the IDE answers one for the other. When a query has both,
/// the dataset is the newer, and [`Query::settle`] writes the text from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub id: String,
    pub name: String,
    /// The data source of its FROM table, by the source's logical name.
    pub source: String,
    pub lang: Lang,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset: Option<crate::dataset::Dataset>,
}

impl Query {
    /// The query's value: its dataset's when it has one, else its text's.
    pub fn parsed(&self) -> Result<crate::sql::Query, String> {
        match &self.dataset {
            Some(ds) => ds.query(),
            None => crate::sql::parse(&self.text, self.lang.into()).map_err(|r| r.to_string()),
        }
    }

    /// As stored: the text written from the dataset when it has one, and no dataset. A dataset that is not a query
    /// is kept, so validation says why.
    pub fn settle(&mut self) {
        if let Some(ds) = &self.dataset {
            if let Ok(text) = ds.text(self.lang.into()) {
                self.text = text;
                self.source = ds.tables[0].table.clone();
                self.dataset = None;
            }
        }
    }

    /// As the Studio is given it: the dataset in place of the text. A text that is not a query of the grammar gives
    /// no dataset, and the answer says why, in the grammar's words.
    pub fn for_studio(&self) -> (Query, Option<String>) {
        let mut q = self.clone();
        let problem = match crate::sql::parse(&self.text, self.lang.into()) {
            Ok(parsed) if self.dataset.is_none() => {
                q.dataset = Some(crate::dataset::Dataset::of(&parsed));
                None
            }
            Ok(_) => None,
            Err(r) => Some(r.message),
        };
        q.text.clear();
        (q, problem)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Sql,
    Partiql,
}

impl From<Lang> for crate::sql::Dialect {
    fn from(l: Lang) -> Self {
        match l {
            Lang::Sql => crate::sql::Dialect::Sql,
            Lang::Partiql => crate::sql::Dialect::Partiql,
        }
    }
}

/// The insight's colors and background (§4.4). `card` and `ink` unset mean the Studio's
/// default card and automatic, high-contrast text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    #[serde(default)]
    pub canvas: Canvas,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Color>,
    /// The theme every visual wears that chose none: a built-in one or one of `themes` (spec 125 R8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// The insight's own themes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<CssTheme>,
}

/// The background behind the cards on Desktop, Tablet and Phone.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Canvas {
    pub kind: CanvasKind,
    /// The base color; unset is the Studio's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The animation when `kind` is `anim`. Kept when another kind is chosen, so switching back
    /// restores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<Anim>,
    /// Gradients over the base color, the first on top (spec 125 R3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Gradient>,
    /// The animation's colors, one turn in seconds, and opacity (spec 125 R7); unset is [`Backdrop::new`]'s.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f64>,
    /// How many stars pass, when the animation is `stars`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stars: Option<u32>,
    /// The vector image when `kind` is `image`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<CanvasImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CanvasKind {
    #[default]
    Color,
    Anim,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Anim {
    Aurora,
    Waves,
    Constellation,
    Drift,
    Stars,
}

impl Anim {
    pub const ALL: [Anim; 5] = [Anim::Aurora, Anim::Waves, Anim::Constellation, Anim::Drift, Anim::Stars];

    pub fn name(self) -> &'static str {
        match self {
            Anim::Aurora => "aurora",
            Anim::Waves => "waves",
            Anim::Constellation => "constellation",
            Anim::Drift => "drift",
            Anim::Stars => "stars",
        }
    }

    pub fn from_name(s: &str) -> Option<Anim> {
        Anim::ALL.into_iter().find(|a| a.name() == s)
    }
}

/// A cleaned SVG stored in the file, so no deployment fetches anything (§4.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasImage {
    pub name: String,
    pub svg: String,
    pub fit: Fit,
    /// 0 to 1.
    pub opacity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    Cover,
    Contain,
    Tile,
}

/// A color as `#rrggbb`, kept as written so a file round-trips byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Color(String);

impl Color {
    /// `text` if it is `#` and six hex digits, either case.
    pub fn parse(text: &str) -> Option<Color> {
        let b = text.as_bytes();
        (b.len() == 7 && b[0] == b'#' && b[1..].iter().all(u8::is_ascii_hexdigit)).then(|| Color(text.to_string()))
    }

    /// Red, green and blue.
    pub fn rgb(&self) -> (u8, u8, u8) {
        let h = |i: usize| u8::from_str_radix(&self.0[i..i + 2], 16).expect("checked when parsed");
        (h(1), h(3), h(5))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("`{s}` is not a color; write #rrggbb")))
    }
}

impl Insight {
    /// Reads an `insight.cins`. Refuses an unknown field, a value of the wrong kind and a
    /// format other than [`FORMAT`], naming the member.
    pub fn from_json(text: &str) -> Result<Insight, ModelError> {
        // The format first, so a newer file says so instead of failing on its first new field.
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(text) {
            match m.get("format").and_then(|v| v.as_u64()) {
                Some(f) if f == u64::from(FORMAT) => {}
                Some(f) => {
                    return Err(ModelError::at(
                        "format",
                        format!("format {f} is not one this version reads (it reads format {FORMAT}); open it with a newer PowerRustCOBOL"),
                    ))
                }
                None => return Err(ModelError::at("format", format!("missing; an insight file starts with \"format\": {FORMAT}"))),
            }
        }
        let insight: Insight = json::read(text)?;
        if insight.pages.is_empty() {
            return Err(ModelError::at("pages", "an insight has at least one page"));
        }
        Ok(insight)
    }

    /// The canonical bytes of the definition: what the IDE writes and a version hashes.
    pub fn to_json(&self) -> String {
        json::write(self)
    }
}
