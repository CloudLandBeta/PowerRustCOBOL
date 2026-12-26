// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Core data model: `Form`, `Control`, `ControlType`, `EventBinding`, `AnimationDef`.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

// ── Geometry ──────────────────────────────────────────────────────────────────

/// Bounding rectangle of a control in form-space pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

impl Default for Rect {
    fn default() -> Self {
        Self::new(0, 0, 100, 30)
    }
}

// ── PropValue ─────────────────────────────────────────────────────────────────

/// The value of a control property.
///
/// `untagged`, so a serialized value is the scalar itself rather than
/// `{ Int = 10 }`. The one place this is serialized is the project's theme
/// defaults table in `cobolt.toml` ([`ThemeDefaults`]), which a developer reads
/// and hand-edits — `CornerRadius = 10` and `ShadowEnabled = true` are what it
/// should say. The `.cfrm` serializer is hand-written and does not go through
/// serde, so nothing else changes shape.
///
/// Variant order is the deserialization order: an integer will not parse as a
/// `String`, so `Int` and `Bool` still win their own scalars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropValue {
    String(String),
    Int(i64),
    Bool(bool),
}


impl PropValue {
    pub fn as_str(&self) -> &str {
        if let PropValue::String(s) = self {
            s
        } else {
            ""
        }
    }
    pub fn as_i64(&self) -> i64 {
        match self {
            PropValue::Int(n) => *n,
            PropValue::Bool(b) => *b as i64,
            PropValue::String(s) => s.parse().unwrap_or(0),
        }
    }
    pub fn as_bool(&self) -> bool {
        match self {
            PropValue::Bool(b) => *b,
            PropValue::Int(n) => *n != 0,
            PropValue::String(s) => !s.is_empty() && s != "0" && s != "false",
        }
    }
    pub fn to_xml_string(&self) -> String {
        match self {
            PropValue::String(s) => s.clone(),
            PropValue::Int(n) => n.to_string(),
            PropValue::Bool(b) => {
                if *b {
                    "1".to_owned()
                } else {
                    "0".to_owned()
                }
            }
        }
    }
}

impl From<&str> for PropValue {
    fn from(s: &str) -> Self {
        PropValue::String(s.to_owned())
    }
}
impl From<String> for PropValue {
    fn from(s: String) -> Self {
        PropValue::String(s)
    }
}
impl From<i64> for PropValue {
    fn from(n: i64) -> Self {
        PropValue::Int(n)
    }
}
impl From<i32> for PropValue {
    fn from(n: i32) -> Self {
        PropValue::Int(n as i64)
    }
}
impl From<bool> for PropValue {
    fn from(b: bool) -> Self {
        PropValue::Bool(b)
    }
}

impl std::fmt::Display for PropValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_xml_string())
    }
}

// ── Advanced DataGrid model (spec 023) ───────────────────────────────────────

pub const DATAGRID_ADVANCED_PROP: &str = "AdvancedGrid";
pub const DATAGRID_ADVANCED_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataGridCsvExportMode {
    Filtered,
    AllRows,
}

impl Default for DataGridCsvExportMode {
    fn default() -> Self {
        Self::Filtered
    }
}

impl DataGridCsvExportMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filtered => "Filtered",
            Self::AllRows => "AllRows",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "allrows" | "all_rows" => Self::AllRows,
            _ => Self::Filtered,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataGridGridLineStyle {
    Solid,
    Dash,
    Dots,
    /// Dash, dot, dash — documented all along, and until 2026-09-25 drawn
    /// as Solid because the engine had no such style.
    DashDot,
    None,
}

impl Default for DataGridGridLineStyle {
    fn default() -> Self {
        Self::Solid
    }
}

impl DataGridGridLineStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dash => "Dash",
            Self::Dots => "Dots",
            Self::DashDot => "DashDot",
            Self::None => "None",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dash" | "dashed" => Self::Dash,
            "dot" | "dots" | "dotted" => Self::Dots,
            "dashdot" | "dash-dot" | "dash dot" | "dashdotted" => Self::DashDot,
            "none" | "off" | "false" => Self::None,
            _ => Self::Solid,
        }
    }
}

/// What a column's `width` number means.
///
/// A grid used to be able to say only "this column is 120 points wide", which
/// is the wrong unit for most of a table: the columns that should hold their
/// size are the narrow, predictable ones — a flag, a code, a date — while the
/// ones carrying prose want a share of whatever width the form ends up at.
/// Mixing the two is the point; neither alone lays a table out well.
///
/// `Points` is the default and is what every existing `.cfrm` gets on load, so
/// a saved grid is laid out exactly as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DataGridWidthUnit {
    /// `width` is a fixed measurement in points.
    #[default]
    Points,
    /// `width` is a percentage (0–100) of the grid's usable width.
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataGridTextAlignment {
    Left,
    Center,
    Right,
}

impl Default for DataGridTextAlignment {
    fn default() -> Self {
        Self::Left
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataGridCellFrame {
    pub enabled: bool,
    pub background_color: String,
    pub foreground_color: String,
    pub padding: u16,
    pub corner_radius: u16,
    #[serde(default = "DataGridCellFrame::default_shape")]
    pub shape: String,
}

impl Default for DataGridCellFrame {
    fn default() -> Self {
        Self {
            enabled: false,
            background_color: "#1BC47D".into(),
            foreground_color: "#FFFFFF".into(),
            padding: 6,
            corner_radius: 8,
            shape: Self::default_shape(),
        }
    }
}

impl DataGridCellFrame {
    fn default_shape() -> String {
        "Pill".into()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataGridGauge {
    pub enabled: bool,
    pub min: f64,
    pub max: f64,
    pub fill_color: String,
    pub background_color: String,
    pub show_text: bool,
}

impl Default for DataGridGauge {
    fn default() -> Self {
        Self {
            enabled: false,
            min: 0.0,
            max: 100.0,
            fill_color: "#3F86F5".into(),
            background_color: "#22314A".into(),
            show_text: true,
        }
    }
}

impl DataGridGauge {
    pub fn fraction_for_value(&self, value: &str) -> Option<f32> {
        if !self.enabled {
            return None;
        }
        let parsed = value.trim().parse::<f64>().ok()?;
        let span = self.max - self.min;
        if span.abs() <= f64::EPSILON {
            return Some(0.0);
        }
        Some(((parsed - self.min) / span).clamp(0.0, 1.0) as f32)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataGridValueStyleRule {
    pub value: String,
    pub foreground_color: String,
    pub background_color: String,
    pub frame_background_color: String,
    pub frame_foreground_color: String,
}

impl Default for DataGridValueStyleRule {
    fn default() -> Self {
        Self {
            value: String::new(),
            foreground_color: "#FFFFFF".into(),
            background_color: "#00000000".into(),
            frame_background_color: "#1BC47D".into(),
            frame_foreground_color: "#FFFFFF".into(),
        }
    }
}

/// Where a Dropdown cell's list comes from (spec 095 R15).
///
/// Only `Static`, `CobolTable` and `IndexedFile` are read at run time; the other
/// two are what the binding editor can name but the runtime does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DataGridDropdownOrigin {
    /// `items` — one `CODE=Label` (or just a value) per line.
    #[default]
    Static,
    /// The two OCCURS items `value_field` and `display_field` of the COBOL table `source`.
    CobolTable,
    /// The two fields of the records of the indexed file whose definition is `source`.
    IndexedFile,
    SqlControl,
    RestApi,
}

/// The list a Dropdown cell opens, and where it comes from (spec 095 R15). The
/// cell holds the item's **value**; the list shows its **display text**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DataGridDropdown {
    #[serde(default)]
    pub origin: DataGridDropdownOrigin,
    /// The table's name, or the `.cidx` path (project-relative), or the control's id.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub value_field: String,
    #[serde(default)]
    pub display_field: String,
    /// At most this many items (0: no limit).
    #[serde(default)]
    pub limit: u32,
    /// `Static`: one `CODE=Label` per line; a line without `=` is both.
    #[serde(default)]
    pub items: String,
}

impl DataGridDropdown {
    /// The static items as `(value, display text)`, in order.
    pub fn static_items(&self) -> Vec<(String, String)> {
        parse_dropdown_items(&self.items)
    }
}

/// `CODE=Label` per line → `(value, display text)`; a line with no `=` is both.
/// Blank lines are skipped.
pub fn parse_dropdown_items(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match line.split_once('=') {
            Some((code, label)) => (code.trim().to_owned(), label.trim().to_owned()),
            None => (line.to_owned(), line.to_owned()),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataGridColumn {
    pub id: String,
    pub title: String,
    pub source_name: String,
    pub value_type: String,
    #[serde(default)]
    pub cobol_mask: String,
    #[serde(default = "DataGridColumn::default_edit_control")]
    pub edit_control: String,
    #[serde(default)]
    pub control_kind: String,
    /// What a Checkbox cell holds when checked and when unchecked (spec 095,
    /// `CheckedValue` / `UncheckedValue`). Empty: the pair the cell's own data
    /// already uses (`Y`/`N`, `1`/`0`, `true`/`false` …), and `Y`/`N` for a cell
    /// that is empty — see `datagrid::checkbox_checked`.
    #[serde(default)]
    pub checked_value: String,
    #[serde(default)]
    pub unchecked_value: String,
    /// Where a Dropdown cell's list comes from (spec 095). `None`: no list.
    #[serde(default)]
    pub dropdown: Option<DataGridDropdown>,
    pub width: f32,
    /// What `width` is measured in. `#[serde(default)]` — every grid saved
    /// before this reads back as `Points` and lays out unchanged.
    #[serde(default)]
    pub width_unit: DataGridWidthUnit,
    pub visible: bool,
    pub frozen: bool,
    pub filter_enabled: bool,
    pub sort_enabled: bool,
    #[serde(default = "DataGridColumn::default_header_font_size")]
    pub header_font_size: u16,
    pub text_alignment: DataGridTextAlignment,
    pub foreground_color: String,
    pub background_color: String,
    #[serde(default)]
    pub background_pattern: String,
    #[serde(default)]
    pub background_image: String,
    /// Corner radius (px) applied to an `Image` edit-control cell's picture.
    #[serde(default)]
    pub image_corner_radius: f32,
    /// Draw a soft drop shadow behind an `Image` edit-control cell's picture.
    #[serde(default)]
    pub image_shadow: bool,
    #[serde(default)]
    pub font_name: String,
    #[serde(default)]
    pub font_size: u16,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    pub frame: Option<DataGridCellFrame>,
    pub gauge: Option<DataGridGauge>,
    pub value_style_rules: Vec<DataGridValueStyleRule>,
    /// A Button column's own caption (spec 106) — the same on every row, for a button
    /// that stands for an action rather than showing data. Empty: none. Never written
    /// when empty, so a grid saved before spec 106 saves exactly as it did.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub button_caption: String,
    /// A Button column's own icon: a name from the system icon catalogue
    /// (`icons::menu_icon_names`). Empty: none. Written like `button_caption`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub button_icon: String,
}

impl Default for DataGridColumn {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            source_name: String::new(),
            value_type: "string".into(),
            cobol_mask: String::new(),
            edit_control: Self::default_edit_control(),
            control_kind: String::new(),
            checked_value: String::new(),
            unchecked_value: String::new(),
            dropdown: None,
            width: 120.0,
            width_unit: DataGridWidthUnit::Points,
            visible: true,
            frozen: false,
            filter_enabled: false,
            sort_enabled: true,
            header_font_size: Self::default_header_font_size(),
            text_alignment: DataGridTextAlignment::Left,
            foreground_color: "#000000".into(),
            background_color: "#00000000".into(),
            background_pattern: String::new(),
            background_image: String::new(),
            image_corner_radius: 0.0,
            image_shadow: false,
            font_name: String::new(),
            font_size: 0,
            bold: false,
            italic: false,
            underline: false,
            frame: None,
            gauge: None,
            value_style_rules: Vec::new(),
            button_caption: String::new(),
            button_icon: String::new(),
        }
    }
}

impl DataGridColumn {
    fn default_edit_control() -> String {
        "Textbox".into()
    }

    /// The column's text colour is still the black every column is seeded with
    /// ([`DataGridColumn::default`], and every column a `Columns` line makes):
    /// it names no colour of its own, so a grid whose `ForegroundColor` the
    /// developer chose draws this column's text in that colour. Both painters
    /// ask it, so the desktop and the browser agree. Only the seed's own
    /// spelling counts: the column editor writes `#RRGGBBAA`, so a column the
    /// developer set to black reads `#000000FF` and keeps it.
    pub fn foreground_is_seeded(&self) -> bool {
        self.foreground_color.trim().trim_start_matches('#').eq_ignore_ascii_case("000000")
    }

    /// The cell kind the renderer draws: `control_kind` when set, else `edit_control`.
    pub fn kind(&self) -> &str {
        if self.control_kind.trim().is_empty() {
            &self.edit_control
        } else {
            &self.control_kind
        }
    }

    /// A Button column (spec 106).
    pub fn is_button(&self) -> bool {
        self.kind().eq_ignore_ascii_case("button")
    }

    /// A Button column that carries its own caption or icon — an action on every row, not
    /// a picture of the row's data (spec 106 R9).
    pub fn has_own_button(&self) -> bool {
        self.is_button()
            && (!self.button_caption.trim().is_empty() || !self.button_icon.trim().is_empty())
    }

    /// What a Button cell shows: the column's own icon and caption when it has them (spec
    /// 106 R10); otherwise the cell's value, as before — `icon:<name>` for an icon, any
    /// other text for a caption. Returns `(icon, caption)`; either may be empty.
    pub fn button_face<'a>(&'a self, cell: &'a str) -> (&'a str, &'a str) {
        if self.has_own_button() {
            (self.button_icon.trim(), self.button_caption.trim())
        } else if let Some(name) = cell.trim().strip_prefix("icon:") {
            (name.trim(), "")
        } else {
            ("", cell)
        }
    }

    fn default_header_font_size() -> u16 {
        12
    }

    pub fn value_style_rule_for(&self, value: &str) -> Option<&DataGridValueStyleRule> {
        self.value_style_rules
            .iter()
            .find(|rule| rule.value.eq_ignore_ascii_case(value.trim()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataGridRowHeightOverride {
    pub row_index: usize,
    pub height: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataGridFilter {
    pub column_id: String,
    pub value: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataGridAdvanced {
    pub schema_version: u16,
    pub columns: Vec<DataGridColumn>,
    pub frozen_columns: usize,
    pub frozen_rows: usize,
    pub row_height: u16,
    pub row_overrides: Vec<DataGridRowHeightOverride>,
    pub filters: Vec<DataGridFilter>,
    pub csv_export_mode: DataGridCsvExportMode,
    pub csv_delimiter: String,
    pub grid_line_style: DataGridGridLineStyle,
    pub selectable_text: bool,
}

impl Default for DataGridAdvanced {
    fn default() -> Self {
        Self {
            schema_version: DATAGRID_ADVANCED_SCHEMA_VERSION,
            columns: Vec::new(),
            frozen_columns: 0,
            frozen_rows: 0,
            row_height: 22,
            row_overrides: Vec::new(),
            filters: Vec::new(),
            csv_export_mode: DataGridCsvExportMode::Filtered,
            csv_delimiter: ",".into(),
            grid_line_style: DataGridGridLineStyle::Solid,
            selectable_text: true,
        }
    }
}

impl DataGridAdvanced {
    pub fn from_control(control: &Control) -> Self {
        if let Some(raw) = control
            .get_prop(DATAGRID_ADVANCED_PROP)
            .map(PropValue::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Ok(mut advanced) = serde_json::from_str::<Self>(raw) {
                if advanced.schema_version == 0 {
                    advanced.schema_version = DATAGRID_ADVANCED_SCHEMA_VERSION;
                }
                advanced.apply_runtime_overrides(control);
                return advanced;
            }
        }

        let mut advanced = Self::default();
        advanced.apply_property_defaults(control);
        advanced.columns = control
            .get_prop("Columns")
            .map(PropValue::as_str)
            .map(Self::columns_from_legacy_property)
            .unwrap_or_default();
        advanced.apply_runtime_overrides(control);
        advanced
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    pub fn set_column_width(&mut self, column_index: usize, width: f32) {
        if let Some(column) = self.columns.get_mut(column_index) {
            column.width = width.max(32.0);
        }
    }

    pub fn column_width(&self, column_index: usize) -> Option<f32> {
        self.columns
            .get(column_index)
            .map(|column| column.width.max(1.0))
    }

    pub fn set_column_width_by_key(&mut self, column_key: &str, width: f32) -> bool {
        if let Some(index) = self.column_index_for_key(column_key) {
            self.set_column_width(index, width);
            return true;
        }
        false
    }

    pub fn move_column(&mut self, from: usize, to: usize) -> bool {
        if from >= self.columns.len() || to >= self.columns.len() || from == to {
            return false;
        }
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
        true
    }

    pub fn move_column_left(&mut self, column_index: usize) -> bool {
        if column_index == 0 {
            return false;
        }
        self.move_column(column_index, column_index - 1)
    }

    pub fn move_column_right(&mut self, column_index: usize) -> bool {
        self.move_column(column_index, column_index + 1)
    }

    pub fn set_filter(&mut self, column_id: impl Into<String>, value: impl Into<String>) {
        let column_id = column_id.into();
        let value = value.into();
        if let Some(filter) = self
            .filters
            .iter_mut()
            .find(|filter| filter.column_id.eq_ignore_ascii_case(&column_id))
        {
            filter.value = value;
            filter.active = !filter.value.trim().is_empty();
            return;
        }
        self.filters.push(DataGridFilter {
            column_id,
            active: !value.trim().is_empty(),
            value,
        });
    }

    pub fn filtered_row_indices(&self, rows: &[Vec<String>]) -> Vec<usize> {
        let source_names: Vec<String> = self
            .columns
            .iter()
            .map(|column| column.source_name.clone())
            .collect();
        self.filtered_row_indices_for_sources(rows, &source_names)
    }

    pub fn filtered_row_indices_for_sources(
        &self,
        rows: &[Vec<String>],
        source_names: &[String],
    ) -> Vec<usize> {
        // A filter on a Button column (spec 106) is ignored: the column holds actions,
        // not values, so it would hide every row.
        let on_button = |filter: &DataGridFilter| {
            self.columns.iter().any(|c| {
                c.is_button()
                    && [&c.id, &c.source_name, &c.title]
                        .iter()
                        .any(|n| !n.trim().is_empty() && n.eq_ignore_ascii_case(&filter.column_id))
            })
        };
        let active_filters: Vec<&DataGridFilter> = self
            .filters
            .iter()
            .filter(|filter| filter.active && !filter.value.trim().is_empty() && !on_button(filter))
            .collect();
        if active_filters.is_empty() {
            return (0..rows.len()).collect();
        }

        rows.iter()
            .enumerate()
            .filter_map(|(row_index, row)| {
                let keep = active_filters.iter().all(|filter| {
                    let Some(column_index) =
                        self.source_index_for_filter(filter.column_id.as_str(), source_names)
                    else {
                        return false;
                    };
                    row.get(column_index)
                        .map(|value| {
                            value
                                .to_ascii_lowercase()
                                .contains(&filter.value.to_ascii_lowercase())
                        })
                        .unwrap_or(false)
                });
                keep.then_some(row_index)
            })
            .collect()
    }

    fn source_index_for_filter(&self, column_id: &str, source_names: &[String]) -> Option<usize> {
        let column = self.columns.iter().find(|column| {
            column.id.eq_ignore_ascii_case(column_id)
                || column.source_name.eq_ignore_ascii_case(column_id)
                || column.title.eq_ignore_ascii_case(column_id)
        })?;
        source_names.iter().position(|source_name| {
            source_name.eq_ignore_ascii_case(&column.source_name)
                || source_name.eq_ignore_ascii_case(&column.title)
                || source_name.eq_ignore_ascii_case(&column.id)
        })
    }

    fn apply_property_defaults(&mut self, control: &Control) {
        self.row_height = control
            .get_prop("RowHeight")
            .map(PropValue::as_i64)
            .filter(|h| *h > 0)
            .map(|h| h.min(u16::MAX as i64) as u16)
            .unwrap_or(self.row_height);
        self.frozen_columns = control
            .get_prop("FrozenColumns")
            .map(PropValue::as_i64)
            .filter(|n| *n >= 0)
            .map(|n| n as usize)
            .unwrap_or(self.frozen_columns);
        self.frozen_rows = control
            .get_prop("FrozenRows")
            .map(PropValue::as_i64)
            .filter(|n| *n >= 0)
            .map(|n| n as usize)
            .unwrap_or(self.frozen_rows);
        self.csv_export_mode = control
            .get_prop("CSVExportMode")
            .map(PropValue::as_str)
            .map(DataGridCsvExportMode::from_str)
            .unwrap_or(self.csv_export_mode);
        self.csv_delimiter = control
            .get_prop("CSVDelimiter")
            .map(PropValue::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.csv_delimiter)
            .to_string();
        self.grid_line_style = control
            .get_prop("GridLineStyle")
            .map(PropValue::as_str)
            .map(DataGridGridLineStyle::from_str)
            .unwrap_or(self.grid_line_style);
        self.selectable_text = control
            .get_prop("SelectableText")
            .map(PropValue::as_bool)
            .unwrap_or(self.selectable_text);
        // `ColumnFilters` (`column=value` lines) set in the designer filters
        // the grid from the start. It was only ever a read-back mirror of the
        // runtime filters, and filtered nothing (property audit, 2026-09-25).
        if let Some(raw) = control.get_prop("ColumnFilters").map(PropValue::as_str) {
            self.set_filters_from_lines(raw);
        }
    }

    fn set_filters_from_lines(&mut self, raw: &str) {
        self.filters.clear();
        for line in raw.lines() {
            let Some((column, value)) = line.split_once('=') else {
                continue;
            };
            let column = column.trim();
            if !column.is_empty() {
                self.set_filter(column, value.trim());
            }
        }
    }

    fn apply_runtime_overrides(&mut self, control: &Control) {
        if let Some(height) = control
            .get_prop("_RuntimeRowHeight")
            .map(PropValue::as_i64)
            .filter(|height| *height > 0)
        {
            self.row_height = height.min(u16::MAX as i64) as u16;
        }
        if let Some(columns) = control
            .get_prop("_RuntimeFrozenColumns")
            .map(PropValue::as_i64)
            .filter(|columns| *columns >= 0)
        {
            self.frozen_columns = columns as usize;
        }
        if let Some(rows) = control
            .get_prop("_RuntimeFrozenRows")
            .map(PropValue::as_i64)
            .filter(|rows| *rows >= 0)
        {
            self.frozen_rows = rows as usize;
        }
        if let Some(raw) = control
            .get_prop("_RuntimeColumnFilters")
            .map(PropValue::as_str)
        {
            self.set_filters_from_lines(raw);
        }
        if let Some(style) = control
            .get_prop("_RuntimeGridLineStyle")
            .map(PropValue::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.grid_line_style = DataGridGridLineStyle::from_str(style);
        }
        if let Some(raw) = control
            .get_prop("_RuntimeColumnWidths")
            .map(PropValue::as_str)
        {
            for line in raw.lines() {
                let Some((column, width)) = line.split_once('=') else {
                    continue;
                };
                let Ok(width) = width.trim().parse::<f32>() else {
                    continue;
                };
                self.set_column_width_by_key(column.trim(), width);
            }
        }
        // `SetColumnTitle(column, title)` — a heading in the running
        // language: a designed title is one language only.
        if let Some(raw) = control
            .get_prop("_RuntimeColumnTitles")
            .map(PropValue::as_str)
        {
            for line in raw.lines() {
                let Some((column, title)) = line.split_once('=') else {
                    continue;
                };
                if let Some(ix) = self.column_index_for_key(column.trim()) {
                    self.columns[ix].title = title.trim().to_owned();
                }
            }
        }
    }

    fn column_index_for_key(&self, column_key: &str) -> Option<usize> {
        let trimmed = column_key.trim();
        if trimmed.is_empty() {
            return None;
        }
        // A number is the column's place, counting from 1 as COBOL does; 0
        // names none. (It used to try 0-based first, so `2` meant the third
        // column whenever there was one.)
        if let Ok(place) = trimmed.parse::<usize>() {
            return place.checked_sub(1).filter(|ix| *ix < self.columns.len());
        }
        self.columns.iter().position(|column| {
            column.id.eq_ignore_ascii_case(trimmed)
                || column.source_name.eq_ignore_ascii_case(trimmed)
                || column.title.eq_ignore_ascii_case(trimmed)
        })
    }

    fn columns_from_legacy_property(raw: &str) -> Vec<DataGridColumn> {
        raw.lines()
            .filter_map(|line| {
                let spec = line.trim();
                if spec.is_empty() {
                    return None;
                }
                let (name, value_type) = spec
                    .split_once(':')
                    .map(|(name, ty)| (name.trim(), ty.trim()))
                    .unwrap_or((spec, "string"));
                if name.is_empty() {
                    return None;
                }
                let id = name
                    .chars()
                    .map(|ch| {
                        if ch.is_ascii_alphanumeric() {
                            ch.to_ascii_uppercase()
                        } else {
                            '_'
                        }
                    })
                    .collect();
                Some(DataGridColumn {
                    id,
                    title: name.to_string(),
                    source_name: name.to_string(),
                    value_type: if value_type.is_empty() {
                        "string".into()
                    } else {
                        value_type.to_ascii_lowercase()
                    },
                    ..DataGridColumn::default()
                })
            })
            .collect()
    }
}

// ── Animation ─────────────────────────────────────────────────────────────────

/// What event triggers an animation.
#[derive(Debug, Clone, PartialEq)]
pub enum AnimTrigger {
    OnFormLoad,
    OnShow,
    OnHide,
    OnClick,
    OnHover,
    OnFocus,
    Programmatic,    // invoked by name via COBOL PERFORM or code
    OnTimer(String), // a specific Timer control ID fires it
}

impl AnimTrigger {
    pub fn as_str(&self) -> &str {
        match self {
            AnimTrigger::OnFormLoad => "OnFormLoad",
            AnimTrigger::OnShow => "OnShow",
            AnimTrigger::OnHide => "OnHide",
            AnimTrigger::OnClick => "OnClick",
            AnimTrigger::OnHover => "OnHover",
            AnimTrigger::OnFocus => "OnFocus",
            AnimTrigger::Programmatic => "Programmatic",
            AnimTrigger::OnTimer(_) => "OnTimer",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "OnFormLoad" => AnimTrigger::OnFormLoad,
            "OnShow" => AnimTrigger::OnShow,
            "OnHide" => AnimTrigger::OnHide,
            "OnClick" => AnimTrigger::OnClick,
            "OnHover" => AnimTrigger::OnHover,
            "OnFocus" => AnimTrigger::OnFocus,
            "Programmatic" => AnimTrigger::Programmatic,
            _ => AnimTrigger::OnFormLoad,
        }
    }
    pub const ALL: &'static [&'static str] = &[
        "OnFormLoad",
        "OnShow",
        "OnHide",
        "OnClick",
        "OnHover",
        "OnFocus",
        "Programmatic",
        "OnTimer",
    ];
}

/// The animation motion/effect kind.
#[derive(Debug, Clone, PartialEq)]
pub enum AnimKind {
    None,
    FlyFromLeft,
    FlyFromRight,
    FlyFromTop,
    FlyFromBottom,
    FlyFromTopLeft,
    FlyFromTopRight,
    FlyFromBottomLeft,
    FlyFromBottomRight,
    FadeIn,
    FadeOut,
    ZoomIn,
    ZoomOut,
    Bounce,
    Shake,
    Pulse,
    Spin,
    Flip,
    Slide { dx: i32, dy: i32 },
    Custom(String), // name of a keyframe set defined in project
}

impl AnimKind {
    pub fn as_str(&self) -> &str {
        match self {
            AnimKind::None => "None",
            AnimKind::FlyFromLeft => "FlyFromLeft",
            AnimKind::FlyFromRight => "FlyFromRight",
            AnimKind::FlyFromTop => "FlyFromTop",
            AnimKind::FlyFromBottom => "FlyFromBottom",
            AnimKind::FlyFromTopLeft => "FlyFromTopLeft",
            AnimKind::FlyFromTopRight => "FlyFromTopRight",
            AnimKind::FlyFromBottomLeft => "FlyFromBottomLeft",
            AnimKind::FlyFromBottomRight => "FlyFromBottomRight",
            AnimKind::FadeIn => "FadeIn",
            AnimKind::FadeOut => "FadeOut",
            AnimKind::ZoomIn => "ZoomIn",
            AnimKind::ZoomOut => "ZoomOut",
            AnimKind::Bounce => "Bounce",
            AnimKind::Shake => "Shake",
            AnimKind::Pulse => "Pulse",
            AnimKind::Spin => "Spin",
            AnimKind::Flip => "Flip",
            AnimKind::Slide { .. } => "Slide",
            AnimKind::Custom(n) => n.as_str(),
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "None" => AnimKind::None,
            "FlyFromLeft" => AnimKind::FlyFromLeft,
            "FlyFromRight" => AnimKind::FlyFromRight,
            "FlyFromTop" => AnimKind::FlyFromTop,
            "FlyFromBottom" => AnimKind::FlyFromBottom,
            "FlyFromTopLeft" => AnimKind::FlyFromTopLeft,
            "FlyFromTopRight" => AnimKind::FlyFromTopRight,
            "FlyFromBottomLeft" => AnimKind::FlyFromBottomLeft,
            "FlyFromBottomRight" => AnimKind::FlyFromBottomRight,
            "FadeIn" => AnimKind::FadeIn,
            "FadeOut" => AnimKind::FadeOut,
            "ZoomIn" => AnimKind::ZoomIn,
            "ZoomOut" => AnimKind::ZoomOut,
            "Bounce" => AnimKind::Bounce,
            "Shake" => AnimKind::Shake,
            "Pulse" => AnimKind::Pulse,
            "Spin" => AnimKind::Spin,
            "Flip" => AnimKind::Flip,
            _ => AnimKind::None,
        }
    }
    pub const ALL: &'static [&'static str] = &[
        "None",
        "FlyFromLeft",
        "FlyFromRight",
        "FlyFromTop",
        "FlyFromBottom",
        "FlyFromTopLeft",
        "FlyFromTopRight",
        "FlyFromBottomLeft",
        "FlyFromBottomRight",
        "FadeIn",
        "FadeOut",
        "ZoomIn",
        "ZoomOut",
        "Bounce",
        "Shake",
        "Pulse",
        "Spin",
        "Flip",
    ];
}

/// Easing function for animations.
#[derive(Debug, Clone, PartialEq)]
pub enum EasingKind {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Bounce,
    Elastic,
    Back,
    Spring,
}

impl EasingKind {
    pub fn as_str(&self) -> &str {
        match self {
            EasingKind::Linear => "Linear",
            EasingKind::EaseIn => "EaseIn",
            EasingKind::EaseOut => "EaseOut",
            EasingKind::EaseInOut => "EaseInOut",
            EasingKind::Bounce => "Bounce",
            EasingKind::Elastic => "Elastic",
            EasingKind::Back => "Back",
            EasingKind::Spring => "Spring",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "Linear" => EasingKind::Linear,
            "EaseIn" => EasingKind::EaseIn,
            "EaseOut" => EasingKind::EaseOut,
            "EaseInOut" => EasingKind::EaseInOut,
            "Bounce" => EasingKind::Bounce,
            "Elastic" => EasingKind::Elastic,
            "Back" => EasingKind::Back,
            "Spring" => EasingKind::Spring,
            _ => EasingKind::EaseOut,
        }
    }
    pub const ALL: &'static [&'static str] = &[
        "Linear",
        "EaseIn",
        "EaseOut",
        "EaseInOut",
        "Bounce",
        "Elastic",
        "Back",
        "Spring",
    ];
    /// Evaluate easing at t ∈ [0,1].
    pub fn apply(&self, t: f32) -> f32 {
        match self {
            EasingKind::Linear => t,
            EasingKind::EaseIn => t * t,
            EasingKind::EaseOut => t * (2.0 - t),
            EasingKind::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    -1.0 + (4.0 - 2.0 * t) * t
                }
            }
            EasingKind::Bounce => {
                let t = 1.0 - t;
                let r = if t < 1.0 / 2.75 {
                    7.5625 * t * t
                } else if t < 2.0 / 2.75 {
                    let t = t - 1.5 / 2.75;
                    7.5625 * t * t + 0.75
                } else if t < 2.5 / 2.75 {
                    let t = t - 2.25 / 2.75;
                    7.5625 * t * t + 0.9375
                } else {
                    let t = t - 2.625 / 2.75;
                    7.5625 * t * t + 0.984375
                };
                1.0 - r
            }
            EasingKind::Elastic => {
                if t == 0.0 || t == 1.0 {
                    t
                } else {
                    2.0_f32.powf(-10.0 * t) * ((t - 0.075) * std::f32::consts::TAU / 0.3).sin()
                        + 1.0
                }
            }
            EasingKind::Back => {
                let c = 1.70158;
                t * t * ((c + 1.0) * t - c)
            }
            EasingKind::Spring => {
                // damped spring approximation
                (1.0 - (-6.0 * t).exp() * (8.0 * t).cos()).clamp(0.0, 1.0)
            }
        }
    }
}

/// How many times an animation repeats.
#[derive(Debug, Clone, PartialEq)]
pub enum AnimRepeat {
    Once,
    Loop,
    PingPong,
    Count(u32),
}

impl AnimRepeat {
    pub fn as_str(&self) -> &str {
        match self {
            AnimRepeat::Once => "Once",
            AnimRepeat::Loop => "Loop",
            AnimRepeat::PingPong => "PingPong",
            AnimRepeat::Count(_) => "Count",
        }
    }
    pub const ALL: &'static [&'static str] = &["Once", "Loop", "PingPong", "Count"];
}

/// A single animation definition attached to a control or form.
#[derive(Debug, Clone)]
pub struct AnimationDef {
    /// Unique name for this animation (used by COBOL PERFORM to trigger it).
    pub name: String,
    pub trigger: AnimTrigger,
    pub kind: AnimKind,
    pub duration_ms: u64,
    pub delay_ms: u64,
    pub easing: EasingKind,
    pub repeat: AnimRepeat,
    /// Milliseconds to wait between one pass and the next when the animation
    /// repeats (Loop, PingPong, Count). The control rests where the pass ended
    /// for this long. `0` = start the next pass at once.
    pub repeat_delay_ms: u64,
    /// When kind=Slide, the pixel offset from which the control enters.
    pub slide_dx: i32,
    pub slide_dy: i32,
    /// What this animation is for, written for an AI agent ("Definition for AI").
    pub definition: String,
}

/// The default name for the next animation added to a control that already has
/// `existing`: `anim1`, `anim2`, and so on.
///
/// A new animation used to arrive with no name at all unless the developer
/// typed one, and an animation's name is how COBOL triggers it — so an unnamed
/// one is unreachable (operator, 2026-09-03: "Set a default unique name (anim1,
/// anim2 etc) for each animation created by the user").
///
/// Numbered from the HIGHEST `animN` already present, not from the count. With
/// `anim1`, `anim2`, `anim3` and the middle one deleted, counting would offer
/// `anim3` — the name of the one still there — and `add_animation` replaces by
/// name, so the developer would have silently overwritten it instead of adding.
/// Any other name the developer chose is ignored by the scan; it neither
/// reserves a number nor blocks one.
pub fn next_animation_name(existing: &[AnimationDef]) -> String {
    let highest = existing
        .iter()
        .filter_map(|a| {
            let rest = a.name.strip_prefix("anim").or_else(|| a.name.strip_prefix("Anim"))?;
            (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
                .then(|| rest.parse::<u32>().ok())
                .flatten()
        })
        .max()
        .unwrap_or(0);
    format!("anim{}", highest.saturating_add(1))
}

impl AnimationDef {
    pub fn new(name: impl Into<String>) -> Self {

        Self {
            name: name.into(),
            trigger: AnimTrigger::OnFormLoad,
            kind: AnimKind::FlyFromLeft,
            duration_ms: 400,
            delay_ms: 0,
            easing: EasingKind::EaseOut,
            repeat: AnimRepeat::Once,
            repeat_delay_ms: 0,
            slide_dx: 0,
            slide_dy: 0,
            definition: String::new(),
        }
    }
}

// ── EventBinding ──────────────────────────────────────────────────────────────

/// Maps a UI event to a COBOL nested-program handler.
///
/// `paragraph` is auto-derived via `derive_paragraph_name()` as `"CTRL-ID--EVENT-NAME"`.
///
/// `code` holds the **complete editable handler body** — from `ENVIRONMENT
/// DIVISION` through the `PROCEDURE DIVISION` and its statements. The code
/// generator only wraps it with the `IDENTIFICATION DIVISION` / `PROGRAM-ID`
/// header and the closing `GOBACK` / `END PROGRAM`. When `code` is empty the
/// handler is considered unwritten and the editor opens it with a fresh
/// [`event_handler_template`].
#[derive(Debug, Clone, PartialEq)]
pub struct EventBinding {
    pub event: String,
    /// The handler's nested-program name (`CONTROL-ID--EVENTNAME`), auto-derived.
    /// One nested COBOL program per event (PowerCOBOL 3 paradigm). The field —
    /// and its `.cfrm` XML attribute — keep the historical name "paragraph"
    /// for file-format compatibility only.
    pub paragraph: String,
    /// CDATA body — the full handler source (`ENVIRONMENT DIVISION` …
    /// `PROCEDURE DIVISION` + statements). Empty means "no handler yet".
    pub code: String,
}

impl EventBinding {
    /// Create a new binding with an empty code body.
    pub fn new(event: impl Into<String>, paragraph: impl Into<String>) -> Self {
        Self {
            event: event.into(),
            paragraph: paragraph.into(),
            code: String::new(),
        }
    }

    /// Create a binding and derive the paragraph name automatically from
    /// the control ID and event name: `"BTN-OK--CLICK"`.
    pub fn for_control(control_id: &str, event: impl Into<String>) -> Self {
        let ev = event.into();
        let para = derive_paragraph_name(control_id, &ev);
        Self {
            event: ev,
            paragraph: para,
            code: String::new(),
        }
    }

    /// True if the user has written any code in this handler.
    pub fn has_code(&self) -> bool {
        !self.code.trim().is_empty()
    }

    /// Count non-blank lines in the code body (for UI display: "3 lines").
    pub fn code_line_count(&self) -> usize {
        self.code.lines().filter(|l| !l.trim().is_empty()).count()
    }
}

/// The text a boolean reads back as in COBOL.
///
/// One spelling, everywhere. Before this, a boolean property's text depended on
/// which code path last wrote it: `Checked` came back as the word `false` while
/// `Visible` came back as the digit `0`, and the same `.cfrm` could hold either
/// form because a runtime write turns a `PropValue::Bool` into a
/// `PropValue::String`. A developer cannot write one correct comparison against
/// a value with four possible spellings (operator, 2026-08-21).
pub const TRUE_TEXT: &str = "true";
pub const FALSE_TEXT: &str = "false";

/// `true`/`false` as RustCOBOL spells them.
pub fn bool_text(v: bool) -> &'static str {
    if v {
        TRUE_TEXT
    } else {
        FALSE_TEXT
    }
}

/// Read `s` as a boolean, accepting every form RustCOBOL takes on input:
/// `TRUE`/`FALSE` in any case, and `1`/`0`. Anything else is not a boolean and
/// gets `None` — this is deliberately narrow, because a value that merely
/// *fails* to parse as a number is not thereby `false`.
pub fn parse_bool_text(s: &str) -> Option<bool> {
    let s = s.trim();
    if s.eq_ignore_ascii_case(TRUE_TEXT) || s == "1" {
        Some(true)
    } else if s.eq_ignore_ascii_case(FALSE_TEXT) || s == "0" {
        Some(false)
    } else {
        None
    }
}

/// Is `s` written as a boolean **word** (`TRUE`/`FALSE`, any case)?
///
/// Narrower than [`parse_bool_text`] on purpose: a bare `1` or `0` is an
/// ordinary COBOL number and must keep comparing as one. Only the words mark a
/// value as intended-as-a-boolean, which is what lets a comparison switch to
/// boolean rules without disturbing arithmetic.
pub fn is_bool_word(s: &str) -> bool {
    let s = s.trim();
    s.eq_ignore_ascii_case(TRUE_TEXT) || s.eq_ignore_ascii_case(FALSE_TEXT)
}

/// Does `type_name` carry `prop` as a boolean?
///
/// Answered from [`Control::new`]'s own seed rather than a hand-kept list, so a
/// control that gains a boolean property is covered the day it is added.
/// `Visible` and `Enabled` are named explicitly because they live on the
/// `Control` struct rather than the property map.
/// The property that carries a toggle control's on/off state.
///
/// A RadioButton is **`Selected`**; a CheckBox and a Switch are **`Checked`**
/// (operator, 2026-08-31: "Checked belongs to the CheckBox control"). One
/// answer, so the designer's property grid, the painter, the render engine,
/// data binding and the runtime cannot drift over which name a radio answers to.
pub fn selection_property(control_type: &ControlType) -> &'static str {
    match control_type {
        ControlType::RadioButton => SELECTED_PROP,
        _ => CHECKED_PROP,
    }
}

/// Which group a RadioButton belongs to.
///
/// Its `GroupName` when it has one — radios sharing a name are mutually
/// exclusive, whatever they sit in. With no name they group by what CONTAINS
/// them, so three radios dropped straight onto a form behave as one group
/// without the developer having to name it, and three inside a GroupBox make
/// their own.
pub fn radio_group_key(ctrl: &Control) -> String {
    let name = ctrl
        .get_prop("GroupName")
        .map(|v| v.as_str().trim().to_owned())
        .unwrap_or_default();
    if name.is_empty() {
        format!("\u{0}parent:{}", ctrl.parent.clone().unwrap_or_default())
    } else {
        format!("name:{name}")
    }
}

/// A RadioButton's state property, since 2026-08-31.
pub const SELECTED_PROP: &str = "Selected";
/// A CheckBox's / Switch's state property — and a RadioButton's *legacy* one.
pub const CHECKED_PROP: &str = "Checked";

/// Read a toggle control's state, accepting the legacy spelling.
///
/// Every `.cfrm` written before the rename stores `Checked` on its radios, and
/// a form the developer has not re-saved must keep working exactly as it did —
/// so a radio answers to `Selected` first and falls back to `Checked`. The
/// reverse fallback is deliberate too: a handler that writes `Checked` on a
/// radio (every existing one does) still lights it up.
pub fn toggle_state_of(ctrl: &Control) -> bool {
    let primary = selection_property(&ctrl.control_type);
    if let Some(v) = ctrl.get_prop(primary) {
        return v.as_bool();
    }
    // The other spelling, for a form or a handler written before the rename.
    let legacy = if primary == SELECTED_PROP {
        CHECKED_PROP
    } else {
        SELECTED_PROP
    };
    ctrl.get_prop(legacy).map(|v| v.as_bool()).unwrap_or(false)
}

/// Is `prop` a spelling of this control's state property? (Either name, so a
/// legacy `Checked` write to a radio is recognised as the state write it is.)
pub fn is_toggle_state_property(control_type: &ControlType, prop: &str) -> bool {
    matches!(
        control_type,
        ControlType::CheckBox | ControlType::RadioButton | ControlType::Switch
    ) && (prop.eq_ignore_ascii_case(SELECTED_PROP) || prop.eq_ignore_ascii_case(CHECKED_PROP))
}

pub fn is_boolean_property(type_name: &str, prop: &str) -> bool {
    // Boolean on every control that has them, whatever the type — so they do
    // not depend on the object having been registered under its real class.
    // `Visible` and `Enabled` live on the `Control` struct rather than the
    // property map; `Busy` is written by the runtime and never seeded at all,
    // so a lookup in `Control::new` would miss it and the async flag would read
    // back as `0` on one path and `false` on another.
    for universal in ["Visible", "Enabled", "Busy"] {
        if prop.eq_ignore_ascii_case(universal) {
            return true;
        }
    }
    let ct = ControlType::from_str(type_name);
    // A toggle answers to BOTH spellings (see `toggle_state_of`), and the
    // legacy one is just as boolean as the canonical one — otherwise a handler
    // that writes `Checked` on a radio stops being canonicalised to true/false.
    if is_toggle_state_property(&ct, prop) {
        return true;
    }
    Control::new("_", ct, 0, 0)
        .properties
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case(prop) && matches!(v, PropValue::Bool(_)))
}

/// The text a property should read back as in COBOL: booleans canonicalised,
/// everything else exactly as stored.
///
/// A boolean whose stored text is not recognisable as one (a developer wrote
/// something else into it) is passed through untouched rather than guessed at —
/// reporting `false` for a value nobody can interpret would invent an answer.
pub fn property_runtime_text(type_name: &str, key: &str, stored: &str) -> String {
    if is_boolean_property(type_name, key) {
        if let Some(b) = parse_bool_text(stored) {
            return bool_text(b).to_owned();
        }
    }
    // Spec 096 R12 — the three perspective properties stay inside their range
    // whoever writes them. Every COBOL write goes through here, in all three
    // hosts, so a `MOVE 200 TO CHART-1::RotateX` is stored — and read back — as 60.
    if ControlType::from_str(type_name).has_perspective() {
        if let Some(n) = clamp_perspective_value(key, stored) {
            return n.to_string();
        }
    }
    stored.to_owned()
}

/// The canonical property names a control of `type_name` exposes — exactly the
/// keys [`Control::new`] populates, so the editor's IntelliSense always reflects
/// what the runtime can `SET`/`GET` with no separate catalogue to drift.
/// `type_name` is the `ControlType` debug name (e.g. `"Button"`, `"ListBox"`).
pub fn property_names_for(type_name: &str) -> Vec<String> {
    let ct = ControlType::from_str(type_name);
    let mut names: Vec<String> = Control::new("_", ct, 0, 0)
        .properties
        .keys()
        .cloned()
        .collect();
    // Field-backed properties: stored on the `Control` struct (not the property
    // map) but still settable/gettable by name via `set_property`.
    for f in [
        "Name", "Visible", "Enabled", "X", "Y", "Width", "Height", "TabOrder", "Parent", "Tab",
    ] {
        names.push(f.to_string());
    }
    // Spec 110: a TextBox's caption properties are absent until set (absent =
    // inherited), so `Control::new` does not seed them; they are still named.
    if ControlType::from_str(type_name) == ControlType::TextBox {
        names.extend(crate::caption::PROPERTY_NAMES.iter().map(|n| n.to_string()));
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// Properties a control does **not** carry at design time but does at run time.
///
/// [`property_names_for`] is built from `Control::new`, which seeds what the
/// designer can set and the `.cfrm` stores. An async answer is neither: the
/// runtime writes it onto the live control when it arrives, so it has no
/// default, never appears in the property pane and is never saved.
///
/// It is still a property a handler reads — the *only* way to read one, in
/// fact. `Geocode`, `Directions`, `PlacesSearch`, every `RestClient` verb and
/// `WebSearch::Search` all return an empty string immediately and deliver
/// through `ResponseBody` on `onComplete`. A validator that knows only the seed
/// map therefore rejects the one correct way to write those handlers, which is
/// what it did until this existed.
///
/// Names are compared case-insensitively by the callers, as everywhere else in
/// RustCOBOL.
pub fn runtime_property_names_for(type_name: &str) -> &'static [&'static str] {
    // The uniform async lifecycle (spec 032): the answer, the HTTP status, the
    // in-flight flag, the failure text. `Busy` is seeded at design time for
    // RestClient and WebSearch but not for Maps, and listing it twice is
    // harmless — the callers union the two lists.
    const ASYNC: &[&str] = &["ResponseBody", "StatusCode", "Busy", "LastError"];
    const MAPS: &[&str] = &[
        "ResponseBody",
        "StatusCode",
        "Busy",
        "LastError",
        // What the pointer is over and what the info window has open. Written
        // by the renderer, read by handlers bound to onMarkerClick /
        // onMarkerHover / onRegionClick / onRegionHover.
        "SelectedMarkerId",
        "SelectedRegionId",
        "HoveredMarkerId",
        "HoveredRegionId",
    ];
    // 055 — which button was pressed, written by the host BEFORE `onButtonClick`
    // fires so a handler reading `SNACK-1::LastButtonId` already sees this press.
    // Runtime-only: there is no design-time default, because until a button is
    // clicked there is no answer.
    //
    // Listing it here is what keeps the handler lint from calling a correct
    // reference a hallucination.
    const SNACKBAR: &[&str] = &["LastButtonId", "LastButtonIndex"];
    // Which toolbar button was pressed, written before `onButtonClick` fires.
    // `TOOLBAR-1::LastButton` is the line the Developer's Guide prints, and the
    // handler lint rejected it as a property the control does not have
    // (operator, 2026-09-01) for exactly one reason: this list was empty.
    const TOOLBAR: &[&str] = &["LastButton"];
    // What a drop delivered: what landed, what was turned away, what is staged
    // awaiting a commit, and the human-readable summary of the staged set.
    const FILE_DROP_ZONE: &[&str] = &[
        "DroppedFiles",
        "RejectedFiles",
        "StagedFiles",
        "CommitSummary",
    ];
    // An `Ask`'s answer: written when the reply arrives, just before
    // `onResponse` (or `onError`) fires — the only place a handler reads it.
    //
    // Spec 072 — what the last Ask cost (summed over its tool rounds), and,
    // during `onToolCall`, the call the program is asked to answer.
    const AGENT: &[&str] = &[
        "LastReply",
        "Result",
        "LastError",
        "Busy",
        // `StreamReply` — the reply so far, and what is new, before each
        // `onPartialReply`.
        "PartialReply",
        "ReplyPiece",
        "LastInputTokens",
        "LastOutputTokens",
        "LastToolCallCount",
        // Why the last answer stopped, and whether it had to be continued.
        "StopReason",
        "Truncated",
        "ContinuationCount",
        "ToolCallId",
        "ToolName",
        "ToolArguments",
        // `onToolUse` — which kind of runtime-answered tool is in use.
        "ToolKind",
        // Spec 075 — the outcome of the last `RegisterFile`.
        "RegisterResult",
        "RegisterMessage",
        "RegisteredName",
        "RegisterFileBytes",
        "RegisterLimitBytes",
    ];
    // Spec 068 — what a KnowledgeBase reports: the state of the operation in
    // hand, how search was scored, the last update's counts, and the results.
    const KNOWLEDGE_BASE: &[&str] = &[
        "Busy",
        "LastError",
        "SearchMode",
        "SearchModeReason",
        "ProgressDocument",
        "ProgressCurrent",
        "ProgressTotal",
        // Passage by passage while a document is embedded, and how many an
        // update stored (1.70.297) — listed, or the handler lint rejects a
        // correct `KB-1::PassageCount` and the KB never prints them.
        "ProgressPassage",
        "ProgressPassages",
        "PassageCount",
        "AddedCount",
        "UpdatedCount",
        "RemovedCount",
        "SkippedCount",
        "SkippedDocuments",
        "ResultCount",
        "CollectionCount",
        "DocumentCount",
    ];
    // Spec 066 — the rows a program added (JSON, see `menu::runtime`), and the
    // row the user last clicked.
    const SIDE_MENU: &[&str] = &[crate::menu::runtime::RUNTIME_ROWS_PROP, "SelectedItemId"];
    // The item a click or an accelerator chose, written before `onMenuClick`.
    const MENU_BAR: &[&str] = &["SelectedItemId"];
    // Spec 032 — an asynchronous statement's count, and the failure text.
    const SQL: &[&str] = &["ResultCount", "LastError", "StatusCode"];
    // `AllowCellEditing` — the cell an edit changed, written before
    // `onCellEdited` (row and column numbered from 1).
    // …and the cell a click landed on, written before `onCellClick` /
    // `onCellDoubleClick`.
    // Spec 094 — what a write-back left: `CommitStatus` (the source's code, `00`
    // when it was written), `LastError` (its message) and, for the renderer's
    // marker, the cells still pending (`_PendingCells`, row,column pairs from 1).
    // Spec 095 — `_RowOrigins`: what each line of `Rows` was loaded as (a table occurrence, or
    // the key cells), empty for a row added since; `_KeyColumns`: the grid columns
    // that are the source's key, which the renderer keeps read-only on a loaded row;
    // `SavedRows`: how many source rows the last save wrote (raised with
    // `onSaved`); `_FailedCells`: the cell a failed save could not write, for the
    // renderer's red mark (same `row,column` pairs as `_PendingCells`);
    // `_ColumnItems`: the items of each Dropdown column the runtime reads (a COBOL
    // table or an indexed file), one `column id TAB value TAB text` per line.
    const DATA_GRID: &[&str] = &[
        "EditedRow",
        "EditedColumn",
        "EditedValue",
        "PreviousValue",
        "ClickedRow",
        "ClickedColumn",
        "CommitStatus",
        "LastError",
        "_PendingCells",
        "_RowOrigins",
        "_KeyColumns",
        "SavedRows",
        "_FailedCells",
        "_ColumnItems",
    ];
    // `AllowEdit` — a renamed node's old label, written before `onNodeRenamed`
    // (the new one is the node payload's `CONTROL-NODE`).
    const TREE_VIEW: &[&str] = &["PreviousNodeText"];
    // Spec 024 R17–R19 — a repeating group bound to a COBOL table: how the last edit of a card's
    // member ended (`00` written, `91` read-only binding, `92` the value does not fit its field),
    // why, and the edits waiting for repair (one `card TAB member TAB property TAB value` per line).
    const GROUP_BOX: &[&str] = &["CommitStatus", "LastError", "PendingEdits"];
    // Spec 117 §11.2 — what a running Viewer reports about the insight it shows: the version
    // after `@Live` was resolved and the current cross-filter, per view (the unprefixed names are
    // view 1's), the sheets of the last print or PDF, and what `onInsightVisualClick` and
    // `onInsightAsked` were for.
    const VIEWER: &[&str] = &[
        "InsightVersion",
        "InsightSelection",
        "View1InsightVersion",
        "View1InsightSelection",
        "View2InsightVersion",
        "View2InsightSelection",
        "PrintedSheets",
        "ClickedVisual",
        "ClickedField",
        "ClickedValue",
        "AskedQuestion",
        "AskedAnswer",
    ];
    match ControlType::from_str(type_name) {
        ControlType::MenuBar => MENU_BAR,
        ControlType::SideMenu => SIDE_MENU,
        ControlType::Maps => MAPS,
        ControlType::AgentObject => AGENT,
        ControlType::SqlDatabase => SQL,
        ControlType::DataGrid => DATA_GRID,
        ControlType::TreeView => TREE_VIEW,
        ControlType::GroupBox => GROUP_BOX,
        ControlType::Viewer => VIEWER,
        ControlType::KnowledgeBase => KNOWLEDGE_BASE,
        ControlType::RestClient | ControlType::WebSearch => ASYNC,
        // Spec 078: each AWS control's answers, from the catalogue.
        t @ crate::aws_pattern!() => crate::aws_catalog::get(&t).map_or(&[], |c| c.runtime),
        ControlType::Snackbar => SNACKBAR,
        ControlType::ToolBar => TOOLBAR,
        ControlType::FileDropZone => FILE_DROP_ZONE,
        // The legend entries a click (or a program) has marked: the chart shows only those (`LegendInteractive`).
        ControlType::BarChart | ControlType::LineChart | ControlType::AreaChart | ControlType::PieChart | ControlType::DonutChart | ControlType::RadarChart => &["MarkedSeries"],
        // WASM-006 R6 — a handler sets `Cancel` during `onClick` or `onBeforeNavigate` to stop the
        // navigation; reset to false before each click.
        ControlType::Hyperlink => &["Cancel"],
        // WASM-009 — who is signed in, written by the player; never a token (R6).
        ControlType::Authentication => crate::authentication::RUNTIME_PROPS,
        ControlType::Canvas3D => crate::graphics_controls::CANVAS3D_RUNTIME_PROPS,
        _ => &[],
    }
}

/// The LINKAGE-SECTION data items and the matching `PROCEDURE DIVISION USING`
/// names for one event — i.e. the data the runtime delivers to the handler.
///
/// Returns `(linkage_items, using_names)`:
/// * `linkage_items` — COBOL `01/05` declarations placed in the LINKAGE SECTION
///   (each line already indented), or empty when the event carries no data.
/// * `using_names`    — the operands for `PROCEDURE DIVISION USING …`.
///
/// Most events carry no data, so the default is empty. This is the single
/// extension point: an event that delivers, say, the clicked node index would
/// return
///
/// ```text
/// ("       01 COBOL-EVENT-DATA.\n            05 COBOL-ARRAY-INDEX PIC S9(9) COMP-5.\n",
///  vec!["COBOL-ARRAY-INDEX".into()])
/// ```
///
/// which the template renders as a LINKAGE SECTION block plus
/// `PROCEDURE DIVISION USING COBOL-ARRAY-INDEX.`
pub fn event_linkage(event: &str) -> (String, Vec<String>) {
    // Spec 106 — a DataGrid's Button column hands over the row it was clicked on, as
    // `DATAGRID-ROW-CONTENT`. The group's shape is the grid's columns, which change, so
    // the handler names it with one line and codegen writes the group there from the
    // grid's current columns on every generation (`row_content`): the developer's handler
    // never holds a description that can go stale.
    if event.trim() == crate::row_content::EVENT {
        return (
            format!("       {}\n", crate::row_content::COPY_LINE),
            vec![crate::row_content::GROUP.to_string()],
        );
    }
    // A TreeView's node events hand the handler the NODE they fired on.
    // Without it, `onNodeCheck`, `onNodeCollapse` and `onNodeExpand` could not
    // say which node had moved — they write no `SelectedNode`, and nothing else
    // carried the answer (operator, 2026-08-22: "how am I supposed to know
    // which node was clicked?").
    //
    // A GROUP, so one USING operand carries all four parts and a handler that
    // only wants the text still reads `CONTROL-NODE` on its own.
    //
    // `CONTROL-NODE-CHECKED` is `0` on a tree with no boxes — the honest answer
    // to "is it ticked" for a node that cannot be.
    // `onNodeDrop` hands over TWO nodes: the one dragged, in the four names
    // every node event uses, and the one it was dropped ON — index 0 and no
    // text when it was dropped on the tree's empty space.
    if event.trim() == "onNodeDrop" {
        let items = "       01 CONTROL-NODE-DATA.\n\
             \x20          05 CONTROL-NODE                 PIC X(256).\n\
             \x20          05 CONTROL-NODE-INDEX           PIC S9(4) COMP-5.\n\
             \x20          05 CONTROL-NODE-LEVEL           PIC S9(4) COMP-5.\n\
             \x20          05 CONTROL-NODE-CHECKED         PIC 9.\n\
             \x20          05 CONTROL-TARGET-INDEX         PIC S9(4) COMP-5.\n\
             \x20          05 CONTROL-TARGET-NODE          PIC X(256).\n";
        return (items.to_string(), vec!["CONTROL-NODE-DATA".to_string()]);
    }
    if is_node_event(event) {
        let items = "       01 CONTROL-NODE-DATA.\n\
             \x20          05 CONTROL-NODE                 PIC X(256).\n\
             \x20          05 CONTROL-NODE-INDEX           PIC S9(4) COMP-5.\n\
             \x20          05 CONTROL-NODE-LEVEL           PIC S9(4) COMP-5.\n\
             \x20          05 CONTROL-NODE-CHECKED         PIC 9.\n";
        return (items.to_string(), vec!["CONTROL-NODE-DATA".to_string()]);
    }
    (String::new(), Vec::new())
}

/// Does this event fire ON A NODE, and so carry one?
pub fn is_node_event(event: &str) -> bool {
    matches!(
        event.trim(),
        "onNodeClick"
            | "onNodeSelect"
            | "onNodeDblClick"
            | "onNodeDoubleClick"
            | "onNodeCheck"
            | "onNodeCollapse"
            | "onNodeExpand"
            | "onNodeRenamed"
            | "onNodeDrop"
    )
}

/// Build the first-time handler skeleton shown in the editor (and emitted as the
/// stub for an unwritten handler). It spans `ENVIRONMENT DIVISION` through
/// `PROCEDURE DIVISION` — the part the developer owns — with the event's data
/// (if any) declared in the LINKAGE SECTION and bound via `USING`.
pub fn event_handler_template(event: &str) -> String {
    build_event_handler_template(event, None)
}

/// Like [`event_handler_template`] but for a control that belongs to a repeating
/// group (control array). The handler additionally receives the **1-based array
/// index** of the item that fired (`CONTROL-ARRAY-INDEX`), so it can address that
/// item's controls as `Name(CONTROL-ARRAY-INDEX)::Property`.
pub fn event_handler_template_indexed(event: &str, control_id: &str) -> String {
    build_event_handler_template(event, Some(control_id))
}

fn build_event_handler_template(event: &str, array_control: Option<&str>) -> String {
    let (linkage_items, using) = event_linkage(event);

    let mut using_names: Vec<String> = Vec::new();
    if array_control.is_some() {
        using_names.push("CONTROL-ARRAY-INDEX".to_string());
    }
    using_names.extend(using.iter().cloned());
    let using_clause = if using_names.is_empty() {
        String::new()
    } else {
        format!(" USING {}", using_names.join(" "))
    };

    let mut t = String::new();
    t.push_str("       ENVIRONMENT DIVISION.\n");
    t.push_str("       DATA DIVISION.\n");
    t.push_str("       WORKING-STORAGE SECTION.\n");
    t.push_str("       LINKAGE SECTION.\n");
    if array_control.is_some() {
        t.push_str("       01 CONTROL-ARRAY-INDEX              PIC S9(4) COMP-5.\n");
    }
    let items = linkage_items.trim_end();
    if !items.is_empty() {
        for line in items.lines() {
            t.push_str(line);
            t.push('\n');
        }
    }
    t.push('\n');
    t.push_str(&format!("       PROCEDURE DIVISION{using_clause}.\n"));
    if let Some(control_id) = array_control {
        t.push_str(
            "      *>    This control belongs to a repeating group (array). \
             CONTROL-ARRAY-INDEX\n",
        );
        t.push_str(
            "      *>    is the 1-based index of the item that fired — address that item's\n",
        );
        t.push_str("      *>    controls as Name(CONTROL-ARRAY-INDEX)::Property, e.g.\n");
        t.push_str(&format!(
            "      *>    DISPLAY {control_id}(CONTROL-ARRAY-INDEX)::BackgroundColor\n"
        ));
    }
    t.push_str("           CONTINUE.\n");
    t
}

/// Derive the nested-program name for an event handler.
/// e.g. control_id="BTN-OK", event="Click"  →  "BTN-OK--CLICK"
pub fn derive_paragraph_name(control_id: &str, event: &str) -> String {
    // The result becomes a COBOL **word** — a nested `PROGRAM-ID` and the
    // `CALL "…"` that reaches it — so it may hold only letters, digits and
    // hyphens. Control ids are validated (`is_valid_control_id`), but this
    // function is also called with the FORM NAME for form-level events
    // (onLoad/onClose/onDeactivate/onDestroy), and a form name is not
    // validated anywhere. A form called `MAIN'FORM` produced the handler name
    // `MAIN'FORM--ONLOAD`, which is not a COBOL word in either place it is
    // emitted.
    //
    // Sanitizing here rather than validating at entry is deliberate: a name
    // that is *already* a COBOL word is returned unchanged, so every existing
    // `.cfrm` keeps the exact `EventBinding.paragraph` it has on disk. Only
    // names that could never have worked change.
    format!(
        "{}--{}",
        cobol_word_part(control_id),
        cobol_word_part(event)
    )
}

/// Fold one piece of a derived name into COBOL word characters.
///
/// Letters and digits are kept and upper-cased; anything else becomes a hyphen,
/// with runs collapsed and the ends trimmed, since a COBOL word may not begin
/// or end with one.
pub(crate) fn cobol_word_part(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// A control id valid as a COBOL paragraph-name prefix / member-access root:
/// starts with a letter, then letters / digits / hyphens.
///
/// `me` and `super` are reserved (any case): both are object receivers in
/// RustCOBOL member access (spec 037 D4 / spec 049 R28-R30), so a control
/// under either name could never be addressed.
pub fn is_valid_control_id(id: &str) -> bool {
    if id.eq_ignore_ascii_case("me") || id.eq_ignore_ascii_case("super") {
        return false;
    }
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn is_id_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Every control id `code` addresses as `receiver::member`, uppercased and
/// deduplicated. The `::` is what makes a name a control reference — a bare
/// word could be any COBOL identifier.
pub fn control_refs_in_code(code: &str) -> Vec<String> {
    let bytes = code.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b':' && bytes[i + 1] == b':' {
            let mut start = i;
            while start > 0 && is_id_byte(bytes[start - 1]) {
                start -= 1;
            }
            if start < i {
                let name = code[start..i].to_ascii_uppercase();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

/// Is `word` mentioned in `code` as a whole word (case-insensitive)? Used to
/// tell a procedure that something still calls from one nothing refers to.
fn code_mentions_word(code: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let hay = code.to_ascii_uppercase();
    let needle = word.to_ascii_uppercase();
    let (hay, needle) = (hay.as_bytes(), needle.as_bytes());
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            let before = i == 0 || !is_id_byte(hay[i - 1]);
            let j = i + needle.len();
            let after = j >= hay.len() || !is_id_byte(hay[j]);
            if before && after {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Rewrite control references in handler/procedure COBOL where the control id is
/// a member-access root: `Old::…` or `Old(idx)…`. Case-insensitive on the id;
/// requires a non-identifier byte before it so `Old` inside a longer name is
/// left alone. Bytes outside matches are copied verbatim (UTF-8 safe — matches
/// only ever start on ASCII bytes).
fn rename_control_refs_in_code(code: &mut String, old: &str, new: &str) {
    let old_up = old.to_ascii_uppercase();
    let hay_up = code.to_ascii_uppercase();
    if old_up.is_empty() || !hay_up.contains(&old_up) {
        return;
    }
    let bytes = code.as_bytes();
    let hay = hay_up.as_bytes();
    let needle = old_up.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut i = 0usize;
    let mut last = 0usize;
    while i + needle.len() <= bytes.len() {
        if &hay[i..i + needle.len()] == needle {
            let before_ok = i == 0 || !is_id_byte(bytes[i - 1]);
            let j = i + needle.len();
            let after_ok = (j + 1 < bytes.len() && &hay[j..j + 2] == b"::")
                || (j < bytes.len() && bytes[j] == b'(');
            if before_ok && after_ok {
                out.push_str(&code[last..i]);
                out.push_str(new);
                i = j;
                last = j;
                continue;
            }
        }
        i += 1;
    }
    if last == 0 {
        return;
    }
    out.push_str(&code[last..]);
    *code = out;
}

/// Update every control-id reference inside a data binding (source control,
/// target control / array / members, and each mapping's target).
fn rename_binding_control_refs(binding: &mut DataBindingDef, old: &str, new: &str) {
    let ren = |s: &mut String| {
        if s.eq_ignore_ascii_case(old) {
            *s = new.to_owned();
        }
    };
    match &mut binding.source {
        BindingSourceDescriptor::Sql {
            source_control_id, ..
        }
        | BindingSourceDescriptor::RestApi {
            source_control_id, ..
        }
        | BindingSourceDescriptor::AgentAi {
            source_control_id, ..
        }
        | BindingSourceDescriptor::PartiQl {
            source_control_id, ..
        } => ren(source_control_id),
        _ => {}
    }
    match &mut binding.target {
        BindingTargetDescriptor::DataGrid { control_id }
        | BindingTargetDescriptor::Chart { control_id, .. }
        | BindingTargetDescriptor::ComboBox { control_id }
        | BindingTargetDescriptor::ListBox { control_id }
        | BindingTargetDescriptor::ScalarControl { control_id }
        | BindingTargetDescriptor::MarkerCollection { control_id } => ren(control_id),
        BindingTargetDescriptor::ControlArray {
            array_id,
            member_control_ids,
        } => {
            ren(array_id);
            for m in member_control_ids.iter_mut() {
                ren(m);
            }
        }
    }
    for mapping in &mut binding.mappings {
        match &mut mapping.target {
            BindingTargetPath::GridColumn { control_id, .. }
            | BindingTargetPath::ChartCategory { control_id }
            | BindingTargetPath::ChartValueSeries { control_id, .. }
            | BindingTargetPath::ChartSeriesLabel { control_id, .. }
            | BindingTargetPath::ListDisplayItem { control_id }
            | BindingTargetPath::ListValue { control_id }
            | BindingTargetPath::ScalarValue { control_id }
            | BindingTargetPath::MarkerField { control_id, .. } => ren(control_id),
            BindingTargetPath::ControlProperty {
                array_id,
                control_id,
                ..
            } => {
                ren(array_id);
                ren(control_id);
            }
        }
    }
}

fn is_legacy_groupbox_generated_caption(value: &str) -> bool {
    let value = value.trim();
    let Some(suffix) = value
        .strip_prefix("GroupBox-")
        .or_else(|| value.strip_prefix("Groupbox-"))
        .or_else(|| value.strip_prefix("groupbox-"))
    else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
}

// ── DeletedControlCode ────────────────────────────────────────────────────────

/// Preserves event code from a control that was deleted by the user.
/// Stored in the .cfrm XML under <deleted-controls> so it can be recovered.
/// Never emitted into the generated .cbl.
#[derive(Debug, Clone, PartialEq)]
pub struct DeletedControlCode {
    /// Original control ID (e.g. "BTN-OK").
    pub control_id: String,
    /// ISO 8601 timestamp of when the control was deleted.
    pub deleted_at: String,
    /// All event bindings that had code at the time of deletion.
    pub events: Vec<EventBinding>,
}

// ── Data binding ─────────────────────────────────────────────────────────────

pub const DATA_BINDING_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingMode {
    ReadOnly,
    Writable,
}

impl Default for BindingMode {
    fn default() -> Self {
        Self::ReadOnly
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingSourceKind {
    IndexedFile,
    Sql,
    CobolTable,
    RestApi,
    AgentAi,
    /// Spec 108: a PartiQL query on an `IndexedFile` control of the same form.
    PartiQl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingDataType {
    Text,
    Integer,
    Decimal,
    Boolean,
    Date,
    DateTime,
    Json,
    Unknown,
}

impl Default for BindingDataType {
    fn default() -> Self {
        Self::Unknown
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingField {
    pub name: String,
    pub display_name: String,
    pub data_type: BindingDataType,
    #[serde(default)]
    pub cobol_mask: String,
    #[serde(default = "BindingField::default_edit_control")]
    pub edit_control: String,
    pub nullable: bool,
    pub key: bool,
    pub multiple: bool,
    /// The list of a field shown as a Dropdown (spec 095): kept with the binding,
    /// copied onto the grid's column when the binding is applied.
    #[serde(default)]
    pub dropdown: Option<DataGridDropdown>,
}

impl BindingField {
    pub fn new(name: impl Into<String>, data_type: BindingDataType) -> Self {
        let name = name.into();
        Self {
            display_name: name.clone(),
            name,
            data_type,
            cobol_mask: String::new(),
            edit_control: Self::default_edit_control(),
            nullable: true,
            key: false,
            multiple: false,
            dropdown: None,
        }
    }

    fn default_edit_control() -> String {
        "Textbox".into()
    }

    pub fn key(mut self) -> Self {
        self.key = true;
        self.nullable = false;
        self
    }

    pub fn required(mut self) -> Self {
        self.nullable = false;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BindingUpdateMetadata {
    pub request_schema_name: String,
    pub key_fields: Vec<String>,
    pub approved_target_ids: Vec<String>,
}

impl BindingUpdateMetadata {
    pub fn new(request_schema_name: impl Into<String>, key_fields: Vec<String>) -> Self {
        Self {
            request_schema_name: request_schema_name.into(),
            key_fields,
            approved_target_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingSourceDescriptor {
    IndexedFile {
        definition_path: String,
        record_name: String,
        fields: Vec<BindingField>,
        key_field: Option<String>,
        writable: bool,
    },
    Sql {
        source_control_id: String,
        query_name: String,
        result_set_name: String,
        fields: Vec<BindingField>,
        key_fields: Vec<String>,
        writable: bool,
        /// Spec 094: the SELECT that fills the grid, run on the connection of
        /// `source_control_id`. Its columns are matched to `fields` by name.
        #[serde(default)]
        query: String,
        /// Spec 094: the table an edit updates (`UPDATE <table> SET … WHERE
        /// <key fields> = …`). A plain name — a letter or `_`, then letters,
        /// digits, `_` and `.`.
        #[serde(default)]
        table_name: String,
    },
    CobolTable {
        table_name: String,
        occurs_item: String,
        fields: Vec<BindingField>,
        key_fields: Vec<String>,
        writable: bool,
    },
    RestApi {
        source_control_id: String,
        endpoint_name: String,
        response_data_item: String,
        fields: Vec<BindingField>,
        update: Option<BindingUpdateMetadata>,
    },
    AgentAi {
        source_control_id: String,
        output_name: String,
        fields: Vec<BindingField>,
        update: Option<BindingUpdateMetadata>,
    },
    /// Spec 108: a PartiQL `SELECT` run on the `IndexedFile` control
    /// `source_control_id`. An empty `query` follows the control's own result
    /// set (R34). `parameters` fill the `?` in order: a data item name, or
    /// `CONTROL::Property`. Variants are appended: the descriptor is stored
    /// externally tagged, so earlier forms read as they always did.
    PartiQl {
        #[serde(default)]
        source_control_id: String,
        #[serde(default)]
        query: String,
        #[serde(default)]
        parameters: Vec<String>,
        #[serde(default)]
        fields: Vec<BindingField>,
        #[serde(default)]
        key_fields: Vec<String>,
        #[serde(default)]
        writable: bool,
    },
}

impl BindingSourceDescriptor {
    pub fn kind(&self) -> BindingSourceKind {
        match self {
            BindingSourceDescriptor::IndexedFile { .. } => BindingSourceKind::IndexedFile,
            BindingSourceDescriptor::Sql { .. } => BindingSourceKind::Sql,
            BindingSourceDescriptor::CobolTable { .. } => BindingSourceKind::CobolTable,
            BindingSourceDescriptor::RestApi { .. } => BindingSourceKind::RestApi,
            BindingSourceDescriptor::AgentAi { .. } => BindingSourceKind::AgentAi,
            BindingSourceDescriptor::PartiQl { .. } => BindingSourceKind::PartiQl,
        }
    }

    pub fn fields(&self) -> &[BindingField] {
        match self {
            BindingSourceDescriptor::IndexedFile { fields, .. }
            | BindingSourceDescriptor::Sql { fields, .. }
            | BindingSourceDescriptor::CobolTable { fields, .. }
            | BindingSourceDescriptor::RestApi { fields, .. }
            | BindingSourceDescriptor::AgentAi { fields, .. }
            | BindingSourceDescriptor::PartiQl { fields, .. } => fields,
        }
    }

    pub fn is_writable(&self) -> bool {
        match self {
            BindingSourceDescriptor::IndexedFile { writable, .. }
            | BindingSourceDescriptor::Sql { writable, .. }
            | BindingSourceDescriptor::CobolTable { writable, .. }
            | BindingSourceDescriptor::PartiQl { writable, .. } => *writable,
            BindingSourceDescriptor::RestApi { update, .. }
            | BindingSourceDescriptor::AgentAi { update, .. } => update.is_some(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingChartKind {
    Bar,
    Line,
    Pie,
    Area,
    Scatter,
    Donut,
    Radar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovedBindingTargetKind {
    DataGrid,
    Chart(BindingChartKind),
    ComboBox,
    ListBox,
    ControlArray,
    /// A standalone Knob/Gauge/Switch (spec 039 R21) — no control array
    /// required, unlike every target above spec 022 originally approved.
    ScalarControl,
    /// A `Maps` control's `Markers` collection (spec 039 R22) — one source
    /// field per marker attribute (lat, lng, label, and optionally id/info),
    /// the same shape as `DataGrid` binding `Rows`/`Columns`.
    MarkerCollection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingTargetDescriptor {
    DataGrid {
        control_id: String,
    },
    Chart {
        control_id: String,
        chart_kind: BindingChartKind,
    },
    ComboBox {
        control_id: String,
    },
    ListBox {
        control_id: String,
    },
    ControlArray {
        array_id: String,
        member_control_ids: Vec<String>,
    },
    /// A standalone Knob/Gauge/Switch (spec 039 R21) — binds one source
    /// field to the control's own scalar `Value` (Knob/Gauge) or `Checked`
    /// (Switch); which property depends on `control_id`'s `ControlType` at
    /// resolution time, not on this descriptor (mirrors how `Chart`'s
    /// `chart_kind` is carried but `DataGrid`/`ComboBox`/`ListBox` derive
    /// their shape from the control itself).
    ScalarControl {
        control_id: String,
    },
    /// A `Maps` control's `Markers` collection (spec 039 R22).
    MarkerCollection {
        control_id: String,
    },
}

impl BindingTargetDescriptor {
    pub fn primary_control_id(&self) -> &str {
        match self {
            BindingTargetDescriptor::DataGrid { control_id }
            | BindingTargetDescriptor::Chart { control_id, .. }
            | BindingTargetDescriptor::ComboBox { control_id }
            | BindingTargetDescriptor::ListBox { control_id }
            | BindingTargetDescriptor::ScalarControl { control_id }
            | BindingTargetDescriptor::MarkerCollection { control_id } => control_id,
            BindingTargetDescriptor::ControlArray { array_id, .. } => array_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingTargetPath {
    GridColumn {
        control_id: String,
        column_id: String,
    },
    ChartCategory {
        control_id: String,
    },
    ChartValueSeries {
        control_id: String,
        series_id: String,
    },
    ChartSeriesLabel {
        control_id: String,
        series_id: String,
    },
    ListDisplayItem {
        control_id: String,
    },
    ListValue {
        control_id: String,
    },
    ControlProperty {
        array_id: String,
        control_id: String,
        property_name: String,
    },
    /// A standalone Knob/Gauge/Switch's own scalar property (spec 039 R21)
    /// — `Value` for Knob/Gauge, `Checked` for Switch, resolved from
    /// `control_id`'s `ControlType` at apply time.
    ScalarValue {
        control_id: String,
    },
    /// One marker attribute of a `Maps` control (spec 039 R22) — `field`
    /// says which (`Lat`/`Lng`/`Label` required, `Id`/`Info` optional).
    MarkerField {
        control_id: String,
        field: MapMarkerField,
    },
}

impl BindingTargetPath {
    fn stable_key(&self) -> String {
        match self {
            BindingTargetPath::GridColumn {
                control_id,
                column_id,
            } => format!("grid:{control_id}:{column_id}"),
            BindingTargetPath::ChartCategory { control_id } => {
                format!("chart-category:{control_id}")
            }
            BindingTargetPath::ChartValueSeries {
                control_id,
                series_id,
            } => format!("chart-value:{control_id}:{series_id}"),
            BindingTargetPath::ChartSeriesLabel {
                control_id,
                series_id,
            } => format!("chart-label:{control_id}:{series_id}"),
            BindingTargetPath::ListDisplayItem { control_id } => {
                format!("list-display:{control_id}")
            }
            BindingTargetPath::ListValue { control_id } => format!("list-value:{control_id}"),
            BindingTargetPath::ControlProperty {
                array_id,
                control_id,
                property_name,
            } => format!("array:{array_id}:{control_id}:{property_name}"),
            BindingTargetPath::ScalarValue { control_id } => {
                format!("scalar:{control_id}")
            }
            BindingTargetPath::MarkerField { control_id, field } => {
                format!("marker:{control_id}:{}", field.as_str())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MappingCompatibility {
    Exact,
    CoercibleWarning,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMapping {
    pub source_field: String,
    pub target: BindingTargetPath,
    pub compatibility: MappingCompatibility,
    /// How the value is SHOWN in the target (spec 109 S8): a `cobolt-format` spelling,
    /// `"number"`, `"currency BRL"`, `"percent"`. Only a read-only binding may carry one:
    /// a writable grid sends each cell back as displayed, so a formatted cell would be
    /// written back formatted. `None` shows the value as the source gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

impl FieldMapping {
    pub fn new(source_field: impl Into<String>, target: BindingTargetPath) -> Self {
        Self {
            source_field: source_field.into(),
            target,
            compatibility: MappingCompatibility::Exact,
            format: None,
        }
    }

    fn stable_key(&self) -> String {
        format!("{}:{}", self.source_field, self.target.stable_key())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuardianSeverity {
    Blocker,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardianFinding {
    pub severity: GuardianSeverity,
    pub code: String,
    pub message: String,
    pub binding_id: String,
    pub source_field: Option<String>,
    pub target_control_id: Option<String>,
}

impl GuardianFinding {
    pub fn new(
        severity: GuardianSeverity,
        code: impl Into<String>,
        message: impl Into<String>,
        binding_id: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code: code.into(),
            message: message.into(),
            binding_id: binding_id.into(),
            source_field: None,
            target_control_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BindingValidationSnapshot {
    pub findings: Vec<GuardianFinding>,
    pub source_signature: String,
    pub validated_with_schema_version: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BindingSourceMetadata {
    pub fields: Vec<BindingField>,
    pub schema_text: String,
    pub sample_payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataBindingDef {
    pub schema_version: u16,
    pub id: String,
    pub display_name: String,
    pub source: BindingSourceDescriptor,
    pub target: BindingTargetDescriptor,
    pub mappings: Vec<FieldMapping>,
    pub mode: BindingMode,
    pub validation: BindingValidationSnapshot,
    pub saved_source_metadata: BindingSourceMetadata,
    /// The order the rows are shown in (spec 109 S8); `None` keeps the source's order.
    /// Only a read-only binding may carry one: a writable grid finds a row by its line
    /// (spec 095), so reordering the lines would send an edit to the wrong record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_by: Option<BindingOrderBy>,
    /// What this binding is for, written for an AI agent ("Definition for AI").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition: String,
}

/// `order_by` of a binding: a source field and a direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingOrderBy {
    pub field: String,
    #[serde(default)]
    pub descending: bool,
}

impl DataBindingDef {
    /// `true` when the binding asks for a view option (an order or a display format)
    /// that only a read-only binding may have.
    pub fn has_view_options(&self) -> bool {
        self.order_by.is_some() || self.mappings.iter().any(|m| m.format.is_some())
    }

    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        source: BindingSourceDescriptor,
        target: BindingTargetDescriptor,
    ) -> Self {
        let source_fields = source.fields().to_vec();
        Self {
            schema_version: DATA_BINDING_SCHEMA_VERSION,
            id: id.into(),
            display_name: display_name.into(),
            source,
            target,
            mappings: Vec::new(),
            mode: BindingMode::ReadOnly,
            validation: BindingValidationSnapshot {
                validated_with_schema_version: DATA_BINDING_SCHEMA_VERSION,
                ..BindingValidationSnapshot::default()
            },
            saved_source_metadata: BindingSourceMetadata {
                fields: source_fields,
                ..BindingSourceMetadata::default()
            },
            order_by: None,
            definition: String::new(),
        }
    }

    pub fn with_mappings(mut self, mappings: Vec<FieldMapping>) -> Self {
        self.mappings = mappings;
        self
    }

    pub fn sorted_mapping_refs(&self) -> Vec<&FieldMapping> {
        let mut mappings: Vec<&FieldMapping> = self.mappings.iter().collect();
        mappings.sort_by_key(|mapping| mapping.stable_key());
        mappings
    }
}

// ── Maps marker model (spec 039) ────────────────────────────────────────────

/// A `Maps` control's marker attribute a data-binding mapping can target
/// (spec 039 T13/R22) — `Lat`/`Lng`/`Label` are required by the Guardian,
/// `Id`/`Info` are optional (an unmapped `Id` falls back to the row index,
/// an unmapped `Info` to an empty string).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MapMarkerField {
    Id,
    Lat,
    Lng,
    Label,
    Info,
}

impl MapMarkerField {
    pub fn as_str(&self) -> &'static str {
        match self {
            MapMarkerField::Id => "Id",
            MapMarkerField::Lat => "Lat",
            MapMarkerField::Lng => "Lng",
            MapMarkerField::Label => "Label",
            MapMarkerField::Info => "Info",
        }
    }

    pub const ALL: [MapMarkerField; 5] = [
        MapMarkerField::Id,
        MapMarkerField::Lat,
        MapMarkerField::Lng,
        MapMarkerField::Label,
        MapMarkerField::Info,
    ];
}

/// One marker in a `Maps` control's `Markers` property. Stored as one line
/// per marker, tab-separated (`id\tlat\tlng\tlabel\tinfo`) — the same
/// convention other multi-row properties already use (e.g. DataGrid's
/// `Rows`), rather than a new `PropValue` variant just for this.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMarkerRecord {
    pub id: String,
    pub lat: f64,
    pub lng: f64,
    pub label: String,
    pub info: String,
}

/// Parse a `Markers` property's raw text. A malformed line (not enough
/// fields, or a lat/lng that fails to parse) is skipped rather than
/// aborting the whole list — one bad row from a partially-typed edit or a
/// bad data-bound value should not blank the rest of the map.
pub fn parse_map_markers(raw: &str) -> Vec<MapMarkerRecord> {
    raw.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(5, '\t');
            let id = parts.next()?.to_owned();
            let lat: f64 = parts.next()?.trim().parse().ok()?;
            let lng: f64 = parts.next()?.trim().parse().ok()?;
            let label = parts.next().unwrap_or("").to_owned();
            let info = parts.next().unwrap_or("").to_owned();
            Some(MapMarkerRecord {
                id,
                lat,
                lng,
                label,
                info,
            })
        })
        .collect()
}

/// One traced route in a `Maps` control's `Routes` property.
///
/// Stored one per line, TAB-separated, the same shape `Markers` uses:
/// `id ⇥ colour ⇥ width ⇥ geometry`. `geometry` is either an encoded polyline
/// (what Directions returns) or an explicit `lat,lng;lat,lng;…` list — see
/// [`crate::map_geometry::parse_geometry`], which tells them apart without a
/// mode flag.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRouteRecord {
    pub id: String,
    /// `#RRGGBB`; empty means the control's default route colour.
    pub color: String,
    /// Stroke width in pixels; 0 means the default.
    pub width: f32,
    pub geometry: String,
}

/// One filled area in a `Maps` control's `Regions` property.
///
/// `id ⇥ fill ⇥ stroke ⇥ width ⇥ geometry`. A region may be **concave** — the
/// fill is triangulated rather than assumed convex (see
/// [`crate::map_geometry::triangulate`]), because a sales territory or a
/// delivery zone almost never is.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRegionRecord {
    pub id: String,
    /// `#RRGGBB` or `#RRGGBBAA`; empty means the default translucent fill.
    pub fill: String,
    /// Outline colour; empty means no outline.
    pub stroke: String,
    pub width: f32,
    pub geometry: String,
    /// Shown in the hover tooltip. Empty = no tooltip for this region.
    pub label: String,
    /// The body of the click card, under the label.
    pub info: String,
}

/// Parse a `Routes` property. A malformed line is skipped, not fatal — the
/// same rule [`parse_map_markers`] follows and for the same reason.
pub fn parse_map_routes(raw: &str) -> Vec<MapRouteRecord> {
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let id = parts.next()?.trim().to_owned();
            let color = parts.next().unwrap_or("").trim().to_owned();
            let width = parts.next().unwrap_or("").trim().parse().unwrap_or(0.0);
            let geometry = parts.next().unwrap_or("").trim().to_owned();
            (!geometry.is_empty()).then_some(MapRouteRecord {
                id,
                color,
                width,
                geometry,
            })
        })
        .collect()
}

/// Parse a `Regions` property. Malformed lines are skipped.
///
/// `label` and `info` come AFTER the geometry, not before it, so a record
/// written before they existed still parses with both empty. Geometry never
/// contains a TAB, so widening the split cannot corrupt it.
pub fn parse_map_regions(raw: &str) -> Vec<MapRegionRecord> {
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let mut parts = line.splitn(7, '\t');
            let id = parts.next()?.trim().to_owned();
            let fill = parts.next().unwrap_or("").trim().to_owned();
            let stroke = parts.next().unwrap_or("").trim().to_owned();
            let width = parts.next().unwrap_or("").trim().parse().unwrap_or(0.0);
            let geometry = parts.next().unwrap_or("").trim().to_owned();
            let label = parts.next().unwrap_or("").trim().to_owned();
            let info = parts.next().unwrap_or("").trim().to_owned();
            (!geometry.is_empty()).then_some(MapRegionRecord {
                id,
                fill,
                stroke,
                width,
                geometry,
                label,
                info,
            })
        })
        .collect()
}

/// The inverse of [`parse_map_markers`].
pub fn serialize_map_markers(markers: &[MapMarkerRecord]) -> String {
    markers
        .iter()
        .map(|m| format!("{}\t{}\t{}\t{}\t{}", m.id, m.lat, m.lng, m.label, m.info))
        .collect::<Vec<_>>()
        .join("\n")
}

// ── ControlType ───────────────────────────────────────────────────────────────

/// Spec 078 — every AWS control variant, as one pattern, so a match over
/// `ControlType` names them in one place (`aws_catalog` holds what differs).
#[macro_export]
macro_rules! aws_pattern {
    () => {
        $crate::model::ControlType::AwsMcp
            | $crate::model::ControlType::AwsLambda
            | $crate::model::ControlType::AwsKnowledgeBase
            | $crate::model::ControlType::AwsAgentCore
            | $crate::model::ControlType::AwsAgentMemory
            | $crate::model::ControlType::AwsS3Tables
            | $crate::model::ControlType::AwsGlue
            | $crate::model::ControlType::AwsDynamoDB
            | $crate::model::ControlType::AwsS3
            | $crate::model::ControlType::AwsS3Vectors
            | $crate::model::ControlType::AwsRekognition
            | $crate::model::ControlType::AwsPolly
            | $crate::model::ControlType::AwsComprehend
            | $crate::model::ControlType::AwsTextract
            | $crate::model::ControlType::AwsEC2
            | $crate::model::ControlType::AwsCognito
    };
}

/// The type of a visual (or non-visual) control.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlType {
    // Core controls
    Button,
    TextBox,
    Label,
    /// WASM-006 — link text that navigates like an HTML `<a>` (a Label's look, an address).
    Hyperlink,
    CheckBox,
    RadioButton,
    ListBox,
    ComboBox,
    GroupBox,
    Panel,
    TabControl,
    DataGrid,
    PictureBox,
    ProgressBar,
    MenuBar,
    ToolBar,
    StatusBar,
    // Extended controls
    Line,
    DateTimePicker,
    NumericUpDown,
    TreeView,
    Splitter,
    Timer,
    Shape,
    // New controls
    Animator,    // Plays animated images (GIF / WebP / APNG)
    AgentObject, // AI Agent (non-visual) — connects to local LLM
    RestClient,  // REST API client (non-visual) — INVOKE-based HTTP calls
    SqlDatabase, // SQL database client (non-visual) — SQLx-backed open/query/fetch
    IndexedFile, // Indexed file object (non-visual) — generated COBOL file-method facade
    KnowledgeBase, // Application Knowledge Base (non-visual) — spec 068
    Slider,      // Horizontal or vertical slider with min/max/step/tick marks
    // Charts — each binds to a COBOL data structure (table/array) and supports INVOKE
    BarChart,     // Vertical / horizontal bar chart
    LineChart,    // Line / area line chart
    PieChart,     // Pie chart (360° sectors)
    AreaChart,    // Stacked or overlapping area chart
    ScatterChart, // Scatter / bubble plot
    DonutChart,   // Donut (ring) chart
    RadarChart,   // Radar / spider chart — one polygon per series, one spoke per label
    // Batch 039 (spec 039), phase 1: Knob/Gauge/Switch/FileDropZone.
    // Maps and WebSearch join this enum in later 039 tasks (T8, T14).
    Knob,         // Rotary dial setting a numeric Value within Minimum..Maximum
    Gauge,        // Read-only KPI display: Radial | Linear | Donut (GaugeStyle)
    Switch,       // Boolean On/Off visual toggle
    FileDropZone, // Drag-and-drop / click-to-browse file intake (non-visual result)
    // Batch 039, phase 2 (T8): embedded, pannable/zoomable OpenStreetMap
    // view + google_maps-backed location data (Directions/Geocoding/
    // Places/Distance-Matrix).
    Maps,
    // Batch 039, phase 3 (T14): non-visual Google Custom Search JSON API
    // client — INVOKE 'SEARCH' (T15), same async lifecycle as RestClient.
    WebSearch,
    // Spec 049: the application shell's sidebar menu. Deliberately a type of its
    // own rather than a mode of `MenuBar` — a form that already carries a
    // MenuBar must keep opening in its own window, so the shell can only be
    // triggered by a control that no existing project has (049 R3, R45).
    SideMenu,
    // Spec 055: a transient, non-modal notification. The dropped control is a
    // TEMPLATE carrying the defaults, never the notification itself — each
    // `Show()` mints a new one into the surface's stack (spec 055 D1/D2).
    Snackbar,
    // Spec 058: a document viewer (text/Markdown/images/PDF/HTML-subset),
    // paginated, off-thread decoding, up to two independent split views, and
    // a Streamed layout for chatbot-style conversations (spec 058 R1-R32).
    Viewer,
    // Spec 078: the AWS controls — non-visual, in the toolbox's AWS category,
    // reaching AWS as an MCP client of AWS's own MCP servers (no SDK, no TLS,
    // no credential stored in the application).
    /// Call any tool of an AWS MCP server by name — the escape hatch.
    AwsMcp,
    /// Invoke an AWS Lambda function with a JSON payload.
    AwsLambda,
    /// Ask an Amazon Bedrock knowledge base; its passages come back as rows.
    AwsKnowledgeBase,
    /// Invoke an agent hosted in Amazon Bedrock AgentCore Runtime.
    AwsAgentCore,
    /// Record and recall conversation in an AgentCore Memory.
    AwsAgentMemory,
    /// List, query and append to Amazon S3 Tables (Iceberg).
    AwsS3Tables,
    /// Start and follow AWS Glue jobs and crawlers; read a table's schema.
    AwsGlue,
    /// Read and write DynamoDB items as plain JSON.
    AwsDynamoDB,
    /// List, read, write and delete the objects of an S3 bucket.
    AwsS3,
    /// Similarity search and writes in an S3 vector index.
    AwsS3Vectors,
    /// Find labels, text and faces in an image.
    AwsRekognition,
    /// Turn text into speech, saved as an audio file.
    AwsPolly,
    /// Sentiment, entities, key phrases and language of a text.
    AwsComprehend,
    /// Read the text, form fields and tables of a document.
    AwsTextract,
    /// Describe, start and stop EC2 instances.
    AwsEC2,
    /// Sign an application's users up, in and out of a Cognito user pool.
    AwsCognito,
    /// WASM-009 — signs an application's users in, up and out in a browser or on a device
    /// (sign-in, account creation and confirmation, password recovery, MFA), through the
    /// backend's identity programs. Web and Mobile projects only.
    Authentication,
    // WASM-018 - the graphics controls (visual) and objects (non-visual); `crate::graphics_controls`.
    Canvas2D,
    Canvas3D,
    ImageBuffer,
    Plot,
    Scene3D,
    Physics2D,
    Physics3D,
    // Plugin-provided
    Custom {
        plugin_id: String,
        control_id: String,
    },
}

pub const BASE_MOUSE: &[&str] = &[
    "onClick",
    "onDblClick",
    "onDoubleClick",
    "onRightClick",
    "onMiddleClick",
    "onMouseDown",
    "onMouseUp",
    "onMouseMove",
    "onMouseEnter",
    "onMouseLeave",
    "onMouseWheel",
    "onContextMenu",
];
pub const BASE_FOCUS: &[&str] = &["onGotFocus", "onLostFocus"];
pub const BASE_KEYBOARD: &[&str] = &[
    "onKeyDown",
    "onKeyUp",
    "onKeyPress",
    "onEnterPressed",
    "onEscapePressed",
];
pub const BASE_HOVER: &[&str] = &["onHoverEnter", "onHoverLeave"];
pub const BASE_GEOMETRY: &[&str] = &[
    "onResize",
    "onResized",
    "onMove",
    "onMoved",
    "onVisibleChanged",
    "onEnabledChanged",
];
pub const BASE_LIFECYCLE: &[&str] = &["onLoad"];

impl ControlType {
    pub fn chart_binding_kind(&self) -> Option<BindingChartKind> {
        match self {
            ControlType::BarChart => Some(BindingChartKind::Bar),
            ControlType::LineChart => Some(BindingChartKind::Line),
            ControlType::PieChart => Some(BindingChartKind::Pie),
            ControlType::AreaChart => Some(BindingChartKind::Area),
            ControlType::ScatterChart => Some(BindingChartKind::Scatter),
            ControlType::DonutChart => Some(BindingChartKind::Donut),
            ControlType::RadarChart => Some(BindingChartKind::Radar),
            _ => None,
        }
    }

    pub fn approved_binding_target_kind(&self) -> Option<ApprovedBindingTargetKind> {
        match self {
            ControlType::DataGrid => Some(ApprovedBindingTargetKind::DataGrid),
            ControlType::ComboBox => Some(ApprovedBindingTargetKind::ComboBox),
            ControlType::ListBox => Some(ApprovedBindingTargetKind::ListBox),
            ControlType::Knob | ControlType::Gauge | ControlType::Switch => {
                Some(ApprovedBindingTargetKind::ScalarControl)
            }
            ControlType::Maps => Some(ApprovedBindingTargetKind::MarkerCollection),
            _ => self
                .chart_binding_kind()
                .map(ApprovedBindingTargetKind::Chart),
        }
    }

    /// Every built-in control type, once, in toolbox order.
    ///
    /// Anything that must cover "all controls" — above all the knowledge base
    /// the IDE assistant reads — iterates THIS list instead of keeping its own.
    /// Hand-kept copies are how the SideMenu came to be described in detail and
    /// published nowhere: the description existed, the type was simply absent
    /// from the array the generator walked. `Custom` is excluded: plugin
    /// controls are discovered at run time, not enumerable here.
    pub const ALL: &'static [ControlType] = &[
        ControlType::Button,
        ControlType::TextBox,
        ControlType::Label,
        ControlType::Hyperlink,
        ControlType::CheckBox,
        ControlType::RadioButton,
        ControlType::ListBox,
        ControlType::ComboBox,
        ControlType::GroupBox,
        ControlType::Panel,
        ControlType::TabControl,
        ControlType::DataGrid,
        ControlType::PictureBox,
        ControlType::Animator,
        ControlType::ProgressBar,
        ControlType::MenuBar,
        ControlType::SideMenu,
        ControlType::ToolBar,
        ControlType::StatusBar,
        ControlType::Line,
        ControlType::DateTimePicker,
        ControlType::NumericUpDown,
        ControlType::TreeView,
        ControlType::Splitter,
        ControlType::Timer,
        ControlType::Shape,
        ControlType::AgentObject,
        ControlType::RestClient,
        ControlType::SqlDatabase,
        ControlType::IndexedFile,
        ControlType::KnowledgeBase,
        ControlType::Slider,
        ControlType::BarChart,
        ControlType::LineChart,
        ControlType::PieChart,
        ControlType::AreaChart,
        ControlType::ScatterChart,
        ControlType::DonutChart,
        ControlType::RadarChart,
        ControlType::Knob,
        ControlType::Gauge,
        ControlType::Switch,
        ControlType::FileDropZone,
        ControlType::Maps,
        ControlType::WebSearch,
        ControlType::Snackbar,
        ControlType::Viewer,
        ControlType::Authentication,
        ControlType::AwsMcp,
        ControlType::AwsLambda,
        ControlType::AwsKnowledgeBase,
        ControlType::AwsAgentCore,
        ControlType::AwsAgentMemory,
        ControlType::AwsS3Tables,
        ControlType::AwsGlue,
        ControlType::AwsDynamoDB,
        ControlType::AwsS3,
        ControlType::AwsS3Vectors,
        ControlType::AwsRekognition,
        ControlType::AwsPolly,
        ControlType::AwsComprehend,
        ControlType::AwsTextract,
        ControlType::AwsEC2,
        ControlType::AwsCognito,
        ControlType::Canvas2D,
        ControlType::Canvas3D,
        ControlType::ImageBuffer,
        ControlType::Plot,
        ControlType::Scene3D,
        ControlType::Physics2D,
        ControlType::Physics3D,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            ControlType::Button => "Button",
            ControlType::TextBox => "TextBox",
            ControlType::Label => "Label",
            ControlType::Hyperlink => "Hyperlink",
            ControlType::CheckBox => "CheckBox",
            ControlType::RadioButton => "RadioButton",
            ControlType::ListBox => "ListBox",
            ControlType::ComboBox => "ComboBox",
            ControlType::GroupBox => "GroupBox",
            ControlType::Panel => "Panel",
            ControlType::TabControl => "TabControl",
            ControlType::DataGrid => "DataGrid",
            ControlType::PictureBox => "PictureBox",
            ControlType::Animator => "Animator",
            ControlType::ProgressBar => "ProgressBar",
            ControlType::MenuBar => "MenuBar",
            ControlType::SideMenu => "SideMenu",
            ControlType::ToolBar => "ToolBar",
            ControlType::StatusBar => "StatusBar",
            ControlType::Line => "Line",
            ControlType::DateTimePicker => "DateTimePicker",
            ControlType::NumericUpDown => "NumericUpDown",
            ControlType::TreeView => "TreeView",
            ControlType::Splitter => "Splitter",
            ControlType::Timer => "Timer",
            ControlType::Shape => "Shape",
            ControlType::AgentObject => "AgentObject",
            ControlType::KnowledgeBase => "KnowledgeBase",
            ControlType::RestClient => "RestClient",
            ControlType::SqlDatabase => "SqlDatabase",
            ControlType::IndexedFile => "IndexedFile",
            ControlType::Slider => "Slider",
            ControlType::BarChart => "BarChart",
            ControlType::LineChart => "LineChart",
            ControlType::PieChart => "PieChart",
            ControlType::AreaChart => "AreaChart",
            ControlType::ScatterChart => "ScatterChart",
            ControlType::DonutChart => "DonutChart",
            ControlType::RadarChart => "RadarChart",
            ControlType::Knob => "Knob",
            ControlType::Gauge => "Gauge",
            ControlType::Switch => "Switch",
            ControlType::FileDropZone => "FileDropZone",
            ControlType::Maps => "Maps",
            ControlType::WebSearch => "WebSearch",
            ControlType::Snackbar => "Snackbar",
            ControlType::Viewer => "Viewer",
            ControlType::AwsMcp => "AwsMcp",
            ControlType::AwsLambda => "AwsLambda",
            ControlType::AwsKnowledgeBase => "AwsKnowledgeBase",
            ControlType::AwsAgentCore => "AwsAgentCore",
            ControlType::AwsAgentMemory => "AwsAgentMemory",
            ControlType::AwsS3Tables => "AwsS3Tables",
            ControlType::AwsGlue => "AwsGlue",
            ControlType::AwsDynamoDB => "AwsDynamoDB",
            ControlType::AwsS3 => "AwsS3",
            ControlType::AwsS3Vectors => "AwsS3Vectors",
            ControlType::AwsRekognition => "AwsRekognition",
            ControlType::AwsPolly => "AwsPolly",
            ControlType::AwsComprehend => "AwsComprehend",
            ControlType::AwsTextract => "AwsTextract",
            ControlType::AwsEC2 => "AwsEC2",
            ControlType::AwsCognito => "AwsCognito",
            ControlType::Authentication => "Authentication",
            ControlType::Canvas2D => "Canvas2D",
            ControlType::Canvas3D => "Canvas3D",
            ControlType::ImageBuffer => "ImageBuffer",
            ControlType::Plot => "Plot",
            ControlType::Scene3D => "Scene3D",
            ControlType::Physics2D => "Physics2D",
            ControlType::Physics3D => "Physics3D",
            ControlType::Custom {
                plugin_id,
                control_id,
            } => Box::leak(format!("{plugin_id}:{control_id}").into_boxed_str()),
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "Button" => ControlType::Button,
            "TextBox" => ControlType::TextBox,
            "Label" => ControlType::Label,
            // `WebLink` is the browser player's interim name (WASM-006 before Q1): a form written
            // with it loads as a Hyperlink and is saved as one.
            "Hyperlink" | "WebLink" => ControlType::Hyperlink,
            "CheckBox" => ControlType::CheckBox,
            "RadioButton" => ControlType::RadioButton,
            "ListBox" => ControlType::ListBox,
            "ComboBox" => ControlType::ComboBox,
            "GroupBox" => ControlType::GroupBox,
            "Panel" => ControlType::Panel,
            "TabControl" => ControlType::TabControl,
            "DataGrid" => ControlType::DataGrid,
            "PictureBox" => ControlType::PictureBox,
            "Animator" => ControlType::Animator,
            "ProgressBar" => ControlType::ProgressBar,
            "MenuBar" => ControlType::MenuBar,
            "SideMenu" => ControlType::SideMenu,
            "ToolBar" => ControlType::ToolBar,
            "StatusBar" => ControlType::StatusBar,
            "Line" => ControlType::Line,
            "DateTimePicker" => ControlType::DateTimePicker,
            "NumericUpDown" => ControlType::NumericUpDown,
            "TreeView" => ControlType::TreeView,
            "Splitter" => ControlType::Splitter,
            "Timer" => ControlType::Timer,
            "Shape" => ControlType::Shape,
            "AgentObject" => ControlType::AgentObject,
            "KnowledgeBase" => ControlType::KnowledgeBase,
            "RestClient" => ControlType::RestClient,
            "SqlDatabase" => ControlType::SqlDatabase,
            "IndexedFile" => ControlType::IndexedFile,
            "Slider" => ControlType::Slider,
            "BarChart" => ControlType::BarChart,
            "LineChart" => ControlType::LineChart,
            "PieChart" => ControlType::PieChart,
            "AreaChart" => ControlType::AreaChart,
            "ScatterChart" => ControlType::ScatterChart,
            "DonutChart" => ControlType::DonutChart,
            "RadarChart" => ControlType::RadarChart,
            "Knob" => ControlType::Knob,
            "Gauge" => ControlType::Gauge,
            "Switch" => ControlType::Switch,
            "FileDropZone" => ControlType::FileDropZone,
            "Maps" => ControlType::Maps,
            "WebSearch" => ControlType::WebSearch,
            "Snackbar" => ControlType::Snackbar,
            "Viewer" => ControlType::Viewer,
            "AwsMcp" => ControlType::AwsMcp,
            "AwsLambda" => ControlType::AwsLambda,
            "AwsKnowledgeBase" => ControlType::AwsKnowledgeBase,
            "AwsAgentCore" => ControlType::AwsAgentCore,
            "AwsAgentMemory" => ControlType::AwsAgentMemory,
            "AwsS3Tables" => ControlType::AwsS3Tables,
            "AwsGlue" => ControlType::AwsGlue,
            "AwsDynamoDB" => ControlType::AwsDynamoDB,
            "AwsS3" => ControlType::AwsS3,
            "AwsS3Vectors" => ControlType::AwsS3Vectors,
            "AwsRekognition" => ControlType::AwsRekognition,
            "AwsPolly" => ControlType::AwsPolly,
            "AwsComprehend" => ControlType::AwsComprehend,
            "AwsTextract" => ControlType::AwsTextract,
            "AwsEC2" => ControlType::AwsEC2,
            "AwsCognito" => ControlType::AwsCognito,
            // A form saved before WASM-009 T2 carried the control as a plug-in of no plug-in
            // (`type="unknown:Authentication"`): it loads as the real type and is saved as one.
            "Authentication" | "unknown:Authentication" => ControlType::Authentication,
            // WASM-018 - a form saved by a build that predates these types carried them as `unknown:<name>`.
            "Canvas2D" | "unknown:Canvas2D" => ControlType::Canvas2D,
            "Canvas3D" | "unknown:Canvas3D" => ControlType::Canvas3D,
            "ImageBuffer" | "unknown:ImageBuffer" => ControlType::ImageBuffer,
            "Plot" | "unknown:Plot" => ControlType::Plot,
            "Scene3D" | "unknown:Scene3D" => ControlType::Scene3D,
            "Physics2D" | "unknown:Physics2D" => ControlType::Physics2D,
            "Physics3D" | "unknown:Physics3D" => ControlType::Physics3D,
            other => {
                if let Some((p, c)) = other.split_once(':') {
                    ControlType::Custom {
                        plugin_id: p.to_owned(),
                        control_id: c.to_owned(),
                    }
                } else {
                    ControlType::Custom {
                        plugin_id: "unknown".to_owned(),
                        control_id: other.to_owned(),
                    }
                }
            }
        }
    }

    pub fn default_size(&self) -> (i32, i32) {
        match self {
            ControlType::Button => (80, 28),
            ControlType::TextBox => (160, 24),
            ControlType::Label | ControlType::Hyperlink => (120, 20),
            ControlType::CheckBox => (120, 22),
            // Wider than a CheckBox because its default caption is longer
            // ("RadioButton-1" against "CheckBox-1") and, since 1.61.152, every
            // theme draws a real circle in front of it. At 120 the seeded 14pt
            // caption no longer fitted and shrank to 13 — which
            // `a_default_control_frame_fits_its_default_caption` exists to
            // catch. Only NEW controls take this; a saved form keeps its own.
            ControlType::RadioButton => (140, 22),
            ControlType::ListBox => (160, 100),
            ControlType::ComboBox => (160, 24),
            ControlType::GroupBox => (200, 120),
            ControlType::Panel => (200, 150),
            ControlType::TabControl => (300, 200),
            ControlType::DataGrid => (300, 200),
            ControlType::PictureBox => (120, 120),
            ControlType::Animator => (160, 120),
            ControlType::ProgressBar => (200, 22),
            ControlType::MenuBar => (400, 24),
            // A sidebar rail: tall and narrow, the mirror of MenuBar's strip.
            ControlType::SideMenu => (200, 400),
            ControlType::ToolBar => (400, 32),
            ControlType::StatusBar => (400, 22),
            ControlType::Line => (200, 4),
            ControlType::DateTimePicker => (200, 24),
            ControlType::NumericUpDown => (120, 24),
            ControlType::TreeView => (200, 200),
            // A panel holding two panes, not a bar between two controls: it is
            // dropped at a size you can actually put something into.
            ControlType::Splitter => (320, 220),
            ControlType::Timer => (48, 48),
            ControlType::Shape => (120, 80),
            ControlType::AgentObject => (56, 56),
            ControlType::KnowledgeBase => (56, 56),
            ControlType::RestClient => (56, 56),
            ControlType::SqlDatabase => (64, 64),
            ControlType::IndexedFile => (64, 64),
            ControlType::Slider => (200, 36),
            ControlType::BarChart => (320, 220),
            ControlType::LineChart => (320, 220),
            ControlType::PieChart => (240, 240),
            ControlType::AreaChart => (320, 220),
            ControlType::ScatterChart => (320, 220),
            ControlType::DonutChart => (240, 240),
            ControlType::RadarChart => (280, 260),
            ControlType::Knob => (80, 96),
            ControlType::Gauge => (140, 90),
            ControlType::Switch => (52, 28),
            ControlType::FileDropZone => (220, 100),
            ControlType::Maps => (320, 240),
            ControlType::WebSearch => (56, 56),
            // Non-visual (055 D1/R3): the tray badge's footprint, never a
            // designed rect — a notification is sized at run time from its
            // `Size` class, not from anything the designer placed.
            ControlType::Snackbar => (56, 56),
            ControlType::Viewer => (400, 320),
            // Spec 078: non-visual, the tray card's footprint.
            crate::aws_pattern!() => (56, 56),
            // The Sign in screen: a title, two labelled fields, the button and two links.
            ControlType::Authentication => (320, 320),
            // WASM-018: a drawing surface, and the non-visual objects' tray card (56 x 56, like the AWS ones).
            ControlType::Canvas2D | ControlType::Canvas3D => (320, 240),
            ControlType::ImageBuffer
            | ControlType::Plot
            | ControlType::Scene3D
            | ControlType::Physics2D
            | ControlType::Physics3D => (56, 56),
            ControlType::Custom { .. } => (100, 30),
        }
    }

    pub fn primary_event(&self) -> &str {
        match self {
            ControlType::Button => "onClick",
            ControlType::TextBox => "onChange",
            ControlType::CheckBox => "onClick",
            ControlType::RadioButton => "onClick",
            ControlType::ListBox => "onClick",
            ControlType::ComboBox => "onChange",
            ControlType::DateTimePicker => "onChange",
            ControlType::NumericUpDown => "onChange",
            ControlType::TreeView => "onNodeClick",
            ControlType::Timer => "onTick",
            ControlType::AgentObject => "onResponse",
            ControlType::KnowledgeBase => "onIndexed",
            ControlType::RestClient => "onResponseReceived",
            ControlType::SqlDatabase => "onQueryComplete",
            ControlType::IndexedFile => "onComplete",
            ControlType::Slider => "onChange",
            ControlType::BarChart
            | ControlType::LineChart
            | ControlType::PieChart
            | ControlType::AreaChart
            | ControlType::ScatterChart
            | ControlType::DonutChart
            | ControlType::RadarChart => "onDataChanged",
            ControlType::Knob => "onChange",
            ControlType::Switch => "onClick",
            ControlType::FileDropZone => "onFilesDropped",
            ControlType::Maps => "onMapClick",
            ControlType::WebSearch => "onResultsReceived",
            ControlType::Snackbar => "onButtonClick",
            ControlType::Authentication => "onSignedIn",
            ControlType::Canvas2D | ControlType::Canvas3D => "onFrame",
            t @ crate::aws_pattern!() => crate::aws_catalog::get(t).map_or("onComplete", |c| c.events[0]),
            // Gauge is read-only (no interactive primary event, R10); the
            // catch-all below applies but is functionally inert since
            // Gauge's supported_events() never lists onClick.
            _ => "onClick",
        }
    }

    /// The events that must fire when `property` CHANGES, whoever changed it.
    ///
    /// A form's events divide in two (operator, 2026-08-17):
    ///
    /// * **Observer** events report that something *is now different* —
    ///   `onChange`, `onValueChanged`, `onTextChanged`, `onVisibleChanged`. They
    ///   are about the value, not about who touched it, so a Timer handler doing
    ///   `MOVE 5 TO KNOB-1::Value` must fire them exactly as a drag does.
    /// * **Passive** events report a user's ACT — `onClick`, `onMouseDown`,
    ///   `onGotFocus`, `onDblClick`. There is no act to report when COBOL writes
    ///   a property, so they must NOT fire. This function never returns one.
    ///
    /// Only the observer half lives here. The interaction paths in
    /// `render::render_form` fire both halves for real input; this is what the
    /// running host consults when the INTERPRETER writes a property, which fired
    /// nothing at all before — the reported bug being a Timer raising a Knob's
    /// `Value` with the Knob's `onValueChanged` never running.
    ///
    /// The result is filtered against [`Self::supported_events`], so a control
    /// can never be handed an event it does not declare.
    pub fn observer_events_for(&self, property: &str) -> Vec<&'static str> {
        let p = property.trim();
        let eq = |name: &str| p.eq_ignore_ascii_case(name);

        // Shared by every control that has them: visibility and availability are
        // observable on anything.
        let mut names: Vec<&'static str> = if eq("Visible") {
            vec!["onVisibleChanged"]
        } else if eq("Enabled") {
            vec!["onEnabledChanged"]
        } else {
            match self {
                // Numeric value controls. `onChange` is the historical name and
                // `onValueChanged` the explicit one; both are declared, so both
                // fire — a form may have bound either.
                ControlType::Knob
                | ControlType::Slider
                | ControlType::NumericUpDown
                | ControlType::ProgressBar
                | ControlType::Gauge
                | ControlType::DateTimePicker => {
                    if eq("Value") {
                        vec!["onChange", "onValueChanged"]
                    } else {
                        vec![]
                    }
                }
                // Text.
                ControlType::TextBox => {
                    if eq("Text") {
                        vec!["onChange", "onTextChanged"]
                    } else {
                        vec![]
                    }
                }
                // Checked things.
                ControlType::CheckBox | ControlType::RadioButton | ControlType::Switch => {
                    // Either spelling — a radio's own `Selected`, and the
                    // legacy `Checked` a pre-rename handler still writes.
                    if eq(SELECTED_PROP) || eq(CHECKED_PROP) {
                        vec!["onChange", "onCheckedChanged", "onValueChanged"]
                    } else {
                        vec![]
                    }
                }
                // Lists: the selection, and the list itself.
                ControlType::ComboBox | ControlType::ListBox => {
                    if eq("SelectedIndex") {
                        vec!["onChange", "onSelectedIndexChanged"]
                    } else if eq("Text") {
                        vec!["onChange", "onTextChanged"]
                    } else if eq("Items") {
                        vec!["onDataChanged"]
                    } else {
                        vec![]
                    }
                }
                // Data surfaces.
                ControlType::DataGrid => {
                    if eq("Rows") || eq("Columns") || eq("DataSource") {
                        vec!["onDataChanged"]
                    } else {
                        vec![]
                    }
                }
                ControlType::TreeView => {
                    if eq("Items") {
                        vec!["onDataChanged"]
                    } else {
                        vec![]
                    }
                }
                ControlType::BarChart
                | ControlType::LineChart
                | ControlType::PieChart
                | ControlType::AreaChart
                | ControlType::ScatterChart
                | ControlType::DonutChart
                | ControlType::RadarChart => {
                    if eq("Data") || eq("Series") || eq("DataSource") {
                        vec!["onDataChanged"]
                    } else {
                        vec![]
                    }
                }
                // Captions and labels.
                ControlType::Label | ControlType::Hyperlink | ControlType::Button | ControlType::GroupBox => {
                    if eq("Caption") {
                        vec!["onTextChanged"]
                    } else {
                        vec![]
                    }
                }
                _ => vec![],
            }
        };

        // A control only ever hears an event it declares.
        let declared = self.supported_events();
        names.retain(|n| declared.iter().any(|d| d.eq_ignore_ascii_case(n)));
        names.dedup();
        names
    }

    pub fn supported_events(&self) -> &'static [&'static str] {
        match self {
            ControlType::Button => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::TextBox => &[
                "onChange",
                "onTextChanged",
                "onKeyPress",
                "onKeyDown",
                "onKeyUp",
                "onEnterPressed",
                "onEscapePressed",
                "onGotFocus",
                "onLostFocus",
                "onEnter",
                "onLeave",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            // WASM-006 R13 — the Label's events, and the two of a navigation: `onBeforeNavigate`
            // (where `Cancel` applies) and `onNavigated`.
            ControlType::Hyperlink => &[
                "onClick",
                "onBeforeNavigate",
                "onNavigated",
                "onGotFocus",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::Label => &[
                "onClick",
                // Tab, Enter or a click reaching the Label in the tab order —
                // see `ControlType::takes_tab_order`.
                "onGotFocus",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            // Gauge is a read-only display (R10) — the same baseline as
            // Label: no focus/keyboard, since it never accepts input.
            ControlType::Gauge => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::FileDropZone => &[
                "onFilesDropped",
                // Fired when a drop carried files the zone would not take, so a
                // form can say WHY rather than appear to have ignored them.
                "onFilesRejected",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::Maps => &[
                // The five data methods (Geocode/ReverseGeocode/Directions/
                // DistanceMatrix/PlacesSearch) are ALWAYS async — they return
                // immediately and deliver through the uniform async lifecycle
                // events (spec 032), exactly like RestClient. Without these
                // four listed here the Designer offered no way to bind them,
                // so `ResponseBody` was unreachable and every lookup had to be
                // polled from a Timer: the result was computed and then had
                // nowhere to go.
                "onComplete",
                "onError",
                "onTimeout",
                "onCancelled",
                "onMapClick",
                "onMarkerClick",
                // Hover and region events (2026-08-21). The native info window
                // draws itself from each item's own label/info; these fire
                // BESIDE it, so a form that wants to compose its own panel — or
                // fetch something on hover — can, without giving up the default.
                "onMarkerHover",
                "onRegionHover",
                "onRegionClick",
                "onBoundsChanged",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            // Spec 039 T14: same uniform async lifecycle as RestClient
            // (onError/onTimeout double as the async error/timeout events),
            // plus the primary `onResultsReceived` — unlike RestClient's
            // `supported_events()`, which omits its own primary event, T14's
            // task text calls for the primary to appear here explicitly.
            ControlType::WebSearch => &[
                "onResultsReceived",
                "onError",
                "onTimeout",
                "onComplete",
                "onCancelled",
            ],
            // Spec 078 R19: the operation's own completion event, then
            // onComplete; onError, onTimeout and onCancelled as for every
            // asynchronous non-visual control.
            t @ crate::aws_pattern!() => crate::aws_catalog::get(t).map_or(&[], |c| c.events),
            ControlType::CheckBox | ControlType::RadioButton | ControlType::Switch => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                // The three ways a toggle's state is worth reacting to:
                // it went ON, it went OFF, or it moved at all. `onCheckedChanged`
                // was already the "moved at all" one, so the two directional
                // events join it rather than a third name for the same thing.
                "onCheck",
                "onUncheck",
                "onCheckedChanged",
                "onValueChanged",
            ],
            ControlType::ListBox => &[
                // Fired when a row's tick box is clicked, carrying the whole
                // checked set — the selection events below report the active
                // row, which a tick never moves.
                "onItemChecked",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onChange",
                "onSelectedIndexChanged",
                "onItemDoubleClick",
                "onSelectionChanged",
                "onScroll",
            ],
            ControlType::ComboBox => &[
                "onChange",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onSelectedIndexChanged",
                "onDropDown",
                "onDropDownClosed",
            ],
            ControlType::DateTimePicker
            | ControlType::NumericUpDown
            | ControlType::Slider
            | ControlType::Knob => &[
                "onChange",
                "onValueChanged",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::TreeView => &[
                "onNodeClick",
                "onNodeDblClick",
                "onNodeDoubleClick",
                "onNodeSelect",
                // The renderer has raised these three since 1.61.157/158 and
                // the KB documents them, but they were missing here — so the
                // designer offered no way to bind a handler to them.
                "onNodeCheck",
                "onNodeCollapse",
                "onNodeExpand",
                // `AllowEdit` — the operator renamed a node in place.
                "onNodeRenamed",
                // `AllowDrag` — the operator dropped one node onto another.
                "onNodeDrop",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::Timer => &["onTick"],
            // 055 §6 — the notification's own lifecycle. No mouse/focus/geometry
            // group: the TEMPLATE is never on the canvas, and the notification
            // it mints is not a control the developer can address.
            ControlType::Snackbar => &[
                "onShown",
                "onClosing",
                "onClosed",
                "onTimeout",
                "onButtonClick",
            ],
            ControlType::PictureBox => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onImageLoaded",
                "onImageError",
            ],
            ControlType::Animator => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onStarted",
                "onEnded",
                "onFrameChanged",
                "onLooped",
            ],
            ControlType::DataGrid => &[
                "onCellClick",
                // Spec 106 — a Button column's button, with the row as DATAGRID-ROW-CONTENT.
                "onRowButtonClick",
                "onCellDoubleClick",
                "onCellEdited",
                "onCommitError",
                "onSaved",
                "onRowSelect",
                "onRowDoubleClick",
                "onColumnClick",
                "onSelectionChanged",
                "onScroll",
                "onExportCSV",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::AgentObject => {
                &["onResponse", "onPartialReply", "onError", "onToolCall", "onToolUse", "onModelChanged"]
            }
            ControlType::KnowledgeBase => {
                &["onProgress", "onIndexed", "onSearchComplete", "onBusy", "onError"]
            }
            ControlType::RestClient => {
                // The last two are the uniform async lifecycle events (spec 032);
                // onError/onTimeout already double as the async error/timeout events.
                &[
                    "onError",
                    "onTimeout",
                    "onComplete",
                    "onCancelled",
                ]
            }
            ControlType::SqlDatabase => &[
                "onQueryComplete",
                "onConnectOk",
                "onConnectError",
                "onQueryError",
                "onRowFetched",
                // Uniform async lifecycle events (spec 032).
                "onComplete",
                "onError",
                "onCancelled",
                "onTimeout",
            ],
            ControlType::IndexedFile => &[
                "onError",
                // Uniform async lifecycle events (spec 032).
                "onComplete",
                "onCancelled",
                "onTimeout",
            ],
            ControlType::GroupBox | ControlType::Panel => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onChildAdded",
                "onChildRemoved",
            ],
            ControlType::TabControl => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onTabChanged",
                "onTabClick",
            ],
            ControlType::ProgressBar => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
                "onValueChanged",
                "onCompleted",
            ],
            ControlType::BarChart
            | ControlType::LineChart
            | ControlType::PieChart
            | ControlType::AreaChart
            | ControlType::ScatterChart
            | ControlType::DonutChart
            | ControlType::RadarChart => &[
                "onDataChanged",
                "onLegendClick",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::MenuBar | ControlType::SideMenu => &[
                "onMenuClick",
                "onMenuItemClick",
                "onMenuOpen",
                "onMenuClose",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::ToolBar
            | ControlType::StatusBar
            | ControlType::Line
            | ControlType::Splitter
            | ControlType::Shape => &[
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            // Spec 058 R32 — the Viewer's own events first (loading, every
            // interactive state change, the three OS-handoff Complete/
            // Cancelled pairs, and §8.8's conversation-management trio), then
            // the standard visual-control base set (the DataGrid shape: this
            // control is keyboard-interactive — Ctrl+F, Esc, F3 — so it keeps
            // focus/key events, unlike the plainer generic block above).
            ControlType::Viewer => &[
                "onError",
                "onLoadProgress",
                "onLoaded",
                "onLayoutChanged",
                "onZoomChanged",
                "onCardSizeChanged",
                "onScrolled",
                "onViewModeChanged",
                "onFilmstripToggled",
                "onFullscreenEntered",
                "onFullscreenExited",
                "onFindOpened",
                "onFindClosed",
                "onSplitModeChanged",
                "onPrintComplete",
                "onPrintCancelled",
                "onShareComplete",
                "onShareCancelled",
                "onSaveComplete",
                "onSaveCancelled",
                "onConversationCreated",
                "onConversationSelected",
                "onContentRendered",
                // Spec 117 §11.2: an insight's own (`viewer_insight::EVENTS`).
                "onInsightVisualClick",
                "onInsightSelectionChanged",
                "onInsightFilterChanged",
                "onInsightAsked",
                "onInsightVersionChanged",
                "onInsightArchived",
                "onClick",
                "onDblClick",
                "onDoubleClick",
                "onRightClick",
                "onMiddleClick",
                "onMouseDown",
                "onMouseUp",
                "onMouseMove",
                "onMouseEnter",
                "onMouseLeave",
                "onMouseWheel",
                "onContextMenu",
                "onGotFocus",
                "onLostFocus",
                "onKeyDown",
                "onKeyUp",
                "onKeyPress",
                "onEnterPressed",
                "onEscapePressed",
                "onHoverEnter",
                "onHoverLeave",
                "onResize",
                "onResized",
                "onMove",
                "onMoved",
                "onVisibleChanged",
                "onEnabledChanged",
                "onLoad",
            ],
            ControlType::Authentication => crate::authentication::EVENTS,
            ControlType::Canvas2D => crate::graphics_controls::CANVAS_EVENTS,
            ControlType::Canvas3D => crate::graphics_controls::CANVAS3D_EVENTS,
            ControlType::ImageBuffer
            | ControlType::Plot
            | ControlType::Scene3D
            | ControlType::Physics2D
            | ControlType::Physics3D => crate::graphics_controls::OBJECT_EVENTS,
            ControlType::Custom { .. } => &["onClick"],
        }
    }

    /// Returns true for controls that are invisible at runtime (shown as icon boxes in designer).
    pub fn is_non_visual(&self) -> bool {
        matches!(
            self,
            ControlType::Timer
                | ControlType::AgentObject
                | ControlType::KnowledgeBase
                | ControlType::RestClient
                | ControlType::SqlDatabase
                | ControlType::IndexedFile
                | ControlType::WebSearch
                | ControlType::Snackbar
                | ControlType::ImageBuffer
                | ControlType::Plot
                | ControlType::Scene3D
                | ControlType::Physics2D
                | ControlType::Physics3D
        ) || self.is_aws()
    }

    /// Spec 078 — one of the AWS controls (`crate::aws_catalog`).
    pub fn is_aws(&self) -> bool {
        matches!(self, crate::aws_pattern!())
    }

    /// Spec 096 — a control that may be tilted in space (`RotateX`, `RotateY`,
    /// `PerspectiveDistance`).
    ///
    /// Exactly the controls that only *draw*: the seven charts, a picture, an
    /// animator, a label, a line and a shape. Nothing that takes input is here —
    /// egui cannot project a widget that reads the pointer in screen space — and
    /// nothing that holds children. `Control::new` seeds the three properties for
    /// these types and for no other, the Properties pane shows them for these
    /// types only, and the renderer reads them through [`crate::perspective`],
    /// which answers "not tilted" for every other type.
    pub fn has_perspective(&self) -> bool {
        matches!(
            self,
            ControlType::BarChart
                | ControlType::LineChart
                | ControlType::PieChart
                | ControlType::AreaChart
                | ControlType::ScatterChart
                | ControlType::DonutChart
                | ControlType::RadarChart
                | ControlType::PictureBox
                | ControlType::Animator
                | ControlType::Label
                | ControlType::Line
                | ControlType::Shape
        )
    }
}

/// Spec 096 — tilt about the horizontal axis, whole degrees. Positive recedes
/// the TOP edge, negative the bottom.
pub const ROTATE_X_PROP: &str = "RotateX";
/// Spec 096 — tilt about the vertical axis, whole degrees. Positive recedes the
/// RIGHT edge, negative the left.
pub const ROTATE_Y_PROP: &str = "RotateY";
/// Spec 096 — how far or close the control is from the observer, 0 (farthest)
/// to 100 (nearest). [`PERSPECTIVE_DISTANCE_REFERENCE`] draws an untilted control
/// at its designed size.
pub const PERSPECTIVE_DISTANCE_PROP: &str = "PerspectiveDistance";
/// Spec 097 — how strongly a tilt converges, 0 to 100. 100 is the perspective
/// [`PERSPECTIVE_DISTANCE_PROP`] gives (and the default, so a form that never had the
/// property is drawn as it was); lower values flatten the convergence **without changing
/// the size**; 0 is none — the opposite edges stay equal.
pub const PERSPECTIVE_STRENGTH_PROP: &str = "PerspectiveStrength";
/// Spec 096 — the range of `RotateX` and `RotateY`, in degrees.
pub const PERSPECTIVE_ANGLE_LIMIT: i64 = 60;
/// Spec 096 — the range of `PerspectiveDistance`.
pub const PERSPECTIVE_DISTANCE_MAX: i64 = 100;
/// Spec 096 — the `PerspectiveDistance` at which a control is neither enlarged
/// nor shrunk, and the default.
pub const PERSPECTIVE_DISTANCE_REFERENCE: i64 = 50;
/// Spec 097 — the range of `PerspectiveStrength`, and its default: the strongest, which is
/// exactly the perspective of spec 096.
pub const PERSPECTIVE_STRENGTH_MAX: i64 = 100;
/// Spec 098 — the corner pin: how far each corner of a display control's projected outline is
/// moved, in the control's designed pixels, as `[x, y]` pairs for the top-left, top-right,
/// bottom-right and bottom-left corners. Added to the corners the tilt gives, so a pin works
/// with a tilt and without one; all zero (the default) is "as the tilt says".
pub const PIN_PROPS: [[&str; 2]; 4] = [
    ["PinTopLeftX", "PinTopLeftY"],
    ["PinTopRightX", "PinTopRightY"],
    ["PinBottomRightX", "PinBottomRightY"],
    ["PinBottomLeftX", "PinBottomLeftY"],
];
/// Spec 098 — the range of a pin, ±pixels: wider than any form.
pub const PIN_LIMIT: i64 = 9999;

/// Spec 098 — whether `key` is one of the eight corner-pin properties.
pub fn is_pin_property(key: &str) -> bool {
    PIN_PROPS.iter().flatten().any(|p| key.eq_ignore_ascii_case(p))
}

/// Spec 096/097/098 — the inclusive range of one of the twelve perspective properties, or
/// `None` when `key` is not one of them.
pub fn perspective_property_range(key: &str) -> Option<(i64, i64)> {
    if key.eq_ignore_ascii_case(ROTATE_X_PROP) || key.eq_ignore_ascii_case(ROTATE_Y_PROP) {
        Some((-PERSPECTIVE_ANGLE_LIMIT, PERSPECTIVE_ANGLE_LIMIT))
    } else if key.eq_ignore_ascii_case(PERSPECTIVE_DISTANCE_PROP) {
        Some((0, PERSPECTIVE_DISTANCE_MAX))
    } else if key.eq_ignore_ascii_case(PERSPECTIVE_STRENGTH_PROP) {
        Some((0, PERSPECTIVE_STRENGTH_MAX))
    } else if is_pin_property(key) {
        Some((-PIN_LIMIT, PIN_LIMIT))
    } else {
        None
    }
}

/// Spec 096 — a perspective property's value brought into its range: the nearest
/// whole number inside it. A value outside the range is clamped, never an error.
/// Text that is not a finite number answers `None` (the caller leaves it alone).
pub fn clamp_perspective_value(key: &str, text: &str) -> Option<i64> {
    let (lo, hi) = perspective_property_range(key)?;
    let n: f64 = text.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
    Some((n.round() as i64).clamp(lo, hi))
}

// ── Form events ─────────────────────────────────────────────────────────────────

/// The events the **form** itself supports, grouped by category (display order).
/// A handler binding is created lazily when the user first attaches code to one;
/// `onLoad` / `onClose` are pre-stubbed by `Form::new`. (Not all are wired into
/// the runtime/codegen yet — they are designable now, fired as support lands.)
pub const FORM_EVENT_GROUPS: &[(&str, &[&str])] = &[
    (
        "Lifecycle",
        &[
            "onCreate",
            "onInitialize",
            "onLoad",
            "onOpened",
            "onShow",
            "onHide",
            "onClose",
            // 037 R17 — a close attempt was refused because FormState is
            // Waiting (or a Sync child of this form is Waiting).
            "onCloseRejected",
            // 049 R26 — fired immediately before the form's storage is
            // released (a navigation-chain pop, a non-preserved sibling
            // replacement, a root-slot unwind). The teardown point: close
            // files, COMMIT, free resources. NEVER fired on a mere
            // swap-out — that is onDeactivate.
            "onDestroy",
        ],
    ),
    (
        "Activation & Focus",
        &[
            "onActivate",
            "onActivated",
            // 049 R26/R27 — in the shell, fired when the form's body leaves
            // the ContentPane while the form STAYS RESIDENT (it became an
            // ancestor, or was parked by PreservePreviousForm). Not a
            // teardown point: storage and menu handlers stay live.
            "onDeactivate",
            "onDeactivated",
            "onGotFocus",
            "onLostFocus",
        ],
    ),
    (
        "Window State",
        &[
            "onResize",
            "onResizing",
            "onMove",
            "onMoving",
            "onMinimize",
            "onMaximize",
            "onRestore",
            "onFullscreen",
            "onExitFullscreen",
            // 037 R14 — the ACTUAL fullscreen state changed (either
            // direction); read `me`'s FullScreen for the new value.
            "onFullScreenChanged",
            // 056 R47 — a responsive form's active breakpoint changed (read
            // `me`'s Breakpoint); after its new layout, before `onResize`.
            "onBreakpointChanged",
        ],
    ),
    (
        // Was "Layout & Painting" until the per-frame three (onLayout, onPaint,
        // onRepaint) were retired on 2026-09-06 — a group by that name holding
        // neither a layout nor a painting event is a label that lies.
        "Appearance",
        &[
            "onThemeChanged",
            "onDpiChanged",
        ],
    ),
    (
        "Mouse",
        &[
            "onClick",
            "onDoubleClick",
            "onMouseDown",
            "onMouseUp",
            "onMouseMove",
            "onMouseEnter",
            "onMouseLeave",
            "onMouseWheel",
            "onContextMenu",
        ],
    ),
    (
        "Touch & Pointer",
        &[
            "onPointerDown",
            "onPointerUp",
            "onPointerMove",
            "onPointerEnter",
            "onPointerLeave",
            "onPointerCancel",
            "onGesture",
        ],
    ),
    (
        "Scrolling",
        &[
            "onScroll",
            "onScrollStart",
            "onScrollEnd",
            "onHorizontalScroll",
            "onVerticalScroll",
        ],
    ),
    (
        "Drag & Drop",
        &["onDragEnter", "onDragLeave", "onDragOver", "onDrop"],
    ),
    ("Clipboard", &["onCut", "onCopy", "onPaste"]),
    (
        "System / OS",
        &[
            "onSystemColorChanged",
        ],
    ),
    (
        "Error Handling",
        &[
            "onUnhandledException",
            // WASM-016 R21 — the connection to the backend gave up after its three
            // attempts (WASM-003 R25). Raised by the web player on the form the
            // page started with; the desktop host does not raise it yet.
            "onBackendUnreachable",
            // WASM-014 R2 — the backend's `hello` was not ok: the application is older than the backend
            // (`warn`, still served) or too old/new to be served (`refused`). Raised on the main form;
            // `COBOL::"WS-VERSION" ( state message update-to )` reads what the backend said.
            "onBackendVersion",
            // WASM-014 R6 — a call's reply carried a warning (a deprecated program). Raised on the main
            // form; `COBOL::"WS-WARNING" ( message program )` reads it.
            "onBackendWarning",
            // WASM-014 R14 - a stream the form subscribed to (`COBOL::"WS-SUBSCRIBE"`) delivered an item, or ended.
            // Raised on the form that subscribed; `COBOL::"WS-STREAM-ITEM"` reads the item.
            "onStreamItem",
            "onStreamEnd",
            // WASM-011 R6 — the address named no form the application has (a
            // bookmark, a pasted link); raised on the main form with the address's
            // form name. Web only: a desktop window has no address.
            "onRouteNotFound",
            // WASM-011 R10 — the browser refused the window a standalone open
            // asked for (a call from a timer, after a wait); raised on the opener
            // with the form's name. Web only.
            "onPopupBlocked",
        ],
    ),
];

/// Flat iterator over every supported form event name (across all groups).
pub fn form_supported_events() -> impl Iterator<Item = &'static str> {
    FORM_EVENT_GROUPS
        .iter()
        .flat_map(|(_, evs)| evs.iter().copied())
}

// ── Control ───────────────────────────────────────────────────────────────────

/// A single visual (or non-visual) control on a form.
#[derive(Debug, Clone)]
pub struct Control {
    pub id: String,
    pub control_type: ControlType,
    pub rect: Rect,
    pub tab_order: u32,
    /// Z-order: higher = drawn on top. 0 = bottommost. Negative values allowed.
    pub z_order: i32,
    pub visible: bool,
    pub enabled: bool,
    pub properties: IndexMap<String, PropValue>,
    pub events: Vec<EventBinding>,
    pub children: Vec<Control>,
    /// Animation definitions for this control.
    pub animations: Vec<AnimationDef>,
    /// Id of the enclosing container control (`None` = a direct child of the
    /// form). The editor keeps controls in one flat list and derives nesting from
    /// this link; the `.cfrm` `<Children>` tree is (re)built from it at save
    /// (spec 012).
    pub parent: Option<String>,
    /// For a control whose `parent` is a `TabControl`: which tab page it belongs
    /// to, counting from 1 like `SelectedTab`. `None` otherwise.
    pub tab: Option<u32>,
    /// The layer this control sits in (spec 091 R3): the name of one of
    /// [`Form::layers`]. `None` — the default — is the base, the form as it was
    /// before layers; the `.cfrm` writes the attribute only when it is set, so
    /// a form with no layers is unchanged. Only a control with no `parent`
    /// carries a meaningful value: a control inside a container belongs to its
    /// container's layer (R8), read through [`Form::layer_of`]. A non-visual
    /// control has none (R47).
    pub layer: Option<String>,
}

/// Default `BackgroundColor` assigned to every new control. The glass renderer
/// treats a control still on this value as having *no* explicit background. For
/// the DataGrid (the one control with a solid grid background) this means the
/// grid stays translucent Liquid Glass until the user picks a colour, which then
/// paints solid beneath the frost. Kept as a named constant so `Control::new`
/// and the renderer's gate can never drift apart.
pub const DEFAULT_BACKGROUND_COLOR: &str = "#F0F0F0";

/// Default `ForegroundColor` assigned to every new control. A DataGrid still on
/// this value uses the subtle built-in grid-line colour; any other colour set in
/// the Appearance section becomes the grid-line colour. Named so `Control::new`
/// and the DataGrid renderer's gate can never drift apart.
pub const DEFAULT_FOREGROUND_COLOR: &str = "#FFFFFF";

/// A ProgressBar's seeded `BarColor`. Like [`DEFAULT_FOREGROUND_COLOR`], this
/// value means "the developer has not chosen": a bar still carrying it takes
/// the active theme's green, and only a different value is a real choice.
pub const DEFAULT_BAR_COLOR: &str = "#00AA00";

/// Default background of a NEW form — opaque graphite, the surface
/// [`DEFAULT_FOREGROUND_COLOR`] (white) was chosen to read against.
///
/// It used to be `00000000`: fully transparent, so the desktop showed through
/// and every control's legibility depended on whatever window or wallpaper was
/// behind the form. White default text was readable when the form opened over
/// a dark desktop and invisible when it opened over the IDE — the same build
/// appearing to work and then not, run to run, with nothing changed. A form's
/// appearance must be a property of the form. A developer who wants the glass
/// look lowers the alpha deliberately.
///
/// Only new forms are affected: the value is written into every `.cfrm` at
/// creation, so existing designs keep exactly what they have.
pub const DEFAULT_FORM_BACKGROUND_COLOR: &str = "#2E3138FF";

/// 049 — the default height of a SideMenu's footer pane, in points. Mirrors
/// the renderer's `sidebar::FOOTER_H`; both must agree or the Panel would be
/// pinned somewhere the rail does not paint.
pub const DEFAULT_SIDE_MENU_FOOTER_H: i32 = 72;

/// The default height of a SideMenu's header pane (the logo band), in points.
/// Mirrors the renderer's `sidebar::HEADER_H`, for the same reason as the
/// footer's: the model is not behind the `render` feature and the Panel below
/// the header has to be pinned where the rail paints it.
pub const DEFAULT_SIDE_MENU_HEADER_H: i32 = 120;

/// The breadcrumb frame's default height, in points — what a rail with no
/// `BreadcrumbHeight` is drawn at. Re-exported as `breadcrumb::HEIGHT`, which
/// is the name the renderer and its callers use; it lives here because the
/// model is not behind the `render` feature and the property default is.
pub const DEFAULT_BREADCRUMB_HEIGHT: f32 = 28.0;

/// The collapsed icon rail's default width, in points — what a SideMenu with
/// no `CollapsedWidth` collapses to on EVERY surface (the running shell's
/// pane, the designer canvas, the preview). Re-exported as
/// `sidebar::COLLAPSED_WIDTH`; it lives here because the model is not behind
/// the `render` feature and the property default is.
pub const SIDE_MENU_COLLAPSED_WIDTH: f32 = 48.0;

/// How a MenuBar decides its own width, in inspector order.
///
/// `Free` is the historical behaviour and the default: the bar is exactly as
/// wide as it was drawn. `Responsive` pins it to the form's full width and
/// keeps it there through a resize, which is what a menu bar is expected to do
/// (operator, 2026-09-06: "menubar is not stretching to occupy the host window
/// width \u2014 to not break existing forms make it optional through a property").
///
/// The first entry is the default, so a form saved before this property existed
/// reads as `Free` and does not move.
pub const MENU_BAR_STYLES: [&str; 2] = ["Free", "Responsive"];

/// The largest a form may be, in either direction — the designer's limit and
/// the running form's, one value so the two cannot disagree.
pub const FORM_MAX_SIZE: i32 = 8192;

/// The narrowest a collapsed rail may be. Below this an icon row has nothing
/// to fit in; `CollapsedWidth` values under it are raised to it, never obeyed.
pub const SIDE_MENU_MIN_COLLAPSED_WIDTH: f32 = 24.0;

/// The shortest a breadcrumb frame may be drawn, in points. Below this the
/// strip has no room for its own text and the sidebar's Open/Collapsed control
/// stops being a target anyone can hit; a height under it is read as "not set".
pub const MIN_BREADCRUMB_HEIGHT: f32 = 16.0;

/// Marks the Panel a SideMenu owns in its footer pane. A property rather than
/// an id convention, so the Panel survives being renamed.
pub const SIDE_MENU_FOOTER_PROP: &str = "IsSideMenuFooter";

/// The id of the Panel a SideMenu owns in its footer pane.
pub fn side_menu_footer_id(side_id: &str) -> String {
    format!("{side_id}-Footer")
}

/// The footer Panel of every SideMenu in `controls`, and everything the
/// developer dropped into it, by id.
///
/// A footer Panel belongs to the RAIL, not to the form's content area — which
/// is a distinction only the shell has to make, and it did not: in a shell the
/// rail is chrome drawn outside the ContentPane, so a footer control left in
/// the pane's list was slid over with the rest of the form and surfaced beside
/// the rail instead of inside it (operator, 2026-08-22, with the clock in his
/// footer landing on the content).
///
/// Membership is by ANCESTRY, not by one level of `parent`: a Panel inside the
/// footer Panel takes its children with it, however deep.
pub fn side_menu_footer_subtree(controls: &[Control]) -> Vec<String> {
    rail_panel_subtree(controls, Control::is_side_menu_footer)
}

/// Marks the Panel a SideMenu owns in its HEADER BAND — the band of controls
/// between the logo header and the menu rows (spec 066, Phase B). A property
/// rather than an id convention, so the Panel survives being renamed.
pub const SIDE_MENU_HEADER_PROP: &str = "IsSideMenuHeader";

/// The id of the Panel a SideMenu owns in its header band.
pub fn side_menu_header_id(side_id: &str) -> String {
    format!("{side_id}-Header")
}

/// The header band's Panel of every SideMenu in `controls`, and everything the
/// developer dropped into it, by id — the footer's rule, for the other band.
/// Like the footer it belongs to the RAIL: in a shell the rail is chrome drawn
/// outside the ContentPane, so these controls must not be slid over with the
/// content. Membership is by ancestry.
pub fn side_menu_header_subtree(controls: &[Control]) -> Vec<String> {
    rail_panel_subtree(controls, Control::is_side_menu_header)
}

/// The controls `is_root` accepts, and everything below them by `parent`, by id.
fn rail_panel_subtree(controls: &[Control], is_root: fn(&Control) -> bool) -> Vec<String> {
    let mut ids: Vec<String> = controls
        .iter()
        .filter(|c| is_root(c))
        .map(|c| c.id.clone())
        .collect();
    if ids.is_empty() {
        return ids;
    }
    // Walk outward until nothing new joins. A `parent` chain is shallow, and a
    // single pass over a list that is not ordered parent-first would miss a
    // grandchild listed before its parent.
    loop {
        let before = ids.len();
        for c in controls {
            let claimed = c
                .parent
                .as_deref()
                .map(|p| ids.iter().any(|id| id == p))
                .unwrap_or(false);
            if claimed && !ids.iter().any(|id| *id == c.id) {
                ids.push(c.id.clone());
            }
        }
        if ids.len() == before {
            return ids;
        }
    }
}

/// Default `FillColor` assigned to every new Shape — the legacy silver face. A
/// Shape still on this value takes its face from the Appearance **Back colour**
/// instead, so that section is not dead for Shapes; any other `FillColor` is an
/// explicit type-specific choice and wins. Named so `Control::new` and the
/// renderer's gate can never drift apart.
pub const DEFAULT_SHAPE_FILL_COLOR: &str = "#C0C0C0";

/// Are these the same property value?
///
/// Compared as [`PropValue`]s rather than through `as_str`, which returns `""`
/// for `Int` and `Bool` — so every numeric property looks equal to every other
/// through it, and a switch that used it wiped the developer's `CornerRadius`
/// believing the previous theme had written it. Colours are compared without
/// case, since `#E1E6F8FF` and `#e1e6f8ff` are one value.
fn prop_values_match(a: &PropValue, b: &PropValue) -> bool {
    match (a, b) {
        (PropValue::String(x), PropValue::String(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

/// The appearance properties a theme or glass style owns — and therefore the
/// only ones a theme switch may rewrite.
///
/// This is exactly the set the style appliers *write*, which is what makes
/// "no property left behind" true rather than aspirational: anything a switch
/// can stamp, a switch can un-stamp. Everything outside this list belongs to
/// the developer and a theme never touches it — captions and `Text`, `Items`
/// and `Value`, geometry and tab order, `Enabled`/`Visible`, event bindings,
/// data bindings, fonts. Appearance is the theme's; behaviour and content are
/// not (operator rule, 2026-08-21).
pub const THEME_OWNED_PROPS: &[&str] = &[
    "BackgroundColor",
    "ForegroundColor",
    "CornerRadius",
    // Stamped `None` by the neumorphic styles (operator ruling, 2026-09-02):
    // the register's relief IS the edge. Without it here, switching back to
    // Classic left every control borderless.
    "BorderStyle",
    "ShadowEnabled",
    "ShadowColor",
    "ShadowLightColor",
    "ShadowOpacity",
    "ShadowDirection",
    "ShadowDistance",
    "ShadowBlur",
    "ShadowBlurStrength",
    "BackgroundGradientEnabled",
    "BackgroundGradientStartColor",
    "BackgroundGradientEndColor",
    "BackgroundGradientDirection",
];

/// The appearance a theme stamps: one **base** every control takes, plus the
/// per-control-type **overrides** the theme's design calls for.
///
/// Spec 016 Q2. The shape is the operator's (2026-09-03), and it is what the
/// real themes need: Elegance is uniform across every control type, while
/// Neumorphic Light is not — a Button is raised with a gradient, a Label has no
/// shadow and a transparent ground, a TextBox is *sunken* (a negative
/// `ShadowBlurStrength`). A flat table cannot say "Labels have no shadow"; a
/// full per-type table is forty-three copies of one answer. Base plus
/// exceptions says both.
///
/// Only [`THEME_OWNED_PROPS`] belong here. Everything else is the developer's:
/// captions and `Text`, `Items` and `Value`, geometry, events, data bindings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeDefaults {

    /// Applied to every control that paints a face.
    #[serde(default)]
    pub base: std::collections::BTreeMap<String, PropValue>,
    /// Keyed by [`ControlType::as_str`]; each entry wins over `base` for that
    /// type, property by property.
    #[serde(default)]
    pub overrides: std::collections::BTreeMap<String, std::collections::BTreeMap<String, PropValue>>,
}

impl ThemeDefaults {
    /// What this table says a control of type `ct` should carry for `key`.
    ///
    /// An override wins **per property**, not wholesale: a theme that says
    /// "Labels have no shadow" is not also saying they have no corner radius.
    pub fn value_for(&self, ct: &ControlType, key: &str) -> Option<&PropValue> {
        self.overrides
            .get(ct.as_str())
            .and_then(|o| o.get(key))
            .or_else(|| self.base.get(key))
    }

    /// Whether the table says anything at all.
    pub fn is_empty(&self) -> bool {
        self.base.is_empty() && self.overrides.is_empty()
    }

    /// Stamp the table onto one control.
    ///
    /// Only onto a control that paints a face, and only [`THEME_OWNED_PROPS`]:
    /// a table is a theme, and a theme owns appearance and nothing else.
    pub fn apply_to(&self, ctrl: &mut Control) {
        if ctrl.control_type.is_non_visual() || matches!(ctrl.control_type, ControlType::Line) {
            return;
        }
        for key in THEME_OWNED_PROPS {
            if let Some(v) = self.value_for(&ctrl.control_type, key) {
                let v = v.clone();
                ctrl.set_prop(*key, v);
            }
        }
    }

    /// Harvest a table from a form the developer has styled by hand.
    ///
    /// The operator's way of authoring one (2026-09-03): *"create/adjust themes
    /// visually in a form and then apply to the theme"* — lay the look out on a
    /// real form, where you can see it, and read the numbers back off it.
    ///
    /// For each theme-owned property the value the **most** controls agree on
    /// becomes the base, and every type that disagrees becomes an override. A
    /// tie is broken by the [`THEME_OWNED_PROPS`] order of the control types as
    /// they appear in the form, so the same form always harvests the same
    /// table — a table that changed between two reads of one file would be
    /// impossible to review.
    ///
    /// Controls that paint no face are skipped: they carry appearance
    /// properties that nothing ever draws, and letting them vote would put a
    /// Timer's untouched seed into the theme.
    pub fn from_form(form: &Form) -> Self {
        let mut flat: Vec<(&ControlType, &Control)> = Vec::new();
        fn walk<'a>(cs: &'a [Control], out: &mut Vec<(&'a ControlType, &'a Control)>) {
            for c in cs {
                if !c.control_type.is_non_visual() && !matches!(c.control_type, ControlType::Line) {
                    out.push((&c.control_type, c));
                }
                walk(&c.children, out);
            }
        }
        walk(&form.controls, &mut flat);

        let mut base = std::collections::BTreeMap::new();
        let mut overrides: std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, PropValue>,
        > = std::collections::BTreeMap::new();

        for key in THEME_OWNED_PROPS {
            // What each control type says, in the order the types first appear.
            let mut per_type: Vec<(String, PropValue)> = Vec::new();
            for (ct, c) in &flat {
                let Some(v) = c.get_prop(key) else { continue };
                let name = ct.as_str().to_owned();
                if !per_type.iter().any(|(n, _)| *n == name) {
                    per_type.push((name, v.clone()));
                }
            }
            if per_type.is_empty() {
                continue;
            }
            // The value the most TYPES agree on — types, not controls, so a
            // form holding eleven Labels and one Button is not a theme made of
            // Labels.
            let mut winner: Option<(PropValue, usize)> = None;
            for (_, v) in &per_type {
                let n = per_type.iter().filter(|(_, o)| prop_values_match(o, v)).count();
                if winner.as_ref().map_or(true, |(_, best)| n > *best) {
                    winner = Some((v.clone(), n));
                }
            }
            let Some((agreed, _)) = winner else { continue };
            base.insert((*key).to_owned(), agreed.clone());
            for (name, v) in &per_type {
                if !prop_values_match(v, &agreed) {
                    overrides
                        .entry(name.clone())
                        .or_default()
                        .insert((*key).to_owned(), v.clone());
                }
            }
        }
        Self { base, overrides }
    }
}

pub const NEUMORPHIC_SURFACE_COLOR: &str = "#E1E6F8FF";

/// Form-level colours are stored **without** the leading `#`; control-level
/// ones keep it. Both spellings below are deliberate.
pub const NEUMORPHIC_FORM_BACKGROUND: &str = "EAEBEFFF";
/// Neumorphic Light seeds its controls with a South gradient, mirroring what
/// Neumorphic Dark already does — the flat `NEUMORPHIC_SURFACE_COLOR` stays as
/// the surface underneath, visible if the developer turns the gradient off.
pub const NEUMORPHIC_GRADIENT_START: &str = "#F8F8F8FF";
pub const NEUMORPHIC_GRADIENT_END: &str = "#DFE0E1FF";
pub const NEUMORPHIC_DARK_SURFACE_COLOR: &str = "#36383EFF";

/// Fully transparent — a control with no face of its own. `a == 0` is what
/// `paint::user_background_color` reads as "the developer set no background",
/// so this is the one spelling that means transparent everywhere.
pub const TRANSPARENT_COLOR: &str = "#00000000";

/// Corner radius every control takes under Neumorphic Light (operator ruling,
/// 2026-09-02). Was 15, which read as a pill on short controls.
pub const NEUMORPHIC_CORNER_RADIUS: i64 = 10;
pub const NEUMORPHIC_DARK_FORM_BACKGROUND: &str = "36383EFF";
pub const NEUMORPHIC_DARK_LIGHT_SHADOW: &str = "#4E4E4EFF";
pub const NEUMORPHIC_DARK_GRADIENT_START: &str = "#4E4E4EFF";
pub const NEUMORPHIC_DARK_GRADIENT_END: &str = "#000000FF";
/// The Spatial look (operator, 2026-10-04 — "the look of PowerDemo3's Buttons
/// example"): the Neumorphic Dark faces over a window of dim glass, the faces
/// of buttons and containers see-through at 70 % — in their COLOURS, not by
/// `Transparency`, which on a Panel fades everything inside it: a white bulb in
/// a card came out `#C1C1C1` (operator, 2026-10-04).
pub const SPATIAL_FACE_COLOR: &str = "#36383EB3";
pub const SPATIAL_FACE_GRADIENT_START: &str = "#4E4E4EB3";
pub const SPATIAL_FACE_GRADIENT_END: &str = "#000000B3";
pub const SPATIAL_FORM_BACKGROUND: &str = "40404008";
pub const SPATIAL_FORM_TRANSPARENCY: i64 = 50;

/// The `Transparency` a freshly dropped control starts with, 0–100.
///
/// Almost everything starts opaque. A **CheckBox** starts fully transparent:
/// it is a tick and a caption, not a card, and a painted face behind it only
/// fights whatever it was dropped onto — a GroupBox, a Panel, the form itself.
/// Air above and below a list row's text.
pub const LIST_ROW_PAD: f32 = 2.0;
/// The list's own inner margin, between its border and its rows.
pub const LIST_FRAME_PAD: f32 = 3.0;

/// One line of a control's own text, at its own font size.
pub fn text_line_height(ctrl: &Control) -> f32 {
    let fs = crate::layout::fonts::resolve_font_size(ctrl, 14.0, 4.0, 200.0);
    fs * 1.35
}

/// The smallest a control may be dragged to.
///
/// 8×8 for most things — but a ListBox that cannot show one line of its own
/// text is not a list, it is a sliver. The floor follows the control's own
/// `FontSize`, so raising the font raises the floor with it.
pub fn min_control_size(ctrl: &Control) -> (i32, i32) {
    match ctrl.control_type {
        ControlType::ListBox => {
            let h = text_line_height(ctrl) + LIST_ROW_PAD * 2.0 + LIST_FRAME_PAD * 2.0;
            (24, h.ceil() as i32)
        }
        _ => (8, 8),
    }
}

/// A Line control's two drawn endpoints, from its own rect `(x, y, w, h)` plus
/// `LineAngle`/`LineDirection` — the one formula both the renderer
/// (`cobolt_forms::paint`'s `CT::Line` block) and the Form Designer's
/// endpoint-drag handles read, so a drag handle can never land somewhere
/// other than where the line is actually painted.
///
/// `LineAngle` (degrees, 0 = horizontal, clockwise since form-space y grows
/// downward) wins when present: the segment is centred on the rect and as
/// long as the rect is wide, rotated about that centre. Otherwise the legacy
/// `LineDirection` presets stand in, so a form saved before free rotation
/// existed is unchanged: `"Vertical"` top-to-bottom, `"Diagonal"` the rect's
/// own corner-to-corner slope, anything else left-centre to right-centre.
///
/// Takes plain floats rather than a [`Rect`] because the renderer's rect has
/// already been offset and animation-scaled by the time it draws a Line —
/// this has to fit whatever rect each caller is actually working with.
pub fn line_endpoints(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    angle: Option<i64>,
    direction: &str,
) -> ((f32, f32), (f32, f32)) {
    if let Some(deg) = angle {
        let rad = (deg as f32).to_radians();
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        let half = w.max(1.0) * 0.5;
        let (dx, dy) = (rad.cos() * half, rad.sin() * half);
        ((cx - dx, cy - dy), (cx + dx, cy + dy))
    } else {
        match direction {
            "Vertical" => ((x, y), (x, y + h)),
            "Diagonal" => ((x, y), (x + w, y + h)),
            _ => ((x, y + h * 0.5), (x + w, y + h * 0.5)),
        }
    }
}

/// How close the pointer must come to a Line's segment to count as on it,
/// whatever the line's own thickness. A 1px hairline is impossible to hit
/// otherwise, and a slack this size is what every drawing tool gives a
/// zero-width path.
pub const LINE_HIT_SLACK: f32 = 5.0;

/// Distance from `(px, py)` to the segment `a`-`b`. Zero when the point is on
/// it, so a caller only has to compare against its own tolerance.
pub fn distance_to_segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (ax, ay) = a;
    let (bx, by) = b;
    let (vx, vy) = (bx - ax, by - ay);
    let len_sq = vx * vx + vy * vy;
    // A degenerate segment is a point.
    if len_sq <= f32::EPSILON {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    // Project onto the segment, clamped to its ends.
    let t = (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0);
    let (cx, cy) = (ax + t * vx, ay + t * vy);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// Is `(px, py)` ON the line a control with this rect actually draws?
///
/// A Line's rect is axis-aligned and does NOT turn with `LineAngle`: rotate a
/// 200x4 line to vertical and it is painted straight down while its rect is
/// still a thin horizontal strip. Hit-testing the rect therefore asked the
/// pointer to be somewhere the line is not, which is why a rotated line was
/// almost unselectable (operator, 2026-09-06: "we cannot click anywhere in the
/// line, but in its frame which can be thin since the line can rotate freely,
/// but the frame remains still").
///
/// This asks the only question that matters: is the pointer near the segment
/// [`line_endpoints`] draws? Half the stroke plus [`LINE_HIT_SLACK`], so a
/// thick line is grabbable across its whole width and a hairline is still
/// grabbable at all.
#[allow(clippy::too_many_arguments)]
pub fn line_contains_point(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    angle: Option<i64>,
    direction: &str,
    thickness: f32,
    px: f32,
    py: f32,
) -> bool {
    let (a, b) = line_endpoints(x, y, w, h, angle, direction);
    let reach = thickness.max(1.0) * 0.5 + LINE_HIT_SLACK;
    distance_to_segment(px, py, a, b) <= reach
}

pub fn default_transparency(control_type: &ControlType) -> i64 {
    match control_type {
        ControlType::CheckBox => 100,
        _ => 0,
    }
}

/// A control's `Transparency` (0 = opaque … 100 = invisible).
///
/// Falls back to the legacy `Opacity` (which ran the other way) so a form saved
/// before the rename still reads correctly even if it was never migrated.
pub fn transparency_of(ctrl: &Control) -> i64 {
    if let Some(v) = ctrl.get_prop("Transparency") {
        return v.as_i64().clamp(0, 100);
    }
    if let Some(v) = ctrl.get_prop("Opacity") {
        return (100 - v.as_i64().clamp(0, 100)).clamp(0, 100);
    }
    default_transparency(&ctrl.control_type)
}

/// A control's transparency as the alpha multiplier the painters want:
/// `1.0` fully opaque, `0.0` invisible.
pub fn alpha_multiplier(ctrl: &Control) -> f32 {
    1.0 - (transparency_of(ctrl) as f32 / 100.0)
}

/// Rewrite a control loaded from a pre-rename form: `Opacity` becomes its
/// complement in `Transparency`, and the old key is dropped.
///
/// Only fires when the file actually carried `Opacity` and no `Transparency`,
/// so a form saved by a newer build is left exactly as it is. Without this a
/// control saved at `Opacity = 40` would silently come back fully opaque, since
/// the seeded `Transparency` default would answer first.
pub fn migrate_legacy_opacity(ctrl: &mut Control) {
    let Some(old) = ctrl.get_prop("Opacity").map(|v| v.as_i64()) else {
        return;
    };
    if ctrl.get_prop("Transparency").is_some() {
        // Both present: the file is newer than the rename and simply still
        // carries the old key. Transparency wins; drop the stale one.
        ctrl.properties.shift_remove("Opacity");
        return;
    }
    ctrl.set_prop(
        "Transparency",
        PropValue::Int((100 - old.clamp(0, 100)).clamp(0, 100)),
    );
    ctrl.properties.shift_remove("Opacity");
}

/// `CornerRadius`/`BorderStyle` for every control that paints a face — the
/// one place both `Control::new` (a brand new control) and `xml::load_form`'s
/// `seed_missing_props` (an already-saved one) get this from, so the two can
/// never drift apart again.
///
/// They already had: `Control::new` seeded both properties correctly from the
/// day spec 016/6c64c80 landed, but `seed_missing_props` — the load-time
/// backfill for a control saved BEFORE that seed existed — was never taught
/// the same boundary, so any Label (or other control) already sitting in a
/// saved `.cfrm` kept no `CornerRadius` at all: `Control::new` never runs for
/// a control loaded from disk, so its own fix never reached one. Only a
/// freshly re-created control ever benefited — a saved project's *existing*
/// controls, which is nearly all of them, did not (operator, 2026-09-03:
/// "your merge once again removed the radius corner from labels" — it had
/// not been removed; it had simply never arrived).
///
/// Unified corner radius on every bordered visual control (spec 016).
/// Canonical key `CornerRadius`; the renderer also reads the legacy
/// container `BorderRadius` as an alias. Default preserves each control's
/// current look (Button 3, charts 8, everything else 0).
pub(crate) fn seed_theme_owned_appearance(
    control_type: &ControlType,
    props: &mut IndexMap<String, PropValue>,
) {
    let corner_default: Option<i64> = match control_type {
        ControlType::Button => Some(3),
        ControlType::BarChart
        | ControlType::LineChart
        | ControlType::PieChart
        | ControlType::AreaChart
        | ControlType::ScatterChart
        | ControlType::DonutChart
        | ControlType::RadarChart => Some(8),
        // A deliberate choice, not the old look (operator, 2026-08-16):
        // the bar's artwork was hard-wired to a 2 px round, so once
        // `CornerRadius` actually reached the paint a seeded 0 would have
        // squared off every existing bar. 10 rounds it properly.
        ControlType::ProgressBar => Some(10),
        ControlType::TextBox
        | ControlType::ComboBox
        | ControlType::ListBox
        | ControlType::TreeView
        | ControlType::PictureBox
        | ControlType::DataGrid
        | ControlType::NumericUpDown
        | ControlType::DateTimePicker
        | ControlType::Slider
        | ControlType::Shape
        | ControlType::CheckBox
        | ControlType::RadioButton
        | ControlType::GroupBox
        | ControlType::Panel
        | ControlType::TabControl
        | ControlType::Switch
        | ControlType::FileDropZone
        // Spec 016 Q4, settled by the operator 2026-09-03: the bars are IN.
        //
        // Q4's recommendation excluded them, and Label, for having "no real
        // frame". That reasoning had already failed once — a Label kept
        // losing its corner radius because the property was never seeded,
        // and the fix was to seed it. A bar has a frame like anything else;
        // at `Transparency = 100` that frame is invisible, not absent, and
        // its corners stay meaningful. Seeded 0, so no existing bar changes
        // shape — the row simply exists, and can be set.
        | ControlType::MenuBar
        | ControlType::ToolBar
        | ControlType::StatusBar => Some(0),
        _ => None,
    };

    // A legacy `BorderRadius` (pre-spec-016 container files) already answers
    // `corner_radius()`'s own `.or_else` fallback — backfilling a fresh
    // `CornerRadius` alongside it would shadow the developer's real value
    // with 0, since the canonical key is checked first. Absent BOTH is the
    // only case that means "never had either."
    let has_legacy_alias = props.contains_key("BorderRadius");
    if let Some(d) = corner_default {
        if !has_legacy_alias {
            props
                .entry("CornerRadius".to_owned())
                .or_insert(PropValue::Int(d));
        }
    }

    // ── Every control that paints a face seeds every theme-owned property ──
    //
    // This is what makes `reset_theme_owned_props`'s "no seed" branch
    // unreachable, and with it the whole property-removal class: a reset
    // can only put a property back to what a NEW control carries, so a
    // property no control seeds could never be put back at all. It was
    // already made harmless in 1.63.15 (it leaves the value alone rather
    // than removing the row); this is the lasting answer the operator asked
    // for — spec 016 Q2's theme-defaults table.
    //
    // Both seeds are the value a BRAND NEW control of this type carries, so
    // nothing changes shape. The row simply exists, which is the whole point:
    // the inspector shows a row only for a property that is present.
    //
    // `BorderStyle` used to be seeded flat `"Single"` here — the renderer's
    // own fallback when the property is absent. That was wrong for every
    // control whose `Control::new` seeds `"None"` instead (Switch, Label,
    // CheckBox, RadioButton, PictureBox, Animator, ToolBar): once 1.63.36
    // ran this function on LOAD as well, an already-saved one came back from
    // disk carrying a border it had never been given. On a Switch that is
    // visible immediately — 1.63.35 had just taught it to stroke its own
    // pill — so every existing switch grew a white rim (operator screenshots,
    // 2026-09-03: "if anything it got worse"). `border_style_default` is the
    // one table both boundaries read.
    //
    // The boundary is "paints a face". A non-visual control renders NOTHING
    // at run time (its designer chip is a tray badge, not a control face)
    // and a Line is a stroke with no frame to border or round — giving
    // either an appearance row would be noise, not completeness. That is
    // not the "no real frame" reasoning spec 016 Q4 threw out: a Label and
    // the bars have faces and were excluded for how they LOOK by default.
    if !control_type.is_non_visual() && !matches!(control_type, ControlType::Line) {
        if !has_legacy_alias {
            props
                .entry("CornerRadius".to_owned())
                .or_insert(PropValue::Int(0));
        }
        props
            .entry("BorderStyle".to_owned())
            .or_insert(PropValue::String(border_style_default(control_type).into()));
    }
}

/// The `BorderStyle` a brand new control of this type is seeded with.
///
/// `Control::new`'s own per-type arms are the origin of these values; this is
/// the same table, read by the load-time backfill so a control coming off disk
/// gets what a freshly dropped one gets. `every_control_types_seeded_border_style_matches`
/// asserts the two agree for every type in [`ControlType::ALL`], so they cannot
/// drift the way the flat `"Single"` default did.
/// 056 — the layout properties a control carries, from the one defaults table
/// (`layout::defaults`), and the migration of the pre-056 canvas drag-lock.
///
/// One function for both boundaries — `Control::new` and the loader's
/// `seed_missing_props` — so a control made in the designer and one read from
/// a file cannot disagree (R35, the `seed_theme_owned_appearance` pattern).
///
/// Migration (R35): `Anchor` used to be a BOOLEAN drag-lock. A boolean or
/// integer `Anchor` becomes `Locked` and leaves `Anchor` to carry edges only; a
/// string that is a valid edge set (`"Top,Left"`, present in real forms) is
/// kept as edges; any other string is dropped and the type's default edges
/// take its place. Nothing is added that is not absent, so a value the
/// developer set is never replaced.
pub(crate) fn seed_layout_props(ct: &ControlType, props: &mut IndexMap<String, PropValue>) {
    let has = |props: &IndexMap<String, PropValue>, key: &str| {
        props.keys().any(|k| k.eq_ignore_ascii_case(key))
    };
    if let Some(key) = props.keys().find(|k| k.eq_ignore_ascii_case("Anchor")).cloned() {
        let lock = match &props[&key] {
            PropValue::Bool(b) => Some(*b),
            PropValue::Int(n) => Some(*n != 0),
            PropValue::String(s) if !is_edge_set(s) => {
                props.shift_remove(&key);
                None
            }
            PropValue::String(_) => None,
        };
        if let Some(lock) = lock {
            props.shift_remove(&key);
            if !has(props, "Locked") {
                props.insert("Locked".into(), PropValue::Bool(lock));
            }
        }
    }
    if !has(props, "Locked") {
        props.insert("Locked".into(), PropValue::Bool(crate::layout::defaults::LOCKED));
    }
    if ct.is_non_visual() {
        return;
    }
    let mut defaults = crate::layout::defaults::item_defaults(ct);
    if matches!(ct, ControlType::Panel | ControlType::GroupBox | ControlType::TabControl) {
        defaults.extend(crate::layout::defaults::container_defaults());
    }
    for (k, v) in defaults {
        if !has(props, k) {
            props.insert(k.into(), v);
        }
    }
}

/// Every word of `s` is one of `Top`, `Bottom`, `Left`, `Right` (any case);
/// the empty set counts.
fn is_edge_set(s: &str) -> bool {
    s.split(',')
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .all(|w| matches!(w.as_str(), "top" | "bottom" | "left" | "right"))
}

/// Default fill of a Flat GroupBox caption box.
pub const GROUPBOX_CAPTION_BACK_COLOR: &str = "#2C6FD2";
/// Default ends of a Gradient GroupBox caption box.
pub const GROUPBOX_CAPTION_GRADIENT_START: &str = "#4A8FE8";
pub const GROUPBOX_CAPTION_GRADIENT_END: &str = "#1F4F9A";
/// Default space between a caption's text and its box, in pixels.
pub const GROUPBOX_CAPTION_PADDING: i64 = 4;

/// The GroupBox caption-box properties and their defaults — the one list both
/// `Control::new` and the loader's backfill read, so the two cannot drift.
pub fn groupbox_caption_defaults() -> Vec<(&'static str, PropValue)> {
    let s = |v: &str| PropValue::String(v.to_owned());
    vec![
        ("CaptionBackgroundStyle", s("None")),
        ("CaptionBackColor", s(GROUPBOX_CAPTION_BACK_COLOR)),
        ("CaptionGradientStart", s(GROUPBOX_CAPTION_GRADIENT_START)),
        ("CaptionGradientEnd", s(GROUPBOX_CAPTION_GRADIENT_END)),
        ("CaptionGradientDirection", s("South")),
        ("CaptionShape", s("Rectangle")),
        ("CaptionSize", s("Text")),
        ("CaptionPadding", PropValue::Int(GROUPBOX_CAPTION_PADDING)),
        // Empty follows `CaptionPadding`: the sides take it whole, the top
        // and bottom half of it each.
        ("CaptionPaddingHorizontal", s("")),
        ("CaptionPaddingVertical", s("")),
        ("CaptionAlignment", s("Auto")),
    ]
}

pub(crate) fn border_style_default(control_type: &ControlType) -> &'static str {
    match control_type {
        ControlType::TextBox => "Fixed3D",
        // Controls that paint their own complete face, or none at all: a rim
        // around them is a second outline the developer never asked for.
        ControlType::Label
        | ControlType::Hyperlink
        | ControlType::CheckBox
        | ControlType::RadioButton
        | ControlType::PictureBox
        | ControlType::Animator
        | ControlType::ToolBar
        | ControlType::Switch => "None",
        _ => "Single",
    }
}

impl Control {
    pub fn new(id: impl Into<String>, control_type: ControlType, x: i32, y: i32) -> Self {
        let (w, h) = control_type.default_size();
        let mut props = IndexMap::new();

        let id_str = id.into();
        // Controls whose control intrinsically shows a text label.
        let has_caption = matches!(
            control_type,
            ControlType::Label
                | ControlType::Hyperlink
                | ControlType::Button
                | ControlType::CheckBox
                | ControlType::RadioButton
        );
        if has_caption {
            props.insert("Caption".to_owned(), PropValue::from(id_str.clone()));
        }

        // ── Universal appearance props ─────────────────────────────────────────
        props.insert(
            "BackgroundColor".into(),
            PropValue::String(DEFAULT_BACKGROUND_COLOR.into()),
        );
        props.insert("BackgroundGradientEnabled".into(), PropValue::Bool(false));
        props.insert(
            "BackgroundGradientStartColor".into(),
            PropValue::String(DEFAULT_BACKGROUND_COLOR.into()),
        );
        props.insert(
            "BackgroundGradientEndColor".into(),
            PropValue::String("#C8D0DC".into()),
        );
        props.insert(
            "BackgroundGradientDirection".into(),
            PropValue::String("South".into()),
        );
        props.insert(
            "ForegroundColor".into(),
            PropValue::String(DEFAULT_FOREGROUND_COLOR.into()),
        );
        props.insert("FontName".into(), PropValue::String("Arial".into()));
        props.insert("FontSize".into(), PropValue::Int(14));
        props.insert("Bold".into(), PropValue::Bool(false));
        props.insert("Italic".into(), PropValue::Bool(false));
        props.insert("Underline".into(), PropValue::Bool(false));
        props.insert("Strikethrough".into(), PropValue::Bool(false));

        // ── Layout & behaviour ────────────────────────────────────────────────
        props.insert("Tooltip".into(), PropValue::String("".into()));
        props.insert("Cursor".into(), PropValue::String("Default".into()));
        // How long the pointer must rest on the control before onHoverEnter
        // fires (was a hardcoded 200 ms).
        props.insert("HoverDelayMs".into(), PropValue::Int(200));
        props.insert("Padding".into(), PropValue::Int(0));
        // How much of what is BEHIND the control shows through, 0–100:
        // 0 = opaque, 100 = the control's own face is not painted at all and
        // the form (or whatever control sits under it) shows in full. This
        // replaced `Opacity`, which ran the other way round and read as a
        // double negative every time transparency was what you actually wanted.
        // Forms saved with `Opacity` are migrated on load — see
        // [`migrate_legacy_opacity`].
        props.insert(
            "Transparency".into(),
            PropValue::Int(default_transparency(&control_type)),
        );

        // ── Drop shadow ───────────────────────────────────────────────────────
        props.insert("ShadowEnabled".into(), PropValue::Bool(false));
        props.insert("ShadowOpacity".into(), PropValue::Int(6)); // 0-100 %
        props.insert("ShadowColor".into(), PropValue::String("#000000".into()));
        props.insert(
            "ShadowLightColor".into(),
            PropValue::String("#FFFFFFFF".into()),
        );
        props.insert(
            "ShadowDirection".into(),
            PropValue::String("SouthEast".into()),
        ); // N/NE/E/SE/S/SW/W/NW
        props.insert("ShadowDistance".into(), PropValue::Int(7)); // px
        props.insert("ShadowBlur".into(), PropValue::Bool(true)); // enable soft-blur falloff
        props.insert("ShadowBlurStrength".into(), PropValue::Int(8)); // 0-20, blur radius in layers

        // ── Identification ────────────────────────────────────────────────────
        props.insert("ZOrder".into(), PropValue::Int(0));

        // ── Data binding ──────────────────────────────────────────────────────
        // Not a property: a control is bound through the FORM's bindings (the
        // Data Binding panel, `Form::data_bindings`). `DataItem` / `DataFormat`
        // were seeded here and read by nothing on any surface (property audit,
        // 2026-09-25); a form that still carries them loads them untouched.

        // ── Keyboard: Enter moves to the next control, like Tab ────────────────
        // See `Control::enter_as_tab` for who honours it.
        if control_type.supports_enter_as_tab() {
            props.insert("EnterAsTab".into(), PropValue::Bool(true));
        }

        // ── Type-specific props ────────────────────────────────────────────────
        match &control_type {
            ControlType::TextBox => {
                props.insert("Text".into(), PropValue::String("".into()));
                // Filling the box to its length acts as Enter — see
                // `Control::auto_enter`.
                props.insert("AutoEnter".into(), PropValue::Bool(false));
                props.insert("HintText".into(), PropValue::String("".into()));
                props.insert("TextAlignment".into(), PropValue::String("Left".into()));
                props.insert(
                    "VerticalAlignment".into(),
                    PropValue::String("Middle".into()),
                );
                props.insert("InnerPadding".into(), PropValue::Int(3));
                props.insert("MaximumLength".into(), PropValue::Int(0));
                // The COBOL PICTURE the box's contents obey. Empty means "not
                // set": the effective picture is then derived from
                // `MaximumLength`, so a `.cfrm` written before this property
                // existed behaves exactly as it did. See
                // `Control::effective_picture`.
                props.insert("Picture".into(), PropValue::String("".into()));
                props.insert("Multiline".into(), PropValue::Bool(false));
                props.insert("PasswordCharacter".into(), PropValue::String("".into()));
                props.insert("ReadOnly".into(), PropValue::Bool(false));
                props.insert("ScrollBars".into(), PropValue::String("None".into()));
                props.insert("WordWrap".into(), PropValue::Bool(true));
                props.insert("BorderStyle".into(), PropValue::String("Fixed3D".into()));
                props.insert("BorderColor".into(), PropValue::String("#AAAAAA".into()));
            }
            ControlType::Label => {
                // Seeded so the property EXISTS. `themed_corner_radius` already
                // documents "`Control::new` seeds CornerRadius on every bordered
                // control … everything else 0", and a Label was the exception
                // that made the sentence false.
                //
                // The consequence was not cosmetic: the inspector shows the row
                // only when the property is present, and `CornerRadius` is
                // theme-owned — so a theme switch reset it to the Label's seed,
                // found none, and REMOVED it. The row appeared only while some
                // theme happened to have stamped a value, and vanished at the
                // next switch (operator: "Label has lost (again) the corner
                // radius property", 2026-09-02).
                //
                // Zero is the value `themed_corner_radius` already uses for a
                // Label, so nothing renders differently; the property simply
                // stops disappearing.
                props.insert("CornerRadius".into(), PropValue::Int(0));
                props.insert("TextAlignment".into(), PropValue::String("Left".into()));
                props.insert(
                    "VerticalAlignment".into(),
                    PropValue::String("Middle".into()),
                );
                props.insert("WordWrap".into(), PropValue::Bool(false));
                props.insert("AutoSize".into(), PropValue::Bool(false));
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
            }
            // WASM-006 — the Label's seeds, the hand cursor (R2; the developer may pick another) and
            // every `<a>` capability as a property (R3) — **no `Ping`** (operator, 2026-10-20). The
            // state colours are empty: the theme's link colours ([`crate::hyperlink::link_colors`]).
            ControlType::Hyperlink => {
                props.insert("CornerRadius".into(), PropValue::Int(0));
                props.insert("TextAlignment".into(), PropValue::String("Left".into()));
                props.insert(
                    "VerticalAlignment".into(),
                    PropValue::String("Middle".into()),
                );
                props.insert("WordWrap".into(), PropValue::Bool(false));
                props.insert("AutoSize".into(), PropValue::Bool(false));
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("Cursor".into(), PropValue::String("Hand".into()));
                for (k, v) in crate::hyperlink::SEEDS {
                    props.insert((*k).into(), PropValue::String((*v).into()));
                }
            }
            // WASM-009 — the flow, the screens the developer keeps (all on), reCAPTCHA, and every
            // text empty: empty is the default in the application's language (`auth_texts`).
            ControlType::Authentication => {
                for (k, v) in crate::authentication::SEEDS {
                    props.insert((*k).into(), PropValue::String((*v).into()));
                }
                for k in crate::authentication::SCREEN_FLAGS {
                    props.insert((*k).into(), PropValue::Bool(true));
                }
                for k in crate::authentication::TEXT_PROPS {
                    props.insert((*k).into(), PropValue::String(String::new()));
                }
            }
            // WASM-018 R1 - the canvases' properties; Width and Height are the control's own geometry.
            ControlType::Canvas2D | ControlType::Canvas3D => {
                let seeds = if control_type == ControlType::Canvas3D {
                    crate::graphics_controls::CANVAS3D_SEEDS
                } else {
                    crate::graphics_controls::CANVAS2D_SEEDS
                };
                for (k, v) in seeds {
                    // A whole number is held as an Int - the type a `.cfrm` load gives it back.
                    let value = match v.parse::<i64>() {
                        Ok(n) => PropValue::Int(n),
                        Err(_) => PropValue::String((*v).into()),
                    };
                    props.insert((*k).into(), value);
                }
            }
            ControlType::CheckBox | ControlType::RadioButton => {
                // A radio is SELECTED, a check box is CHECKED — one seeded key
                // each, so the property grid shows a radio the name that is
                // actually its own (operator, 2026-08-31).
                props.insert(
                    selection_property(&control_type).into(),
                    PropValue::Bool(false),
                );
                // Only radios group: check boxes are independent by nature, and
                // a GroupName on one did nothing (property audit, 2026-09-25).
                if matches!(control_type, ControlType::RadioButton) {
                    props.insert("GroupName".into(), PropValue::String("".into()));
                }
                props.insert("CheckAlignment".into(), PropValue::String("Left".into()));
                props.insert("CheckColor".into(), PropValue::String("#0078D7".into()));
                // 0-100: how much of the check glyph's own box the checkmark
                // stroke fills. A CheckBox's only: a radio's circle is filled
                // whole when selected (operator, 2026-08-22), so there is no
                // mark to size, and a CheckSize on a radio did nothing.
                if matches!(control_type, ControlType::CheckBox) {
                    props.insert("CheckSize".into(), PropValue::Int(70));
                }
                // Points between the box (or circle) and the caption — the 6
                // the painter always used.
                props.insert("CheckSpacing".into(), PropValue::Int(6));
                // The frame around the WHOLE control, not the check glyph — the
                // glyph is drawn by the CheckBox branch of `draw_control` and is
                // governed by CheckColor/CheckSize. `None` like Label, the
                // closest analogue: a checkbox is a glyph plus a caption, not a
                // surface. Absent these keys `draw_control` fell back to
                // "Single"/1px and boxed every checkbox with nothing able to
                // turn it off (operator, 2026-08-01).
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderColor".into(), PropValue::String("#8C8CA0".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // The tick box / selection circle is a surface of its own, with
                // its own colour and its own rim. `BackgroundColor` is the
                // FRAME's, as on every other control; before these existed one
                // property had to answer for both surfaces and was visible on
                // neither (operator, 2026-08-22).
                //
                // `CheckBoxColor` is seeded EMPTY — "not chosen", so the active
                // theme keeps painting the box — rather than carrying a sentinel
                // colour, which would make white unpickable. The border is seeded
                // `None` for the same reason: the theme's own rim stands until
                // the developer asks for one.
                props.insert("CheckBoxColor".into(), PropValue::String("".into()));
                props.insert("CheckBoxBorderStyle".into(), PropValue::String("None".into()));
                props.insert("CheckBoxBorderColor".into(), PropValue::String("#8C8CA0".into()));
                props.insert("CheckBoxBorderWidth".into(), PropValue::Int(1));
            }
            ControlType::PictureBox => {
                props.insert("ImagePath".into(), PropValue::String("".into()));
                props.insert("SizeMode".into(), PropValue::String("Normal".into()));
                props.insert(
                    "ImageAlignment".into(),
                    PropValue::String("MiddleCenter".into()),
                );
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                // When false, the surrounding frame/background is not drawn — only
                // the image shows (transparent PNG areas reveal what's behind).
                // A new image starts frameless (operator, 2026-10-01); a saved
                // form that does not state it still paints its frame.
                props.insert("ShowFrame".into(), PropValue::Bool(false));
            }
            ControlType::Animator => {
                // Plays an animated image (GIF / WebP / APNG) or a still image.
                props.insert("Source".into(), PropValue::String("".into()));
                props.insert("AutoPlay".into(), PropValue::Bool(true));
                props.insert("Loop".into(), PropValue::Bool(true));
                props.insert("SizeMode".into(), PropValue::String("Fit".into()));
                props.insert(
                    "BackgroundColor".into(),
                    PropValue::String("#00000000".into()),
                );
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
            }
            ControlType::ProgressBar => {
                props.insert("Minimum".into(), PropValue::Int(0));
                props.insert("Maximum".into(), PropValue::Int(100));
                props.insert("Value".into(), PropValue::Int(0));
                props.insert("BarColor".into(), PropValue::String(DEFAULT_BAR_COLOR.into()));
                props.insert("Orientation".into(), PropValue::String("Horizontal".into()));
                props.insert("Style".into(), PropValue::String("Continuous".into()));
                // How long one block is under `Style = Blocks`, along the axis
                // the bar travels. 0 = automatic: sized from the bar's own
                // thickness, so a tall bar gets long blocks and a thin one short.
                props.insert("BlockSize".into(), PropValue::Int(0));
                props.insert("ShowValue".into(), PropValue::Bool(false));
                // The frame was painted from constants no property could reach.
                // These three keep the bar looking exactly as it did while
                // putting it in the developer's hands, as on every other
                // bordered control.
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderColor".into(), PropValue::String("#8C8CA0".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
            }
            ControlType::ListBox => {
                props.insert("Items".into(), PropValue::String("".into()));
                // A text file the list reads its items from as the form opens.
                props.insert(crate::items_file::ITEMS_FILE.into(), PropValue::String("".into()));
                props.insert("SelectedIndex".into(), PropValue::Int(0)); // 1-based; 0 = none
                props.insert("MultiSelect".into(), PropValue::Bool(false));
                // The two selections a list carries: `Value`/`SelectedIndex` is
                // the ACTIVE row (the one the cursor is on, fully highlighted),
                // `SelectedItems` the set the user built with Ctrl/Cmd, drawn
                // in a dimmed version of the same highlight. `CheckedItems` is
                // separate again — the ticked set, in any order and with gaps.
                props.insert("SelectedItems".into(), PropValue::String("".into()));
                props.insert("ShowCheckBoxes".into(), PropValue::Bool(false));
                props.insert("CheckedItems".into(), PropValue::String("".into()));
                props.insert("Sorted".into(), PropValue::Bool(false));
                // The colours those two selections are drawn in. EMPTY means
                // "the developer has not chosen": the active row takes the
                // theme's own selection colour, and the rest of the set takes
                // that colour half lit — exactly what a list drew before these
                // properties existed, so an old form is unchanged.
                //
                // Empty rather than a seeded hex sentinel (the `BarColor` rule)
                // because a highlight IS a blue: any hex chosen as the sentinel
                // is one a developer might legitimately pick, and picking it
                // would silently mean "unset".
                props.insert("ActiveItemColor".into(), PropValue::String("".into()));
                props.insert("SelectedItemsColor".into(), PropValue::String("".into()));
                // The highlighted item's TEXT. Empty keeps what the control has
                // always done — `caret_color` holds ForegroundColor to 4.5:1 on
                // the band and falls to black or white when it cannot — so an
                // existing form is unchanged. It exists because that floor was
                // the developer's ONLY option: the band was theirs to choose and
                // the ink on it was not (operator, 2026-09-08).
                props.insert("ActiveItemTextColor".into(), PropValue::String("".into()));
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
            }
            ControlType::ComboBox => {
                props.insert("Items".into(), PropValue::String("".into()));
                // A text file the list reads its items from as the form opens.
                props.insert(crate::items_file::ITEMS_FILE.into(), PropValue::String("".into()));
                props.insert("SelectedIndex".into(), PropValue::Int(0)); // 1-based; 0 = none
                props.insert("Sorted".into(), PropValue::Bool(false));
                // The two highlights the OPEN dropdown draws, on the same
                // empty-means-unchosen rule as the ListBox's: the selected item
                // (`ActiveItemColor`, the same property name it carries there,
                // for the same thing) and the item the pointer is over.
                //
                // A ComboBox has no `SelectedItems` — one item is selected, or
                // none — so the list's second selection colour has no meaning
                // here and is not offered. Its second HIGHLIGHT is the hover,
                // which was equally hardcoded.
                //
                // Left empty each falls back to the constant the popup always
                // painted, not to the theme: unlike a list's, these two were
                // never theme-derived, and "unset" has to mean "what it drew
                // before".
                props.insert("ActiveItemColor".into(), PropValue::String("".into()));
                props.insert("HoverItemColor".into(), PropValue::String("".into()));
                props.insert("DropDownStyle".into(), PropValue::String("DropDown".into()));
                props.insert("DropDownHeight".into(), PropValue::Int(200));
                props.insert("Editable".into(), PropValue::Bool(true));
            }
            ControlType::Button => {
                props.insert("IsDefault".into(), PropValue::Bool(false));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                props.insert("IconPath".into(), PropValue::String("".into()));
                props.insert("IconAlignment".into(), PropValue::String("Left".into()));
                props.insert("IconPadding".into(), PropValue::Int(10));
                props.insert("IconSize".into(), PropValue::String("32".into()));
                props.insert(
                    "TextAlignment".into(),
                    PropValue::String("MiddleCenter".into()),
                );
            }
            ControlType::Panel => {
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // Container behaviour (spec 012): rounded corners + clip radius,
                // and optional auto-scroll of overflowing children.
                props.insert("HScroll".into(), PropValue::Bool(false));
                props.insert("VScroll".into(), PropValue::Bool(false));
                // Panel shares the same visual model as GroupBox (minus caption).
                props.insert("HideBackground".into(), PropValue::Bool(false));
                // Spec 090 — a card that can take the room of its siblings.
                props.insert("Expandable".into(), PropValue::Bool(false));
                props.insert("Expanded".into(), PropValue::Bool(false));
            }
            ControlType::GroupBox => {
                props.insert("Caption".into(), PropValue::String(String::new()));
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // Container behaviour (spec 012).
                props.insert("HScroll".into(), PropValue::Bool(false));
                props.insert("VScroll".into(), PropValue::Bool(false));
                // Project-scoped composite-control marker (spec 020). Empty for
                // normal GroupBoxes; deployed User Controls store the definition
                // name here.
                props.insert("UserControl".into(), PropValue::String("".into()));

                // ── Visual appearance (spec 015, Phase 1) ──────────────────────
                // Hide the caption text but stay a container; hide the box
                // fill/border while keeping children visible (cf. chart
                // HideBackground); optional directional background gradient.
                props.insert("HideCaption".into(), PropValue::Bool(false));
                props.insert("CaptionEnabled".into(), PropValue::Bool(true));
                // Caption box styles. `None` keeps the classic legend on the
                // border, so every existing GroupBox looks exactly as before.
                for (k, v) in groupbox_caption_defaults() {
                    props.insert(k.into(), v);
                }
                props.insert("HideBackground".into(), PropValue::Bool(false));
                // Spec 090 — a card that can take the room of its siblings.
                props.insert("Expandable".into(), PropValue::Bool(false));
                props.insert("Expanded".into(), PropValue::Bool(false));
                // ── Repeating group / array template (spec 015, Phase 2) ───────
                // Inert until IsRepeatingGroup is turned on (existing forms stay
                // unchanged). ArrayName empty ⇒ use the control id.
                props.insert("IsRepeatingGroup".into(), PropValue::Bool(false));
                props.insert("ArrayName".into(), PropValue::String("".into()));
                props.insert("ItemCount".into(), PropValue::Int(0));
                props.insert("DataSource".into(), PropValue::String("".into()));
                // Vertical | Horizontal | Grid
                props.insert(
                    "LayoutDirection".into(),
                    PropValue::String("Vertical".into()),
                );
                props.insert("ItemSpacing".into(), PropValue::Int(8));
                props.insert("ItemsPerRow".into(), PropValue::Int(1));
                // How each card appears as the data binds: None (instant), Deal
                // (stacked on the first card, then dealt to final spots), FadeIn,
                // ZoomIn, or ZoomOut. See render's card-appear logic.
                props.insert("PlacementEffect".into(), PropValue::String("None".into()));
                props.insert("CardAppearDuration".into(), PropValue::Int(200));
                props.insert("CloneEvents".into(), PropValue::Bool(true));
                props.insert("PreviewItemCount".into(), PropValue::Int(1));
            }
            ControlType::DataGrid => {
                // "Name:Type" per line (Type ∈ string|number|datetime; default string).
                props.insert("Columns".into(), PropValue::String("".into()));
                // Cell data: rows separated by '\n', cells within a row by TAB.
                // Populated at runtime (e.g. from a bound COBOL table via SET-PROPERTY).
                props.insert("Rows".into(), PropValue::String("".into()));
                // `ReadOnly` is retired on a grid: there is no in-cell editing
                // for it to block (property audit, 2026-09-25).
                props.insert(
                    "AlternatingRowColor".into(),
                    PropValue::String("#F0F8FF".into()),
                );
                props.insert("AlternatingRowOpacity".into(), PropValue::Int(20));
                // Axis the alternating highlight applies to: Rows (default,
                // legacy), Columns, or None.
                props.insert("AlternatingMode".into(), PropValue::String("Rows".into()));
                props.insert(
                    "HeaderBackgroundColor".into(),
                    PropValue::String("#E0E0E0".into()),
                );
                props.insert(
                    "HeaderForegroundColor".into(),
                    PropValue::String("#000000".into()),
                );
                // The column-filter row (`ShowColumnFilters`). Empty means the
                // surface theme decides, so the field stays readable on all 32
                // palettes; an explicit colour always wins. Before these
                // existed the well was hardcoded black at 47% alpha with no ink
                // colour at all, which on a dark theme is unreadable text in an
                // unreadable box and nothing the developer could do about it.
                props.insert(
                    "FilterForegroundColor".into(),
                    PropValue::String("".into()),
                );
                props.insert(
                    "FilterBackgroundColor".into(),
                    PropValue::String("".into()),
                );
                props.insert("GridLineColor".into(), PropValue::String("#CCCCCC".into()));
                props.insert("GridBackgroundImage".into(), PropValue::String("".into()));
                props.insert(
                    "GridBackgroundPattern".into(),
                    PropValue::String("None".into()),
                );
                props.insert(
                    "RowBackgroundPattern".into(),
                    PropValue::String("None".into()),
                );
                props.insert(
                    "GridBackgroundImageMode".into(),
                    PropValue::String("Fill".into()),
                );
                props.insert("SelectionMode".into(), PropValue::String("Row".into()));
                props.insert("RowHeight".into(), PropValue::Int(22));
                props.insert("AllowSorting".into(), PropValue::Bool(true));
                props.insert("AllowColumnResize".into(), PropValue::Bool(true));
                props.insert("AllowColumnReorder".into(), PropValue::Bool(true));
                props.insert("AllowRowResize".into(), PropValue::Bool(true));
                // In-cell editing: double-click or F2. Off by default — the old
                // `ReadOnly` was seeded false on every grid and is retired, so
                // editing is a switch of its own nobody has turned on yet.
                props.insert("AllowCellEditing".into(), PropValue::Bool(false));
                // Spec 094: on a bound grid whose binding is writable, a kept edit is
                // written to the source — at once when this is on, or held pending
                // until `CommitEdit()` / `DiscardEdit()` when it is off.
                props.insert("AutoCommit".into(), PropValue::Bool(true));
                props.insert(DATAGRID_ADVANCED_PROP.into(), PropValue::String("".into()));
                props.insert("ShowRowNumbers".into(), PropValue::Bool(false));
                props.insert("ShowColumnFilters".into(), PropValue::Bool(false));
                // The grid's own caption, centred on the band that carries the CSV
                // button. Empty = no caption; the band then appears only for the
                // button, and not at all when neither is wanted. Same name and
                // same job as the charts' `Title`.
                props.insert("Title".into(), PropValue::String("".into()));
                // Make the columns fill the grid exactly rather than scrolling
                // or leaving a gap: the difference is absorbed by the columns
                // measured in points, so the ones declared as a percentage keep
                // the share they asked for. Off by default — a grid designed
                // before this existed lays out exactly as it did.
                props.insert("AutoFitColumns".into(), PropValue::Bool(false));
                props.insert("ExportCSV".into(), PropValue::Bool(true));
                props.insert("ShowCSVExportButton".into(), PropValue::Bool(true));
                props.insert("CSVDelimiter".into(), PropValue::String(",".into()));
                props.insert("CSVExportMode".into(), PropValue::String("Filtered".into()));
                props.insert("FrozenColumns".into(), PropValue::Int(0));
                props.insert("FrozenRows".into(), PropValue::Int(0));
                // Soft shadow cast by the frozen rows/columns onto the scrolling
                // content (a spreadsheet-style freeze cue).
                props.insert("FrozenShadow".into(), PropValue::Bool(true));
                props.insert("GridLineStyle".into(), PropValue::String("Solid".into()));
                // Per-row heights, `row=height` with rows numbered from 1
                // (`datagrid::parse_row_height_overrides`). Empty = uniform.
                props.insert("RowHeightOverrides".into(), PropValue::String("".into()));
                props.insert("ColumnFilters".into(), PropValue::String("".into()));
                props.insert("SelectableText".into(), PropValue::Bool(true));
            }
            ControlType::TabControl => {
                props.insert("Tabs".into(), PropValue::String("Tab1\nTab2".into()));
                props.insert("TabPosition".into(), PropValue::String("Top".into()));
                props.insert("SelectedTab".into(), PropValue::Int(1)); // 1-based: the first page
                props.insert(
                    "ActiveTabColor".into(),
                    PropValue::String("#2C6FD2FF".into()),
                );
                // The selected tab's title ink. Empty = the ForegroundColor
                // every other tab uses.
                props.insert("ActiveTabForegroundColor".into(), PropValue::String(String::new()));
                // Every other tab. Empty = a tone of the page's own surface,
                // and text chosen to read on it.
                props.insert("InactiveTabColor".into(), PropValue::String(String::new()));
                props.insert("InactiveTabForegroundColor".into(), PropValue::String(String::new()));
                props.insert("TabPadding".into(), PropValue::Int(16));
                // Container behaviour (spec 012).
                props.insert("HScroll".into(), PropValue::Bool(false));
                props.insert("VScroll".into(), PropValue::Bool(false));
            }
            ControlType::MenuBar | ControlType::SideMenu => {
                props.insert(
                    "BackgroundColor".into(),
                    PropValue::String("#00000000".into()),
                );
                props.insert(
                    "ForegroundColor".into(),
                    PropValue::String("#E1E6FA".into()),
                );
                props.insert(
                    "HighlightBgColor".into(),
                    PropValue::String("#4488FF".into()),
                );
                props.insert(
                    "HighlightFgColor".into(),
                    PropValue::String("#FFFFFF".into()),
                );
                props.insert(
                    "SelectedBgColor".into(),
                    PropValue::String("#3366CC".into()),
                );
                props.insert(
                    "SelectedFgColor".into(),
                    PropValue::String("#FFFFFF".into()),
                );
                // 049 — a SideMenu fills the window's whole vertical extent by
                // default. A MenuBar is a horizontal strip and has no such
                // choice, so the property belongs to the SideMenu alone.
                if matches!(control_type, ControlType::SideMenu) {
                    props.insert("FullHeight".into(), PropValue::Bool(true));
                    // The pane state the application OPENS in. At run time the
                    // operator's own last choice is remembered per application
                    // and wins over this; this is the starting point.
                    props.insert("Collapsed".into(), PropValue::Bool(false));
                    // How menu-item icons are painted: None | Shadow | Neumorphic.
                    props.insert("IconEffect".into(), PropValue::String("None".into()));
                    // Menu-item icon size, in points, per rail state. Icons are
                    // vectors, so this is a clean scale rather than a resample.
                    //
                    // Two sizes because the two states are two designs: OPEN,
                    // an icon sits beside a label and must not overpower it;
                    // COLLAPSED, the icon IS the row, and the size that read
                    // correctly next to text is small alone on a rail. A form
                    // saved before the collapsed size existed falls back to the
                    // open one, so nothing that was designed changes.
                    props.insert("IconSize".into(), PropValue::Int(22));
                    props.insert("IconSizeCollapsed".into(), PropValue::Int(22));
                    // How wide the collapsed icon rail is, in points, on every
                    // surface (operator, 2026-08-23). The default is the width
                    // the rail has always collapsed to.
                    props.insert(
                        "CollapsedWidth".into(),
                        PropValue::Int(SIDE_MENU_COLLAPSED_WIDTH as i64),
                    );
                    // The three panes: a header carrying the logo, the menu,
                    // and a footer holding the developer's Panel. The menu
                    // pane is whatever height is left between them.
                    props.insert("AppTitle".into(), PropValue::String(String::new()));
                    // The header is the developer's to size and is never
                    // resized at run time; 120 gives the logo box room to
                    // breathe without them having to discover the property.
                    props.insert("HeaderHeight".into(), PropValue::Int(120));
                    props.insert("FooterHeight".into(), PropValue::Int(72));
                    // Spec 066 Phase B — a band of controls between the header
                    // and the menu rows. 0, the default, is no band: nothing is
                    // drawn or created, so every form saved before it existed
                    // is unchanged.
                    props.insert("HeaderBandHeight".into(), PropValue::Int(0));
                    // The breadcrumb frame the rail owns: how tall it is, and
                    // what colour it is. An empty colour keeps the historical
                    // behaviour — the strip follows the content pane's own
                    // backdrop. A taller frame is room for the controls the
                    // developer drops over it (it is chrome, not a container).
                    props.insert(
                        "BreadcrumbHeight".into(),
                        PropValue::Int(DEFAULT_BREADCRUMB_HEIGHT as i64),
                    );
                    props.insert(
                        "BreadcrumbBackgroundColor".into(),
                        PropValue::String(String::new()),
                    );
                    // Where the chain sits in that frame. The height owes
                    // nothing to the font, so a frame taller than its text has
                    // room the developer chooses how to use.
                    props.insert(
                        "BreadcrumbTextAlign".into(),
                        PropValue::String("Middle".into()),
                    );
                    // The chain's own text size and toggle size. 0 means
                    // "as before": the text follows the rail's FontSize and
                    // the toggle is a square of the frame's height. Anything
                    // else is the developer taking one of them over, without
                    // disturbing the other two.
                    props.insert("BreadcrumbFontSize".into(), PropValue::Int(0));
                    props.insert("BreadcrumbIconSize".into(), PropValue::Int(0));
                    // The header logo. Empty = no logo drawn; the header is
                    // the developer's, not a placeholder's.
                    props.insert("HeaderImage".into(), PropValue::String(String::new()));
                    // The COLLAPSED rail's mark. A logo drawn for a 200pt
                    // header cannot be read squeezed into a 72pt strip, so the
                    // rail shows this icon instead of shrinking the image.
                    props.insert("HeaderIcon".into(), PropValue::String(String::new()));
                }
                // The mirror of the SideMenu's `FullHeight`, for the axis a
                // horizontal strip actually has. A menu bar is expected to run
                // the width of the window it sits in, and this one did not
                // (operator, 2026-09-06). Existing forms must not move, so the
                // behaviour is a property and the DEFAULT IS `Free` — the
                // width the bar was drawn at, exactly as before. `Responsive`
                // pins it to the form's full width and keeps it there through
                // a resize.
                if matches!(control_type, ControlType::MenuBar) {
                    props.insert(
                        "MenuBarStyle".into(),
                        PropValue::String(MENU_BAR_STYLES[0].into()),
                    );
                }
            }
            ControlType::StatusBar => {
                props.insert("Items".into(), PropValue::String("".into()));
            }
            // A ToolBar's own frame, which had no properties at all — it drew a
            // hard-wired card and there was no way to change it (operator,
            // 2026-08-17). The defaults are its decision: rounded at 10, NO
            // border, and a fully transparent background, so a new toolbar reads
            // as buttons sitting on the form rather than as a panel laid over it.
            ControlType::ToolBar => {
                props.insert("Items".into(), PropValue::String("".into()));
                props.insert("CornerRadius".into(), PropValue::Int(10));
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // 100 % transparent. The frame is there to be turned ON, not off.
                props.insert("Transparency".into(), PropValue::Int(100));
                // One group, one button, folder-open — so a dropped ToolBar shows
                // what a toolbar is instead of an empty strip.
                props.insert(
                    crate::toolbar::TOOLBAR_DEF_PROP.into(),
                    PropValue::String(
                        crate::toolbar::ToolbarDef::example()
                            .to_json()
                            .unwrap_or_default(),
                    ),
                );
            }
            ControlType::Line => {
                props.insert("LineColor".into(), PropValue::String("#000000".into()));
                props.insert("LineThickness".into(), PropValue::Int(1));
                props.insert(
                    "LineDirection".into(),
                    PropValue::String("Horizontal".into()),
                );
                props.insert("DashStyle".into(), PropValue::String("Solid".into()));
                props.insert("RoundedEnds".into(), PropValue::Bool(false));
            }
            ControlType::DateTimePicker => {
                props.insert("Value".into(), PropValue::String("".into()));
                props.insert("Format".into(), PropValue::String("Short".into()));
                props.insert("CustomFormat".into(), PropValue::String("".into()));
                props.insert("ShowUpDown".into(), PropValue::Bool(false));
                props.insert("MinimumDate".into(), PropValue::String("".into()));
                props.insert("MaximumDate".into(), PropValue::String("".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
            }
            ControlType::NumericUpDown => {
                props.insert("Value".into(), PropValue::Int(0));
                props.insert("Minimum".into(), PropValue::Int(0));
                props.insert("Maximum".into(), PropValue::Int(100));
                props.insert("Step".into(), PropValue::Int(1));
                props.insert("DecimalPlaces".into(), PropValue::Int(0));
                props.insert("ThousandsSeparator".into(), PropValue::Bool(false));
                props.insert("ReadOnly".into(), PropValue::Bool(false));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
            }
            ControlType::TreeView => {
                props.insert(
                    "Items".into(),
                    PropValue::String("Node 1\n  Child 1\n  Child 2\nNode 2".into()),
                );
                // In-place rename: a double-click on a label, or F2. Seeded
                // false, as it always was, so no existing tree starts renaming.
                props.insert("AllowEdit".into(), PropValue::Bool(false));
                // Drag a node onto another (`onNodeDrop`). Seeded false, so
                // every existing tree keeps drag-to-scroll.
                props.insert("AllowDrag".into(), PropValue::Bool(false));
                props.insert("CheckBoxes".into(), PropValue::Bool(false));
                props.insert("ShowLines".into(), PropValue::Bool(true));
                props.insert("ShowRootLines".into(), PropValue::Bool(true));
                props.insert("Sorted".into(), PropValue::Bool(false));
                props.insert("HotTracking".into(), PropValue::Bool(false));
                props.insert("LineColor".into(), PropValue::String("#AAAAAA".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                // The frame's own two properties. `BorderColor` was seeded
                // without them, and the inspector shows a border row only when
                // the property EXISTS — so a TreeView offered a border colour
                // and no way to choose the border it colours (operator,
                // 2026-08-22: "treeview miss border style property"). Seeded
                // with what the painter already fell back to when the key was
                // absent, so no existing tree changes.
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // Which nodes are ticked, one per line — the other half of
                // `CheckBoxes`, which drew nothing and had nowhere to record a
                // tick. Read and written like `SelectedNode`.
                props.insert("CheckedNodes".into(), PropValue::String("".into()));
                // Which nodes are FOLDED SHUT, one per line. A collapsed list
                // rather than an expanded one, so empty means the whole tree is
                // open — what a tree has always shown, and what a developer who
                // never touches the property still gets.
                props.insert("CollapsedNodes".into(), PropValue::String("".into()));
                // Icons, from the platform's own catalogue. A node names its
                // own after a TAB in its `Items` line; these are what the rest
                // fall back to, so a tree looks like a tree untouched.
                props.insert("ShowIcons".into(), PropValue::Bool(true));
                props.insert("ParentIcon".into(), PropValue::String("folder".into()));
                props.insert(
                    "ParentIconOpen".into(),
                    PropValue::String("folder-open".into()),
                );
                props.insert("LeafIcon".into(), PropValue::String("doc-text".into()));
                props.insert("IconSize".into(), PropValue::Int(14));
                // Empty = the node ink, so legible text means legible icons.
                props.insert("IconColor".into(), PropValue::String("".into()));
                // Node ink picked by CONTRAST against the face the tree is
                // painted on, rather than from the theme's text colour. Off
                // restores the theme's own; an explicit ForegroundColor beats
                // both.
                props.insert("HighContrastText".into(), PropValue::Bool(true));
                // The metrics, so nothing about a row is a number the developer
                // cannot reach.
                props.insert("RowHeight".into(), PropValue::Int(18));
                // The gap BETWEEN nodes, on top of whatever a row needs for its
                // icon and its box. `RowHeight` is the floor, not the ceiling:
                // a row never shrinks below what it holds.
                props.insert("NodeSpacing".into(), PropValue::Int(0));
                props.insert("IndentWidth".into(), PropValue::Int(16));
                props.insert("CheckBoxSize".into(), PropValue::Int(12));
                // The tick box's own dress — the SAME five keys a CheckBox
                // carries, so a developer who has styled one has styled both.
                // Borrowed rather than invented: `TreeCheckFill` and friends
                // would have been a second vocabulary for one widget.
                //
                // `CheckBoxSize` is the box's SIZE IN POINTS and `CheckSize` is
                // how much of that box the tick fills, 0-100 — the same split
                // the CheckBox already makes, where the box is sized from the
                // font and only the tick has a percentage.
                //
                // Every one is seeded so that an existing tree does not move:
                // empty fill keeps the recessed well, empty ink follows the
                // node text (the tree's own rule, as `IconColor` already does),
                // and the rim is seeded to the Single 1px the box has always
                // been drawn with — now with a style property that can turn it
                // off, which is exactly what the frame's own `BorderStyle` was
                // added for.
                props.insert("CheckBoxColor".into(), PropValue::String("".into()));
                props.insert(
                    "CheckBoxBorderStyle".into(),
                    PropValue::String("Single".into()),
                );
                props.insert("CheckBoxBorderColor".into(), PropValue::String("".into()));
                props.insert("CheckBoxBorderWidth".into(), PropValue::Int(1));
                props.insert("CheckColor".into(), PropValue::String("".into()));
                props.insert("CheckSize".into(), PropValue::Int(70));
                // Empty = the theme's focus colour at the weight a band has
                // always had, and half that for the hot-track.
                props.insert("SelectionColor".into(), PropValue::String("".into()));
                props.insert("HotTrackColor".into(), PropValue::String("".into()));
            }
            ControlType::Splitter => {
                // A Splitter is a PANEL divided in two, so it carries a panel's
                // frame properties and follows the form theme until they are
                // set — `Orientation` names the pane arrangement, not the line:
                // Horizontal ⇒ pane 1 left, pane 2 right.
                props.insert("Orientation".into(), PropValue::String("Horizontal".into()));
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderColor".into(), PropValue::String("#CCCCCC".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                // Where the division sits, as a PERCENTAGE of the inner span.
                // A percentage survives the splitter being resized; the raw
                // pixel offset this used to hold did not.
                props.insert(
                    "SplitPosition".into(),
                    PropValue::Int(crate::splitter::DEFAULT_SPLIT_PERCENT as i64),
                );
                // The division line and its grip. Empty colours = the form
                // theme's own rule colour, overridable per splitter.
                props.insert("LineColor".into(), PropValue::String("".into()));
                props.insert(
                    "LineSize".into(),
                    PropValue::Int(crate::splitter::DEFAULT_LINE_SIZE as i64),
                );
                props.insert("GripStyle".into(), PropValue::String("FilledPill".into()));
                props.insert(
                    "GripSize".into(),
                    PropValue::Int(crate::splitter::DEFAULT_GRIP_SIZE as i64),
                );
                props.insert("GripColor".into(), PropValue::String("".into()));
            }
            ControlType::Timer => {
                props.insert("Interval".into(), PropValue::Int(1000)); // milliseconds
                props.insert("Enabled".into(), PropValue::Bool(true));
            }
            ControlType::Shape => {
                props.insert("ShapeType".into(), PropValue::String("Rectangle".into()));
                // A shape is a drawing primitive: PowerCOBOL/isCOBOL developers
                // reach for it wanting the flat FillColor/LineColor they just
                // set, not a preview of whichever glass style the form happens
                // to be wearing (operator, 2026-09-03 — "new shape should be
                // flat, instead to follow the form style"). FormStyle is the
                // property that already let a developer ask for the opposite;
                // it simply defaulted to the wrong one.
                props.insert("FormStyle".into(), PropValue::Bool(false));
                props.insert(
                    "FillColor".into(),
                    PropValue::String(DEFAULT_SHAPE_FILL_COLOR.into()),
                );
                props.insert("FillStyle".into(), PropValue::String("Solid".into()));
                props.insert("LineColor".into(), PropValue::String("#000000".into()));
                props.insert("LineThickness".into(), PropValue::Int(1));
                props.insert("LineStyle".into(), PropValue::String("Solid".into()));
            }
            ControlType::AgentObject => {
                // Empty = this control's own connection below. Otherwise the
                // id of one of the machine's configured Model Providers, whose
                // provider and endpoint replace them — and whose key never
                // touches this form.
                props.insert("Configuration".into(), PropValue::String("".into()));
                // Spec 076 — a model-list entry the program hands over while it
                // runs; when set it wins over Configuration and the settings below.
                props.insert("ModelEntry".into(), PropValue::String("".into()));
                // Network / LLM connection
                props.insert(
                    "AgentURL".into(),
                    PropValue::String("http://localhost:11434".into()),
                );
                props.insert("AgentModel".into(), PropValue::String("llama3.2".into()));
                props.insert("AgentAPI".into(), PropValue::String("Ollama".into())); // Ollama | LMStudio | OpenAI | Custom
                props.insert("AgentAPIKey".into(), PropValue::String("".into()));
                props.insert("AgentEndpoint".into(), PropValue::String("".into())); // override default endpoint
                                                                                    // Behaviour
                props.insert(
                    "SystemPrompt".into(),
                    PropValue::String("You are a helpful assistant.".into()),
                );
                props.insert("Temperature".into(), PropValue::Int(70)); // stored as int 0-100 (0.0-1.0)
                props.insert("MaximumTokens".into(), PropValue::Int(1024));
                // `Stream` is retired (property audit, 2026-09-26): it was
                // seeded true and never read, so every older form carries it.
                // `StreamReply` is the real, opt-in switch — a new name, so no
                // existing form starts streaming on its own.
                props.insert("StreamReply".into(), PropValue::Bool(false));
                // The longest the model may take to BEGIN its answer; a call it
                // never starts is cancelled (operator, 2026-09-28).
                props.insert("StartTimeoutSeconds".into(), PropValue::Int(60));
                props.insert("TimeoutSeconds".into(), PropValue::Int(30));
                // Target controls — comma-sep list of IDs this agent is allowed to modify
                // `TargetControls` is retired: an agent never writes a control
                // itself — its tools are the program's, answered by handlers.
                props.insert("ResponseDataItem".into(), PropValue::String("".into()));
                // Debugging switch, off by default: with it on the runtime
                // narrates every Ask into the program's output — the prompt,
                // the model and endpoint it would use, and what came back.
                // Without it an Ask that yields nothing is indistinguishable
                // from an Ask that was never made (operator, 2026-09-07).
                props.insert("Verbose".into(), PropValue::Bool(false));
                // Spec 072 — how tools are offered to the model: `Native` uses
                // the protocol's own tool fields, `Fenced` describes them in the
                // system prompt for a model without function calling. Chosen by
                // the developer, never guessed from the model's name.
                props.insert("ToolProtocol".into(), PropValue::String("Native".into()));
                // Rounds of tool calls one Ask may take before it gives up.
                props.insert("MaximumToolRounds".into(), PropValue::Int(8));
                // An answer cut off by MaximumTokens is asked to go on this
                // many times (operator, 2026-09-30); 0 turns it off.
                props.insert("MaximumContinuations".into(), PropValue::Int(4));
            }
            ControlType::KnowledgeBase => {
                // Spec 068. Where the collections live: relative paths are the
                // application's folder, so `assets/KB` is `<app>/assets/KB`.
                props.insert("Location".into(), PropValue::String("assets/KB".into()));
                props.insert("Collection".into(), PropValue::String("".into()));
                // Lexical (built in) | Endpoint (a model on a server) | Builtin
                // (the semantic model inside the application, an opt-in build).
                props.insert("Embedder".into(), PropValue::String("Lexical".into()));
                // The endpoint embedder's connection — the same shape as an
                // AgentObject's, and the key likewise never on the form.
                props.insert("Configuration".into(), PropValue::String("".into()));
                // Spec 076 — or a model-list entry, named at run time.
                props.insert("ModelEntry".into(), PropValue::String("".into()));
                props.insert(
                    "EmbeddingURL".into(),
                    PropValue::String("http://localhost:11434".into()),
                );
                props.insert("EmbeddingAPI".into(), PropValue::String("Ollama".into()));
                props.insert("EmbeddingModel".into(), PropValue::String("nomic-embed-text".into()));
                // Filled at run time from the machine's key store or the
                // environment, never saved in the form (a credential).
                props.insert("EmbeddingAPIKey".into(), PropValue::String("".into()));
                // How long a write waits for another application writing the
                // same collection before it answers "busy".
                props.insert("WriteWaitMilliseconds".into(), PropValue::Int(5000));
                props.insert("MaximumResults".into(), PropValue::Int(5));
                // Bounds on expanding an archive of documents (spec 074 R15).
                props.insert("ArchiveMaximumMegabytes".into(), PropValue::Int(500));
                props.insert("ArchiveMaximumFiles".into(), PropValue::Int(10_000));
                props.insert("ArchiveMaximumDepth".into(), PropValue::Int(3));
            }
            ControlType::Slider => {
                props.insert("Minimum".into(), PropValue::Int(0));
                props.insert("Maximum".into(), PropValue::Int(100));
                props.insert("Value".into(), PropValue::Int(0));
                props.insert("Step".into(), PropValue::Int(10));
                props.insert("LargeChange".into(), PropValue::Int(20)); // Page Up/Down increment
                props.insert("Orientation".into(), PropValue::String("Horizontal".into())); // Horizontal | Vertical
                props.insert("TickFrequency".into(), PropValue::Int(10)); // Draw a tick every N units
                props.insert("TickStyle".into(), PropValue::String("Bottom".into())); // None | Top | Bottom | Both
                // The Minimum and Maximum printed at the rail's ends; off, the
                // slider is the rail and the knob alone.
                props.insert("ShowRange".into(), PropValue::Bool(true));
                                                                                      // Back color → track body (along the scale); Fore color → knob.
                                                                                      // Defaulting to the standard sentinels keeps the Liquid Glass look
                                                                                      // until the user picks a colour (the renderer only overrides on a
                                                                                      // non-default value). Exposing these makes the Appearance section's
                                                                                      // Back/Fore colour rows appear for the Slider.
                props.insert(
                    "BackgroundColor".into(),
                    PropValue::String(DEFAULT_BACKGROUND_COLOR.into()),
                );
                props.insert(
                    "ForegroundColor".into(),
                    PropValue::String(DEFAULT_FOREGROUND_COLOR.into()),
                );
                props.insert("TrackColor".into(), PropValue::String("#AAAAAA".into()));
                props.insert("ThumbColor".into(), PropValue::String("#0078D7".into()));
                props.insert("FillColor".into(), PropValue::String("#0078D7".into())); // filled portion of track
                props.insert("ShowValue".into(), PropValue::Bool(false)); // label current value
            }
            // Knob (spec 039). The shared painter draws the dial at whatever
            // size the control was given, so there is no Size preset to pick —
            // a knob is the size it was drawn. Accent takes any colour from the
            // picker; the six names it was once limited to still resolve, so
            // forms saved with one keep their colour (`paint::knob_accent`).
            ControlType::Knob => {
                props.insert("Minimum".into(), PropValue::Int(0));
                props.insert("Maximum".into(), PropValue::Int(100));
                props.insert("Value".into(), PropValue::Int(0));
                props.insert("Step".into(), PropValue::Int(1));
                props.insert("Accent".into(), PropValue::String("Blue".into()));
                // The dial's own parts, the way the Gauge names its Color and
                // NeedleColor: empty means the developer chose nothing, so the
                // theme paints what it has always painted.
                props.insert("FaceColor".into(), PropValue::String("".into()));
                props.insert("RimColor".into(), PropValue::String("".into()));
                props.insert("TrackColor".into(), PropValue::String("".into()));
                props.insert("Bipolar".into(), PropValue::Bool(false));
                // Line: the classic pointer across the face. Thumb: a disc
                // riding the arc at the value, which leaves the face clear for
                // a readout the developer lays over it.
                props.insert("IndicatorStyle".into(), PropValue::String("Line".into()));
                props.insert("ShowValue".into(), PropValue::Bool(true));
                props.insert("DefaultValue".into(), PropValue::Int(0));
                props.insert("Label".into(), PropValue::String("".into()));
            }
            // Gauge (spec 039): egui-elegance's RadialGauge/LinearGauge/
            // ProgressRing, selected by GaugeStyle. Read-only (R10) — no
            // drag/click ever changes Value. WarningThreshold/
            // CriticalThreshold drive GaugeZones auto-colouring when both
            // are set (spec.md R8; plan.md §4 Decision 4's "free feature").
            ControlType::Gauge => {
                props.insert("GaugeStyle".into(), PropValue::String("Radial".into())); // Radial | Linear | Donut
                props.insert("Minimum".into(), PropValue::Int(0));
                props.insert("Maximum".into(), PropValue::Int(100));
                props.insert("Value".into(), PropValue::Int(0));
                props.insert("Color".into(), PropValue::String("".into())); // empty = theme accent
                props.insert("WarningThreshold".into(), PropValue::String("".into())); // empty = zones off
                props.insert("CriticalThreshold".into(), PropValue::String("".into()));
                // What each zone is painted in once BOTH thresholds are set.
                // These were literals in the painter — a green, an amber and a
                // red nobody could change, on a control whose every other
                // colour is a property (operator, 2026-08-22). Empty means the
                // built-in, so a gauge that sets none of them is unchanged.
                props.insert("NormalColor".into(), PropValue::String("".into()));
                props.insert("WarningColor".into(), PropValue::String("".into()));
                props.insert("CriticalColor".into(), PropValue::String("".into()));
                props.insert("Unit".into(), PropValue::String("".into()));
                props.insert("Text".into(), PropValue::String("".into())); // empty = widget's own readout
                // Radial + Donut (the needle); the scale is Radial-only
                props.insert("ShowNeedle".into(), PropValue::Bool(true));
                props.insert("ShowScale".into(), PropValue::Bool(true));
                // The needle's own ink, and the only property that paints it
                // (operator ruling, 2026-09-03). Empty = the control's own
                // `ForegroundColor`, else the theme accent — never the meter's
                // `Color`, which used to reach the needle as well and gave one
                // needle two owners.
                props.insert("NeedleColor".into(), PropValue::String("".into()));

                // Where the readout sits, Radial only: `Up` inside the dial as
                // it always has, `Down` under the needle's pivot. A Donut reads
                // out in the hole and a Linear under its bar — neither has two
                // places to choose between.
                props.insert("ReadoutPosition".into(), PropValue::String("Up".into())); // Up | Down
                // Linear-only
                props.insert("BarHeight".into(), PropValue::Int(14));
                props.insert("ShowThumb".into(), PropValue::Bool(true));
                // Donut-only
                props.insert("StrokeWidth".into(), PropValue::Int(8));
            }
            // Switch (spec 039): egui-elegance's `Switch` widget — Checked
            // + a fixed theme Accent only (no arbitrary OnColor/OffColor;
            // the widget has no such properties — plan.md §4 Decision 4).
            ControlType::Switch => {
                props.insert("Checked".into(), PropValue::Bool(false));
                props.insert("Accent".into(), PropValue::String("Blue".into()));
                // No border by default — the track's own fill/outline (which
                // themes with a Toggle surface already vary by state) IS the
                // switch's face. An explicit border is additive and off unless
                // the developer asks for one, the same convention PictureBox
                // and Animator use.
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderColor".into(), PropValue::String("#888888".into()));
                // All THREE keys, because `border_rows` shows a row only for a
                // property that is present: seeding two of them would offer a
                // style and a colour with no width beside them (operator,
                // 2026-09-03: "Switch has no border properties (color, style,
                // thickness etc)").
                props.insert("BorderWidth".into(), PropValue::Int(1));
            }
            // FileDropZone (spec 039): egui-elegance's `FileDropZone`.
            // DroppedFiles is runtime-only (populated by a drop or the
            // native picker, R14/R15) — not a designer-editable default.
            ControlType::FileDropZone => {
                props.insert("Hint".into(), PropValue::String("".into()));
                // What the zone takes, and where it puts it (see `dropzone`).
                // Empty/0 keeps the original behaviour: take anything, of any
                // size, and leave it where it lies.
                props.insert("AllowedExtensions".into(), PropValue::String("".into()));
                props.insert("MaximumFileSizeKB".into(), PropValue::Int(0));
                props.insert("DestinationFolder".into(), PropValue::String("".into()));
                // Off = a drop copies then and there, which is what every zone
                // has always done. On = the drop only STAGES, the files are
                // listed for review, and the form's own COBOL calls
                // `CommitFiles()` when the person doing the dropping is happy.
                props.insert("StageOnly".into(), PropValue::Bool(false));
                // The ListBox that shows what is staged, one tick-boxed row per
                // file. Seeded with the companion the designer creates next to a
                // new zone; empty (or naming a control that is gone) simply
                // means no list, and the zone still works.
                props.insert("FileListControl".into(), PropValue::String("".into()));
            }
            // Maps (spec 039 T8): the OpenStreetMap basemap needs no key at
            // all (R33) — `ApiKeySource` only gates the google_maps-backed
            // Directions/Geocoding/Places/Distance-Matrix calls (R17, R20).
            // `Markers` is a serialized list (id/lat/lng/label/info — see
            // plan.md §3), not a `PropValue` variant of its own, matching
            // how DataGrid's advanced column metadata is already stored.
            ControlType::Maps => {
                props.insert("CenterLat".into(), PropValue::String("0".into()));
                props.insert("CenterLng".into(), PropValue::String("0".into()));
                props.insert("Zoom".into(), PropValue::Int(2));
                props.insert("Markers".into(), PropValue::String("".into()));
                // Traced routes and filled areas, stored like `Markers`: one
                // line each, TAB-separated. Both need no API key — they are
                // drawn on top of the basemap from geometry the program holds.
                props.insert("Routes".into(), PropValue::String("".into()));
                props.insert("Regions".into(), PropValue::String("".into()));
                // The info window drawn on hover and click. Empty colours mean
                // "follow the form's theme" — the default — and any one of them
                // overrides just that part, so a map can match the form without
                // being told to and still be restyled when it has to be.
                props.insert("InfoBackgroundColor".into(), PropValue::String("".into()));
                props.insert("InfoForegroundColor".into(), PropValue::String("".into()));
                props.insert("InfoBorderColor".into(), PropValue::String("".into()));
                props.insert("InfoCornerRadius".into(), PropValue::Int(8));
                props.insert("InfoShadow".into(), PropValue::Bool(true));
                // Everything else the map paints that the overlay data does not
                // carry itself. Each was a literal in the painting code — a pin
                // was red on a form whose every other colour the developer had
                // chosen, and no property could say otherwise.
                //
                // EMPTY MEANS "the built-in default", the same convention the
                // Info colours above already use, and it is what keeps every
                // existing form pixel-identical: the region fill in particular
                // is a premultiplied colour that no `#RRGGBBAA` can express, so
                // seeding hex here would quietly restyle maps nobody touched.
                // The inspector shows each built-in as the swatch's fallback,
                // so the operator sees the real colour before choosing another.
                //
                // `AddRoute`'s colour and `AddRegion`'s fill/stroke still win
                // over these: a route that names its own colour keeps it, and
                // `RouteColor` is only what a route naming none falls back to.
                props.insert("MarkerColor".into(), PropValue::String("".into()));
                props.insert("MarkerBorderColor".into(), PropValue::String("".into()));
                props.insert("RouteColor".into(), PropValue::String("".into()));
                props.insert("RouteCasingColor".into(), PropValue::String("".into()));
                props.insert("RegionFillColor".into(), PropValue::String("".into()));
                // A region whose line names no stroke has never had a border,
                // so empty here draws none; naming a colour gives every
                // unstyled region an outline.
                props.insert("RegionBorderColor".into(), PropValue::String("".into()));
                props.insert("TileBackgroundColor".into(), PropValue::String("".into()));
                props.insert("TileLoadingColor".into(), PropValue::String("".into()));
                props.insert("ApiKeySource".into(), PropValue::String("".into()));
            }
            ControlType::RestClient => {
                // Empty = this control's own settings below (what every form
                // built so far uses). Otherwise the id of one of the project's
                // named REST connections, whose fields replace them before the
                // form runs.
                props.insert("Configuration".into(), PropValue::String("".into()));
                props.insert(
                    "BaseURL".into(),
                    PropValue::String("https://api.example.com".into()),
                );
                props.insert("DefaultMethod".into(), PropValue::String("GET".into())); // GET | POST | PUT | PATCH | DELETE
                props.insert("AuthType".into(), PropValue::String("None".into())); // None | Bearer | Basic | APIKey
                props.insert("AuthToken".into(), PropValue::String("".into()));
                props.insert("DefaultHeaders".into(), PropValue::String("".into())); // key:value pairs, newline-separated
                props.insert("TimeoutSeconds".into(), PropValue::Int(30));
                props.insert("FollowRedirects".into(), PropValue::Bool(true));
                props.insert("VerifyTLS".into(), PropValue::Bool(true));
                // COBOL data items
                props.insert("RequestDataItem".into(), PropValue::String("".into())); // JSON body source
                props.insert("ResponseDataItem".into(), PropValue::String("".into())); // where response goes
                props.insert("StatusDataItem".into(), PropValue::String("".into()));
                // HTTP status code
                // Async I/O (spec 032): REST is async by default. Mode = Sync
                // restores blocking same-statement results. Busy is a runtime
                // flag; TimeoutMs is the async operation timeout (0 falls back to
                // TimeoutSeconds).
                props.insert("Mode".into(), PropValue::String("Async".into())); // Async | Sync
                props.insert("Busy".into(), PropValue::Bool(false));
                props.insert("TimeoutMs".into(), PropValue::Int(30000));
            }
            // WebSearch (spec 039 T14): Google Custom Search JSON API client.
            // No key property here — like Maps (R31/R33), the resolved
            // "google-custom-search" key (T7) is a runtime-only seed
            // property, never a design-time literal (R30).
            ControlType::WebSearch => {
                // Empty = this control's own settings below. Otherwise the id
                // of one of the project's named search connections, whose
                // fields replace them before the form runs.
                props.insert("Configuration".into(), PropValue::String("".into()));
                // Which back end answers. Google is the historical one and the
                // default, so a form saved before the control had a choice
                // keeps the behaviour it had.
                props.insert("Provider".into(), PropValue::String("Google".into())); // Google | Brave | Serper | Tavily | SearXNG
                // The SearXNG instance you host. Ignored by the hosted
                // providers, which have one address of their own.
                props.insert("Endpoint".into(), PropValue::String("".into()));
                // Per-control override of the project's search API key, for a
                // form that needs a different account than the project default.
                // Empty means "use the project's".
                props.insert("ApiKey".into(), PropValue::String("".into()));
                props.insert("SearchEngineId".into(), PropValue::String("".into()));
                props.insert("Query".into(), PropValue::String("".into()));
                props.insert("NumResults".into(), PropValue::Int(10));
                props.insert("SafeSearch".into(), PropValue::String("Off".into())); // Off | Medium | High
                // Async I/O (spec 032): same Mode/Busy/TimeoutMs shape as
                // RestClient above.
                props.insert("Mode".into(), PropValue::String("Async".into())); // Async | Sync
                props.insert("Busy".into(), PropValue::Bool(false));
                props.insert("TimeoutMs".into(), PropValue::Int(30000));
                // Debugging switch, off by default: with it on the runtime
                // narrates the whole search into the program's output — the
                // provider, the request it built, the status and the raw
                // answer. Without it a search that yields nothing looks the
                // same as a search that never ran.
                props.insert("Verbose".into(), PropValue::Bool(false));
            }
            // Spec 078: the AWS controls share one design-time set; what an
            // operation returns (ResponseBody, ResultJson, RowCount, LastError,
            // FunctionError) is runtime-only — see `runtime_property_names_for`.
            t if t.is_aws() => {
                use crate::aws_catalog::{Seed, SHARED_SEEDS};
                let own = crate::aws_catalog::get(t).map_or(&[][..], |c| c.seeds);
                for (key, seed) in SHARED_SEEDS.iter().chain(own) {
                    let v = match seed {
                        Seed::Str(v) => PropValue::String((*v).into()),
                        Seed::Int(v) => PropValue::Int(*v),
                        Seed::Bool(v) => PropValue::Bool(*v),
                    };
                    props.insert((*key).into(), v);
                }
            }
            ControlType::SqlDatabase => {
                // Connection
                props.insert("Driver".into(), PropValue::String("sqlite".into())); // sqlite | postgres | mysql | mssql
                props.insert(
                    "ConnectionString".into(),
                    PropValue::String("sqlite::memory:".into()),
                );
                // Spec 087 R40: one of the project's SQL connections, by name.
                // Set, it wins over `ConnectionString`; the form holds the name
                // only — never a target, a user name or a password.
                props.insert("SqlConnection".into(), PropValue::String("".into()));
                props.insert("AutoConnect".into(), PropValue::Bool(false));
                // `MaximumConnections` is retired: there is no connection pool.
                // COBOL object data items generated in WORKING-STORAGE
                props.insert("ConnectionDataItem".into(), PropValue::String("".into())); // e.g. conn1
                props.insert("ResultSetDataItem".into(), PropValue::String("".into()));
                // e.g. resultset1
                // Async I/O (spec 032): Sync by default — the historical
                // behaviour, and what every older form was seeded with — opt
                // into Async per control: Query / Execute then run on a worker.
                props.insert("Mode".into(), PropValue::String("Sync".into())); // Sync | Async
                props.insert("Busy".into(), PropValue::Bool(false));
                props.insert("TimeoutMs".into(), PropValue::Int(0));
            }
            ControlType::IndexedFile => {
                props.insert("IndexedFile".into(), PropValue::String("".into()));
                props.insert("OpenMode".into(), PropValue::String("INPUT".into()));
                // `LoadStrategy` is retired: the indexed file's definition (.cidx)
                // owns its storage, for every program on that file. Codegen still
                // emits WS-<id>-LOAD-STRATEGY, so code that reads it compiles.
                props.insert("AutoOpen".into(), PropValue::Bool(false));
                props.insert("RecordName".into(), PropValue::String("".into()));
                props.insert("KeyName".into(), PropValue::String("".into()));
                props.insert("CurrentKeyDataItem".into(), PropValue::String("".into()));
                props.insert("StatusDataItem".into(), PropValue::String("".into()));
                props.insert("CurrentRecordDataItem".into(), PropValue::String("".into()));
                props.insert("OperatorName".into(), PropValue::String("".into()));
                // Spec 108 (R24): `Default` | `True` | `False`. Default is on for a form that
                // declares no `SELECT` for the file, off for one that does.
                props.insert("AutoCommit".into(), PropValue::String("Default".into()));
                // `Mode` / `Busy` / `TimeoutMs` are retired here: the facade is
                // plain synchronous COBOL (property audit, 2026-09-26).
            }

            // ── Snackbar (spec 055) ───────────────────────────────────────────
            // The dropped control is the TEMPLATE, never the notification: every
            // value here is what the next `Show()` will mint from (D2).
            //
            // Colours, the icon and the timeout seed EMPTY / 0 on purpose —
            // empty means "the Category decides", so changing Category moves all
            // of them together, and setting one explicitly wins over the
            // category for that one alone (R23). Seeding a concrete colour here
            // would make every notification permanently Info-coloured and the
            // category inert.
            ControlType::Snackbar => {
                props.insert("Text".into(), PropValue::String("".into()));
                props.insert("Category".into(), PropValue::String("Info".into()));
                props.insert("Size".into(), PropValue::String("Medium".into()));
                props.insert("ShowCategoryIcon".into(), PropValue::Bool(true));
                props.insert("CategoryIconSize".into(), PropValue::Int(0));
                props.insert("CategoryIconColor".into(), PropValue::String("".into()));
                props.insert("BackgroundColor".into(), PropValue::String("".into()));
                props.insert("BackgroundImage".into(), PropValue::String("".into()));
                props.insert("BackgroundImageMode".into(), PropValue::String("Fill".into()));
                props.insert("BackgroundImageOpacity".into(), PropValue::Int(15));
                props.insert("ForegroundColor".into(), PropValue::String("".into()));
                props.insert("FontName".into(), PropValue::String("".into()));
                props.insert("FontSize".into(), PropValue::Int(14));
                props.insert("Bold".into(), PropValue::Bool(false));
                props.insert("TextWrap".into(), PropValue::Bool(true));
                props.insert("CornerRadius".into(), PropValue::Int(12));
                props.insert("CornerRadiusTopLeft".into(), PropValue::Int(-1));
                props.insert("CornerRadiusTopRight".into(), PropValue::Int(-1));
                props.insert("CornerRadiusBottomLeft".into(), PropValue::Int(-1));
                props.insert("CornerRadiusBottomRight".into(), PropValue::Int(-1));
                props.insert("BorderStyle".into(), PropValue::String("None".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                props.insert("BorderColor".into(), PropValue::String("#00000000".into()));
                props.insert("ShadowEnabled".into(), PropValue::Bool(true));
                props.insert("ShadowColor".into(), PropValue::String("#000000".into()));
                props.insert("ShadowOpacity".into(), PropValue::Int(25));
                props.insert("ShadowBlur".into(), PropValue::Int(12));
                props.insert("ShadowDirection".into(), PropValue::Int(270));
                props.insert("ShadowDistance".into(), PropValue::Int(4));
                // `-1`, not `0`: spec §6 wants the default to come from the
                // Category, and R6 makes `0` mean "never expires". Seeding 0
                // would have collided the two — every default Snackbar would
                // have stayed up forever and §7's 4000/6000/8000 ms would have
                // been dead values. `-1` is the catalogue's own "ask the other
                // one" sentinel (`CornerRadiusTopLeft`), so `0` keeps meaning
                // exactly what R6 says. Read only through
                // `crate::snackbar::effective_timeout_ms`.
                props.insert("Timeout".into(), PropValue::Int(-1));
                props.insert("PauseTimeoutOnHover".into(), PropValue::Bool(true));
                // `StackAnchor`, NOT `Anchor`: every visual control already has
                // a base `Anchor` — the parent edges it follows under responsive
                // layout (spec 056; before 056 it was the canvas drag-lock now
                // called `Locked`). Same name, different meaning, one property
                // map: the notification's nine-position placement would have
                // been read as edges, or overwritten by them (R36). It joins
                // `StackSpacing`/`StackOrder` as one family instead.
                props.insert("StackAnchor".into(), PropValue::String("BottomRight".into()));
                props.insert("Margin".into(), PropValue::Int(16));
                props.insert("StackSpacing".into(), PropValue::Int(8));
                props.insert("StackOrder".into(), PropValue::String("Auto".into()));
                props.insert("MaximumVisible".into(), PropValue::Int(5));
                props.insert("OverflowBehavior".into(), PropValue::String("Queue".into()));
                props.insert("Buttons".into(), PropValue::String("".into()));
            }

            // Spec 058 — Viewer. `FontSize` is already seeded above by the
            // universal prelude and is not repeated here. `Source`/`Zoom`/
            // `ScrollPosition`/`Search*`/`FindOpen` have NO entry of their
            // own: when `SplitMode = None` they are plain-name ALIASES the
            // property-access layer resolves onto `View1*`, the single
            // canonical store for a view's state (plan.md §3/§4) — seeding
            // both would give one value two places to go out of sync.
            ControlType::Viewer => {
                props.insert("Format".into(), PropValue::String("".into()));
                props.insert("Layout".into(), PropValue::String("Page".into()));
                props.insert("Fullscreen".into(), PropValue::Bool(false));
                props.insert("SplitMode".into(), PropValue::String("None".into()));
                // R21's divider position, as a percentage of the span the
                // two views divide. Only meaningful once `SplitMode` is set,
                // but always addressable — the same rule the `View2*` group
                // already follows.
                props.insert("SplitPercent".into(), PropValue::Int(crate::viewer::SPLIT_DEFAULT_PCT));
                props.insert("RenderAsHtml".into(), PropValue::Bool(true));
                // Conversation bubbles: a message appended as "user" or
                // "agent" is drawn in its own colour.
                for (key, value) in [
                    ("UserBubbleColor", crate::viewer::USER_BUBBLE_COLOR),
                    ("UserBubbleTextColor", crate::viewer::BUBBLE_TEXT_COLOR),
                    ("AgentBubbleColor", crate::viewer::AGENT_BUBBLE_COLOR),
                    ("AgentBubbleTextColor", crate::viewer::BUBBLE_TEXT_COLOR),
                ] {
                    props.insert(key.into(), PropValue::String(value.into()));
                }
                // The user's words in the bold face.
                props.insert("UserBubbleBold".into(), PropValue::Bool(false));
                props.insert("HistoryList".into(), PropValue::String("".into()));
                props.insert("Progress".into(), PropValue::Int(0));
                props.insert("LastError".into(), PropValue::String("".into()));
                for view in ["View1", "View2"] {
                    props.insert(format!("{view}Source"), PropValue::String("".into()));
                    props.insert(format!("{view}Page"), PropValue::Int(1));
                    props.insert(format!("{view}Zoom"), PropValue::Int(100));
                    // `ViewMode` replaces the original, control-wide
                    // `ShowThumbnails` bool (operator, 2026-09-18): `Full`/
                    // `Cards` are two mutually exclusive modes switched by
                    // toolbar buttons (spec.md R14) — and, like `Zoom`, PER
                    // VIEW: each split pane browses independently, one
                    // showing its document while the other browses that
                    // document's (or a different document's) cards. `CardSize`
                    // follows it into the per-view group for the same reason
                    // — one bottom-right slider per view, not one shared
                    // slider a second view's mode-switch would fight over.
                    // `ShowFilmstrip` joins them for the same reason again
                    // (operator, 2026-09-18): a control-wide filmstrip cannot
                    // mean anything once the two views can hold different
                    // documents, and R14.3 docks it to THAT view's content.
                    props.insert(format!("{view}ViewMode"), PropValue::String("Full".into()));
                    props.insert(format!("{view}CardSize"), PropValue::Int(55));
                    props.insert(format!("{view}ShowFilmstrip"), PropValue::Bool(false));
                    props.insert(format!("{view}ScrollPosition"), PropValue::Int(0));
                    props.insert(format!("{view}SearchText"), PropValue::String("".into()));
                    props.insert(format!("{view}SearchCaseSensitive"), PropValue::Bool(false));
                    props.insert(format!("{view}SearchHighlightEnabled"), PropValue::Bool(true));
                    props.insert(format!("{view}SearchCurrentMatch"), PropValue::Int(0));
                    props.insert(format!("{view}SearchMatchCount"), PropValue::Int(0));
                    props.insert(format!("{view}FindOpen"), PropValue::Bool(false));
                    // Spec 117 §11.2: how the view shows an insight. Saved with the form; the
                    // unprefixed names are view 1's, as for the other view properties.
                    for (name, default) in crate::viewer_insight::SETTINGS {
                        let value = if crate::viewer_insight::BOOL_SETTINGS.contains(&name) {
                            PropValue::Bool(default == "true")
                        } else {
                            PropValue::String(default.into())
                        };
                        props.insert(format!("{view}{name}"), value);
                    }
                }
            }

            // ── Charts ────────────────────────────────────────────────────────
            ControlType::BarChart
            | ControlType::LineChart
            | ControlType::PieChart
            | ControlType::AreaChart
            | ControlType::ScatterChart
            | ControlType::DonutChart
            | ControlType::RadarChart => {
                // Visual
                props.insert("Title".into(), PropValue::String("".into()));
                // The title's own type, independent of the chart's `FontSize`.
                // `0` means "follow the chart", which is what every chart drawn
                // before these existed does, so nothing moves until one is set.
                props.insert("TitleFontSize".into(), PropValue::Int(0));
                // Empty means "pick a colour that reads on the face" — the
                // behaviour the title has always had, which is why it cannot be
                // a plain colour default: a fixed grey is invisible on a dark
                // Monochrome face and near-invisible on a white one.
                props.insert("TitleColor".into(), PropValue::String("".into()));
                props.insert("ShowLegend".into(), PropValue::Bool(true));
                // Interactive legend: a click on an entry marks it (the chart then shows only the marked
                // entries); a second click unmarks it. Off by default. The marks are the runtime property
                // `MarkedSeries`. `AutoScaleVisible` (default on): the scale follows what is shown.
                props.insert("LegendInteractive".into(), PropValue::Bool(false));
                props.insert("AutoScaleVisible".into(), PropValue::Bool(true));
                props.insert("ShowGridLines".into(), PropValue::Bool(true));
                // Independent X/Y axis-line visibility (default on). A pie, a
                // donut or a radar has no X/Y axes, so it carries neither.
                if !matches!(
                    control_type,
                    ControlType::PieChart | ControlType::DonutChart | ControlType::RadarChart
                ) {
                    props.insert("ShowXAxis".into(), PropValue::Bool(true));
                    props.insert("ShowYAxis".into(), PropValue::Bool(true));
                }
                props.insert("ShowTooltips".into(), PropValue::Bool(true));
                props.insert("AnimateOnLoad".into(), PropValue::Bool(true));
                // Value animation (operator, 2026-09-02): when on, a chart whose
                // data changes TRAVELS from the values it is showing to the new
                // ones instead of cutting to them. Off by default — a chart that
                // is filled once should not spend two seconds arriving.
                props.insert("AnimateValues".into(), PropValue::Bool(false));
                // Milliseconds for that travel, whatever the series length: the
                // whole set moves together, so the chart takes the same time to
                // settle with four points or forty. Floored at 250 ms in
                // `chart::value_anim_ms` — below that the eye reads a jump.
                props.insert("AnimationDuration".into(), PropValue::Int(2000));
                // When true, the panel background fill and border frame are not
                // drawn — only the chart content (grid, axes, labels, data) shows,
                // letting the chart sit transparently on the form.
                props.insert("HideBackground".into(), PropValue::Bool(false));
                // Monochrome mode (spec 013): render data in tonal variations of a
                // single base colour instead of the multi-colour palette. Grid
                // visibility stays on the existing `ShowGridLines` prop.
                props.insert("Monochrome".into(), PropValue::Bool(false));
                props.insert(
                    "MonochromeColor".into(),
                    PropValue::String("#3F6FB5".into()),
                ); // medium blue
                   // Diagonal gradient: when on, data elements shade from ~20% lighter
                   // (top-left) to ~20% darker (bottom-right) of MonochromeColor.
                props.insert("MonochromeGradient".into(), PropValue::Bool(false));
                // A radar has no X/Y axes to caption: its axes are named by the
                // data's own labels.
                if !matches!(control_type, ControlType::RadarChart) {
                    props.insert("XAxisLabel".into(), PropValue::String("".into()));
                    props.insert("YAxisLabel".into(), PropValue::String("".into()));
                }
                props.insert(
                    "SeriesColors".into(),
                    PropValue::String("#4C9BE8,#E87A4C,#4CE87A,#E84C9B,#9B4CE8,#E8C84C".into()),
                ); // comma-sep hex
                   // Data binding — COBOL table
                props.insert("DataSource".into(), PropValue::String("".into())); // WS data-item name
                props.insert("DataCount".into(), PropValue::String("".into())); // count / tally item
                props.insert("LabelField".into(), PropValue::String("".into())); // sub-field for X labels
                props.insert("ValueFields".into(), PropValue::String("".into())); // comma-sep sub-fields for Y series
                props.insert("SeriesLabels".into(), PropValue::String("".into())); // display names for series
                                                                                   // COBOL paragraphs
                                                                                   // Bar/Line/Area specifics
                if matches!(control_type, ControlType::BarChart) {
                    props.insert("Horizontal".into(), PropValue::Bool(false));
                    // Several series pile up instead of standing side by side.
                    props.insert("Stacked".into(), PropValue::Bool(false));
                    props.insert("BarCornerRadius".into(), PropValue::Int(3));
                }
                if matches!(
                    control_type,
                    ControlType::LineChart | ControlType::AreaChart
                ) {
                    props.insert("Smooth".into(), PropValue::Bool(true));
                    props.insert("ShowPoints".into(), PropValue::Bool(true));
                    props.insert("PointRadius".into(), PropValue::Int(4));
                    if matches!(control_type, ControlType::AreaChart) {
                        props.insert("FillAlpha".into(), PropValue::Int(40)); // 0-100%
                        props.insert("Stacked".into(), PropValue::Bool(false));
                    }
                }
                // The frame border, like every other control's — and, charts
                // only, a two-colour gradient along a compass direction and a
                // soft blur outward (operator, 2026-09-19). The defaults
                // reproduce the 1 px line charts always drew, so nothing moves
                // on a form nobody restyled.
                props.insert("BorderStyle".into(), PropValue::String("Single".into()));
                props.insert("BorderWidth".into(), PropValue::Int(1));
                props.insert("BorderColor".into(), PropValue::String("#3C50A0".into()));
                props.insert("BorderGradientEnabled".into(), PropValue::Bool(false));
                props.insert(
                    "BorderGradientStartColor".into(),
                    PropValue::String("#3C50A0".into()),
                );
                props.insert(
                    "BorderGradientEndColor".into(),
                    PropValue::String("#8FB4FF".into()),
                );
                props.insert(
                    "BorderGradientDirection".into(),
                    PropValue::String("South".into()),
                );
                props.insert("BorderBlur".into(), PropValue::Int(0));
                // The border's own transparency (0 = opaque … 100 = invisible),
                // applied to the line, the gradient and the blur alike — separate
                // from the chart's `Transparency`, which reaches only the face.
                props.insert("BorderTransparency".into(), PropValue::Int(0));
                if matches!(
                    control_type,
                    ControlType::PieChart | ControlType::DonutChart
                ) {
                    props.insert("ShowLabels".into(), PropValue::Bool(true));
                    props.insert("LabelFormat".into(), PropValue::String("percent".into())); // percent | value | label
                    if matches!(control_type, ControlType::DonutChart) {
                        props.insert("InnerRadius".into(), PropValue::Int(40)); // % of outer radius
                    }
                }
                if matches!(control_type, ControlType::ScatterChart) {
                    props.insert("BubbleField".into(), PropValue::String("".into())); // field for bubble size
                    props.insert("BubbleScale".into(), PropValue::Int(20)); // max bubble radius px
                }
                // Radar: one spoke per label, one polygon per series, every
                // axis on one scale (`chart::radar_*`).
                if matches!(control_type, ControlType::RadarChart) {
                    props.insert("GridLevels".into(), PropValue::Int(5)); // rings, 1-10
                    props.insert("FillOpacity".into(), PropValue::Int(35)); // 0-100%
                    props.insert("ShowPoints".into(), PropValue::Bool(true));
                    props.insert("PointRadius".into(), PropValue::Int(3));
                    // The scale shared by every axis. `MaxValue` 0 means
                    // automatic, from the data.
                    props.insert("MinValue".into(), PropValue::Int(0));
                    props.insert("MaxValue".into(), PropValue::Int(0));
                    props.insert("ShowAxisValues".into(), PropValue::Bool(false));
                }
            }

            _ => {}
        }

        seed_theme_owned_appearance(&control_type, &mut props);
        seed_layout_props(&control_type, &mut props);

        // Spec 096/097 — the 3D-perspective properties, neutral: untilted, at the
        // reference distance, at full strength. Seeded for the display controls only; a
        // form saved before they existed keeps them absent (the loader is authoritative)
        // and every reader treats an absent one as this default.
        if control_type.has_perspective() {
            props.insert(ROTATE_X_PROP.into(), PropValue::Int(0));
            props.insert(ROTATE_Y_PROP.into(), PropValue::Int(0));
            props.insert(
                PERSPECTIVE_DISTANCE_PROP.into(),
                PropValue::Int(PERSPECTIVE_DISTANCE_REFERENCE),
            );
            props.insert(
                PERSPECTIVE_STRENGTH_PROP.into(),
                PropValue::Int(PERSPECTIVE_STRENGTH_MAX),
            );
            // Spec 098 — the corner pin, every corner where the tilt puts it.
            for key in PIN_PROPS.iter().flatten() {
                props.insert((*key).into(), PropValue::Int(0));
            }
        }

        if control_type.is_data_input_control() {
            props.insert(
                "ForegroundColor".into(),
                PropValue::String("#000000".into()),
            );
        }

        // WASM-004 T34 (operator, 2026-10-31) — the name a screen reader announces, on every control;
        // empty means the caption, the Label before it in tab order, or the Tooltip (`accessible.rs`).
        // Last, so that the Hyperlink keeps it where its own seeds put it.
        props
            .entry(crate::accessible::ACCESSIBLE_LABEL.into())
            .or_insert_with(|| PropValue::String(String::new()));

        Self {
            id: id_str,
            control_type,
            rect: Rect::new(x, y, w, h),
            tab_order: 0,
            z_order: 0,
            visible: true,
            enabled: true,
            properties: props,
            events: Vec::new(),
            children: Vec::new(),
            animations: Vec::new(),
            parent: None,
            tab: None,
            layer: None,
        }
    }

    /// `true` if this control can contain other controls (spec 012).
    pub fn is_container(&self) -> bool {
        matches!(
            self.control_type,
            ControlType::GroupBox | ControlType::Panel | ControlType::TabControl
        )
    }

    pub fn explicit_control_array_id(&self) -> Option<String> {
        if !matches!(self.control_type, ControlType::GroupBox) {
            return None;
        }
        if !self
            .get_prop("IsRepeatingGroup")
            .map(PropValue::as_bool)
            .unwrap_or(false)
        {
            return None;
        }

        let array_name = self
            .get_prop("ArrayName")
            .map(PropValue::as_str)
            .unwrap_or("")
            .trim();
        if array_name.is_empty() {
            Some(self.id.clone())
        } else {
            Some(array_name.to_owned())
        }
    }

    pub fn approved_binding_target_kind(&self) -> Option<ApprovedBindingTargetKind> {
        if self.explicit_control_array_id().is_some() {
            return Some(ApprovedBindingTargetKind::ControlArray);
        }
        self.control_type.approved_binding_target_kind()
    }

    pub fn binding_target_descriptor(&self) -> Option<BindingTargetDescriptor> {
        match self.approved_binding_target_kind()? {
            ApprovedBindingTargetKind::DataGrid => Some(BindingTargetDescriptor::DataGrid {
                control_id: self.id.clone(),
            }),
            ApprovedBindingTargetKind::Chart(chart_kind) => Some(BindingTargetDescriptor::Chart {
                control_id: self.id.clone(),
                chart_kind,
            }),
            ApprovedBindingTargetKind::ComboBox => Some(BindingTargetDescriptor::ComboBox {
                control_id: self.id.clone(),
            }),
            ApprovedBindingTargetKind::ListBox => Some(BindingTargetDescriptor::ListBox {
                control_id: self.id.clone(),
            }),
            ApprovedBindingTargetKind::ControlArray => {
                Some(BindingTargetDescriptor::ControlArray {
                    array_id: self
                        .explicit_control_array_id()
                        .unwrap_or_else(|| self.id.clone()),
                    member_control_ids: self
                        .children
                        .iter()
                        .map(|child| child.id.clone())
                        .collect(),
                })
            }
            ApprovedBindingTargetKind::ScalarControl => {
                Some(BindingTargetDescriptor::ScalarControl {
                    control_id: self.id.clone(),
                })
            }
            ApprovedBindingTargetKind::MarkerCollection => {
                Some(BindingTargetDescriptor::MarkerCollection {
                    control_id: self.id.clone(),
                })
            }
        }
    }

    /// The property a `ScalarControl` binding writes to: `Value` for
    /// Knob/Gauge, `Checked` for Switch. `None` for any other control type
    /// (spec 039 R21) — a caller checking this first is how a Guardian
    /// validation or an apply step tells "not a scalar target" from "a
    /// scalar target with no known property," which should never happen for
    /// an approved `ScalarControl` kind but is safer to make explicit than
    /// to default silently to one property name.
    pub fn scalar_binding_property(&self) -> Option<&'static str> {
        match self.control_type {
            ControlType::Knob | ControlType::Gauge => Some("Value"),
            ControlType::Switch => Some("Checked"),
            _ => None,
        }
    }

    /// The interior rectangle into which child controls are placed and clipped.
    /// Insets the control's `rect` for the border. GroupBox captions are painted
    /// later as overlays, while TabControl tabs reserve space based on
    /// `TabPosition`. Non-containers return their plain `rect` (spec 012).
    pub fn content_rect(&self) -> Rect {
        let r = self.rect;
        match self.control_type {
            ControlType::GroupBox => {
                // Children are clipped to the inner area: just inside the border on
                // every side. The caption is painted later as an overlay, so it
                // must not shrink the clipping area; otherwise the child clip
                // leaves a rectangular band that does not follow the rounded path.
                let b = 2;
                Rect::new(r.x + b, r.y + b, (r.w - 2 * b).max(0), (r.h - 2 * b).max(0))
            }
            ControlType::Panel => Rect::new(r.x + 2, r.y + 2, (r.w - 4).max(0), (r.h - 4).max(0)),
            ControlType::TabControl => {
                let inset = self.tab_strip_extent();
                match self.tab_position().as_str() {
                    "bottom" => {
                        Rect::new(r.x + 2, r.y + 2, (r.w - 4).max(0), (r.h - inset - 4).max(0))
                    }
                    "left" => Rect::new(
                        r.x + inset + 2,
                        r.y + 2,
                        (r.w - inset - 4).max(0),
                        (r.h - 4).max(0),
                    ),
                    "right" => {
                        Rect::new(r.x + 2, r.y + 2, (r.w - inset - 4).max(0), (r.h - 4).max(0))
                    }
                    _ => Rect::new(
                        r.x + 2,
                        r.y + inset + 2,
                        (r.w - 4).max(0),
                        (r.h - inset - 4).max(0),
                    ),
                }
            }
            _ => r,
        }
    }

    pub fn tab_position(&self) -> String {
        self.get_prop("TabPosition")
            .map(|v| v.as_str().to_ascii_lowercase())
            .unwrap_or_else(|| "top".to_string())
    }

    /// The tab font's size — the control's `FontSize`.
    fn tab_font_size(&self) -> f32 {
        crate::layout::fonts::resolve_font_size(self, 11.0, 6.0, 96.0)
    }

    /// Height of one tab: its label's line plus even padding above and below,
    /// never less than 26 (what every tab measured before labels set it).
    pub fn tab_strip_height(&self) -> i32 {
        ((self.tab_font_size() * 1.3 + 10.0).round() as i32).max(26)
    }

    /// The space between a tab's label and its left and right edges.
    ///
    /// Until 1.70.272 this was the GAP between neighbouring tabs and between
    /// the strip and the page; tabs now sit edge to edge and flow into the
    /// page, so the one spacing a tab has left is inside it.
    pub fn tab_padding(&self) -> i32 {
        self.get_prop("TabPadding")
            .map(|v| v.as_i64())
            .unwrap_or(16)
            .clamp(0, 64) as i32
    }

    /// How wide `label` sets in the tab font — an estimate by character class,
    /// because the model has no font to measure with and the geometry it feeds
    /// (the page area children are laid out in) must not depend on one. Wide
    /// enough that a label never outgrows its tab.
    pub fn tab_label_width(&self, label: &str) -> i32 {
        let fs = self.tab_font_size();
        let em: f32 = label
            .chars()
            .map(|c| match c {
                c if (c as u32) >= 0x2E80 => 1.0,
                'i' | 'l' | 'j' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.3,
                'f' | 't' | 'r' | ' ' | '(' | ')' | '/' | '-' => 0.4,
                'm' | 'w' | 'M' | 'W' => 0.85,
                c if c.is_uppercase() => 0.68,
                _ => 0.56,
            })
            .sum();
        (em * fs).ceil() as i32
    }

    /// Width of the tab that shows `label`: the label plus `TabPadding` on
    /// each side.
    pub fn tab_width(&self, label: &str) -> i32 {
        (self.tab_label_width(label) + 2 * self.tab_padding()).max(40)
    }

    pub fn tab_content_top_inset(&self) -> i32 {
        self.tab_strip_height()
    }

    /// How much of the control the tab strip takes, measured across it: the
    /// tab height on top/bottom, the widest tab on left/right (a side strip's
    /// tabs are all that wide, so their joined edges line up with the page).
    pub fn tab_strip_extent(&self) -> i32 {
        match self.tab_position().as_str() {
            "left" | "right" => {
                let tabs = self
                    .get_prop("Tabs")
                    .map(|v| v.as_str())
                    .unwrap_or_default();
                tabs.lines().map(|t| self.tab_width(t)).max().unwrap_or(80)
            }
            _ => self.tab_content_top_inset(),
        }
    }

    /// Whether the control is locked against mouse dragging on the design
    /// canvas (`Locked`, spec 056 R34). Keyboard and property-pane entry still
    /// move it. This was the boolean `Anchor` before 056; the loader migrates
    /// it ([`seed_layout_props`]).
    pub fn is_locked(&self) -> bool {
        self.get_prop("Locked").map(|v| v.as_bool()).unwrap_or(false)
    }

    /// The COBOL `PICTURE` this control's contents obey, as a template string.
    ///
    /// An explicit `Picture` property wins and **its own width is
    /// authoritative** — `MaximumLength` no longer bounds the field. With none
    /// set (including every `.cfrm` written before the property existed) the
    /// picture is `X(n)` sized from `MaximumLength`, or from the single-line /
    /// multiline default when that is 0.
    ///
    /// `None` on a control that holds no COBOL value of its own.
    pub fn effective_picture(&self) -> Option<String> {
        if self.control_type != ControlType::TextBox {
            return None;
        }
        if let Some(PropValue::String(s)) = self.get_prop("Picture") {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
        let max_len = self.get_prop("MaximumLength").map(|v| v.as_i64()).unwrap_or(0);
        let multiline = self
            .get_prop("Multiline")
            .map(|v| v.as_bool())
            .unwrap_or(false);
        Some(crate::picture::default_textbox_picture(max_len, multiline))
    }

    /// Does Enter in this control move the focus to the next control in the
    /// tab order, as Tab does?
    ///
    /// **Absent means yes** on the types that support it, so a `.cfrm` written
    /// before `EnterAsTab` existed behaves like a freshly dropped control. A
    /// multi-line TextBox never does: Enter is its new line.
    pub fn enter_as_tab(&self) -> bool {
        if !self.control_type.supports_enter_as_tab() {
            return false;
        }
        if self.control_type == ControlType::TextBox
            && self.get_prop("Multiline").map(|v| v.as_bool()).unwrap_or(false)
        {
            return false;
        }
        self.get_prop("EnterAsTab").map(|v| v.as_bool()).unwrap_or(true)
    }

    /// Does filling this TextBox to its length act as pressing Enter?
    ///
    /// The length is the one the box already enforces — the explicit
    /// `Picture`'s width, or `MaximumLength`. With neither there is no "full",
    /// so the property does nothing. Absent means no.
    pub fn auto_enter(&self) -> bool {
        self.control_type == ControlType::TextBox
            && self.get_prop("AutoEnter").map(|v| v.as_bool()).unwrap_or(false)
    }

    /// Spec 063 R65 — is this an `AgentObject` set to offer its model **no tools**
    /// (`ToolProtocol` = `None`)? The setting is the developer's; it is never guessed
    /// from the model's name.
    pub fn offers_no_tools(&self) -> bool {
        self.control_type == ControlType::AgentObject
            && self.get_prop("ToolProtocol").map(|v| v.as_str().trim().eq_ignore_ascii_case("None")).unwrap_or(false)
    }

    pub fn get_prop(&self, name: &str) -> Option<&PropValue> {
        self.properties.get(name).or_else(|| {
            let lower = name.to_ascii_lowercase();
            self.properties
                .iter()
                .find(|(k, _)| k.to_ascii_lowercase() == lower)
                .map(|(_, v)| v)
        })
    }

    /// 049 — does this SideMenu fill the window's whole vertical extent?
    /// **Absent means yes**: the property defaults to on, and a `.cfrm`
    /// written before it existed must behave like a freshly dropped SideMenu.
    /// Meaningless (and always `false`) on any other control type.
    /// `true` when this MenuBar is set to run the form's full width.
    ///
    /// Anything but the exact word `Responsive` — including a missing property,
    /// which is every form saved before it existed — means `Free`, so the
    /// default can only ever be "leave the bar where it was drawn".
    pub fn menu_bar_responsive(&self) -> bool {
        self.control_type == ControlType::MenuBar
            && self
                .get_prop("MenuBarStyle")
                .map(|v| v.as_str().trim().eq_ignore_ascii_case("Responsive"))
                .unwrap_or(false)
    }

    pub fn side_menu_full_height(&self) -> bool {
        if self.control_type != ControlType::SideMenu {
            return false;
        }
        self.get_prop("FullHeight").map(|v| v.as_bool()).unwrap_or(true)
    }

    /// 049 — does this SideMenu start collapsed? The designed state the
    /// application opens in; at run time the operator's remembered choice
    /// takes precedence. Absent means open. Always `false` off a SideMenu.
    pub fn side_menu_collapsed(&self) -> bool {
        self.control_type == ControlType::SideMenu
            && self.get_prop("Collapsed").map(|v| v.as_bool()).unwrap_or(false)
    }

    /// The collapsed icon rail's width for this SideMenu, in points
    /// (`CollapsedWidth`, operator request 2026-08-23). Floored at
    /// [`SIDE_MENU_MIN_COLLAPSED_WIDTH`] so the rail can never collapse into
    /// something an icon does not fit; a form designed before the property
    /// existed falls back to [`SIDE_MENU_COLLAPSED_WIDTH`], the width every
    /// surface has always shared.
    pub fn side_menu_collapsed_width(&self) -> f32 {
        self.get_prop("CollapsedWidth")
            .map(|v| v.as_i64() as f32)
            .filter(|w| *w > 0.0)
            // 24-200, the documented domain: the floor was enforced and the
            // ceiling was not (property audit, 2026-09-26).
            .map(|w| w.clamp(SIDE_MENU_MIN_COLLAPSED_WIDTH, 200.0))
            .unwrap_or(SIDE_MENU_COLLAPSED_WIDTH)
    }

    /// The height of the breadcrumb frame this SideMenu owns, in points.
    ///
    /// The strip is the SideMenu's chrome — it exists because the rail does,
    /// and it is styled from the rail's own palette — so its height is the
    /// rail's property too. Absent (a form written before the property
    /// existed) means [`DEFAULT_BREADCRUMB_HEIGHT`].
    pub fn breadcrumb_height(&self) -> f32 {
        if self.control_type != ControlType::SideMenu {
            return DEFAULT_BREADCRUMB_HEIGHT;
        }
        self.get_prop("BreadcrumbHeight")
            .map(|v| v.as_i64() as f32)
            .filter(|h| *h >= MIN_BREADCRUMB_HEIGHT)
            .unwrap_or(DEFAULT_BREADCRUMB_HEIGHT)
    }

    /// What a freshly created control of `kind` carries for `key`.
    ///
    /// An inspector row for a form saved before a property existed has nothing
    /// to show, and showing 0 is a lie: it reads as "off" while the renderer is
    /// happily using the real default. Reading the answer back from
    /// [`Control::new`] keeps ONE list of defaults rather than a second one
    /// that drifts.
    pub fn default_prop(kind: ControlType, key: &str) -> Option<PropValue> {
        Control::new("", kind, 0, 0).get_prop(key).cloned()
    }

    /// The breadcrumb text's OWN size, when the developer set one.
    ///
    /// `None` means the chain keeps following the rail's `FontSize`, which is
    /// what it always did — but that made the two impossible to set apart: the
    /// menu labels and the navigation chain are different text at different
    /// sizes, and one property could only ever move both.
    pub fn breadcrumb_font_size(&self) -> Option<f32> {
        if self.control_type != ControlType::SideMenu {
            return None;
        }
        self.get_prop("BreadcrumbFontSize")
            .map(|v| v.as_i64() as f32)
            .filter(|s| *s > 0.0)
            .map(|s| s.clamp(4.0, 200.0))
    }

    /// The breadcrumb toggle's OWN size, when the developer set one.
    ///
    /// `None` keeps the historical rule — the toggle is a square of the frame's
    /// height — which quietly tied the arrow to a property that is about the
    /// band, not about the control in it: raising the frame to make room for
    /// your own controls grew the arrow along with it.
    pub fn breadcrumb_icon_size(&self) -> Option<f32> {
        if self.control_type != ControlType::SideMenu {
            return None;
        }
        self.get_prop("BreadcrumbIconSize")
            .map(|v| v.as_i64() as f32)
            .filter(|s| *s > 0.0)
            .map(|s| s.clamp(8.0, 200.0))
    }

    /// The breadcrumb frame's own background colour, when the developer chose
    /// one. `None` — the default — means the strip keeps following the content
    /// pane's backdrop, so it reads as the top of the content area rather than
    /// as a band bolted above it.
    pub fn breadcrumb_background(&self) -> Option<String> {
        if self.control_type != ControlType::SideMenu {
            return None;
        }
        self.get_prop("BreadcrumbBackgroundColor")
            .map(|v| v.as_str().trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    /// 049 — the height of a SideMenu's footer pane, in points.
    pub fn side_menu_footer_height(&self) -> i32 {
        self.get_prop("FooterHeight")
            .map(|v| v.as_i64() as i32)
            .filter(|h| *h >= 0)
            .unwrap_or(DEFAULT_SIDE_MENU_FOOTER_H)
    }

    /// The height of a SideMenu's header pane (the logo band), in points.
    pub fn side_menu_header_height(&self) -> i32 {
        self.get_prop("HeaderHeight")
            .map(|v| v.as_i64() as i32)
            .filter(|h| *h >= 0)
            .unwrap_or(DEFAULT_SIDE_MENU_HEADER_H)
    }

    /// Spec 066 Phase B — the height of a SideMenu's header band, in points.
    /// `0` — the default, and what an absent or negative value reads as — is no
    /// band.
    pub fn side_menu_header_band_height(&self) -> i32 {
        self.get_prop("HeaderBandHeight")
            .map(|v| v.as_i64() as i32)
            .filter(|h| *h > 0)
            .unwrap_or(0)
    }

    /// Spec 066 Phase B — is this the Panel a SideMenu owns in its header band?
    /// A normal container to the developer, positioned by the rail, exactly as
    /// the footer Panel is.
    pub fn is_side_menu_header(&self) -> bool {
        self.control_type == ControlType::Panel
            && self
                .get_prop(SIDE_MENU_HEADER_PROP)
                .map(|v| v.as_bool())
                .unwrap_or(false)
    }

    /// 049 — is this the Panel a SideMenu owns in its footer pane?
    ///
    /// It is a normal container in every way that matters to the developer —
    /// selectable, editable, a drop target — but the sidebar owns its position
    /// and size, so the designer refuses to move, resize or delete it.
    pub fn is_side_menu_footer(&self) -> bool {
        self.control_type == ControlType::Panel
            && self
                .get_prop(SIDE_MENU_FOOTER_PROP)
                .map(|v| v.as_bool())
                .unwrap_or(false)
    }

    /// Is this one of the two Panels a Splitter owns — pane 1 or pane 2?
    ///
    /// Like the SideMenu's footer, it is a normal container to the developer
    /// (selectable, styleable, a drop target) but the splitter owns where it
    /// sits and how big it is: the division decides that, so the designer will
    /// not let it be dragged away from its half.
    pub fn is_splitter_pane(&self) -> bool {
        crate::splitter::pane_index(self).is_some()
    }

    pub fn set_prop(&mut self, name: impl Into<String>, value: impl Into<PropValue>) {
        let name = name.into();
        // A toggle's state has ONE key on this control (2026-08-31). Writing the
        // other spelling — `Checked` on a radio, which is what every caller
        // written before the rename says — lands on the canonical one instead
        // of adding a second key beside it. Two keys would be read in seeded
        // order, so the designed `Selected: false` would shadow a `Checked:
        // true` the caller had just written and the radio would stay dark.
        let name = if is_toggle_state_property(&self.control_type, &name) {
            selection_property(&self.control_type).to_owned()
        } else {
            name
        };
        if !self.properties.contains_key(&name) {
            if let Some(existing) = self
                .properties
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&name))
                .cloned()
            {
                self.properties.shift_remove(&existing);
            }
        }
        self.properties.insert(name, value.into());
    }

    pub fn display_text(&self) -> String {
        self.get_prop("Caption")
            .or_else(|| self.get_prop("Text"))
            .map(|v| v.to_string())
            .unwrap_or_else(|| self.id.clone())
    }

    /// Bind an event to a paragraph name (legacy API — paragraph is auto-derived in v1.0).
    pub fn bind_event(&mut self, event: impl Into<String>, paragraph: impl Into<String>) {
        let event_s = event.into();
        let para = paragraph.into();
        self.events.retain(|e| e.event != event_s);
        self.events.push(EventBinding::new(event_s, para));
    }

    /// Ensure the control has an `EventBinding` for the given event, creating
    /// one with an auto-derived paragraph name if absent. Returns a mutable ref.
    pub fn ensure_event(&mut self, event: &str) -> &mut EventBinding {
        if !self.events.iter().any(|e| e.event == event) {
            self.events.push(EventBinding::for_control(&self.id, event));
        }
        self.events.iter_mut().find(|e| e.event == event).unwrap()
    }

    /// Add an animation definition. Replaces any existing animation with the same name.
    pub fn add_animation(&mut self, anim: AnimationDef) {
        self.animations.retain(|a| a.name != anim.name);
        self.animations.push(anim);
    }

    /// Seed one control for **Neumorphic Light** (operator ruling, 2026-09-02).
    ///
    /// Four rules, and a Label is the exception to three of them:
    ///
    /// | | |
    /// |---|---|
    /// | Corner radius | **10 px**, every control |
    /// | Drop shadow | **on**, every control **except a Label** |
    /// | Border style | **None**, every control |
    /// | Label | **fully transparent**, with a high-contrast ink |
    ///
    /// A Label is frameless by nature — its glyphs *are* its face. Giving it
    /// the register's surface made it an opaque card sitting in the form, and
    /// giving it a relief made that card float. Transparent with dark ink is
    /// what a caption on a soft-UI surface should look like, and the ink is
    /// seeded explicitly rather than left to the `#FFFFFF` sentinel so it is
    /// visible in the property grid as a real value.
    pub fn apply_neumorphic_defaults(&mut self) {
        let is_label = matches!(self.control_type, ControlType::Label);
        self.set_prop(
            "BackgroundColor",
            PropValue::String(if is_label {
                // Zero alpha. `paint::user_background_color` already discards a
                // colour with `a == 0`, so this reads downstream as "no face of
                // its own" — the Label's text then inks against the FORM's
                // backdrop, which is what makes it high-contrast by
                // construction rather than by a guessed constant.
                TRANSPARENT_COLOR.into()
            } else {
                NEUMORPHIC_SURFACE_COLOR.into()
            }),
        );
        // A Label is deliberately NOT in the force-black list. Its high-contrast
        // ink comes from the branch below, which remaps only the white default
        // — a colour the developer actually chose survives the switch (R9), and
        // asserting exactly that is what `dark_to_light_style_switch_keeps_
        // label_contrast` exists for.
        if self.control_type.uses_neumorphic_black_foreground() {
            self.set_prop("ForegroundColor", PropValue::String("#000000".into()));
        } else if self
            .get_prop("ForegroundColor")
            .map(|v| {
                let t = v.as_str().trim().trim_start_matches('#');
                t.eq_ignore_ascii_case("FFFFFF") || t.eq_ignore_ascii_case("FFFFFFFF")
            })
            .unwrap_or(false)
        {
            // Coming from Neumorphic Dark (which forces every foreground to
            // white): white text on the light surface has no contrast. Only the
            // dark style's own default is remapped — a user-chosen colour
            // (red, blue, …) is left alone.
            self.set_prop("ForegroundColor", PropValue::String("#000000".into()));
        }
        self.set_prop("CornerRadius", PropValue::Int(NEUMORPHIC_CORNER_RADIUS));
        // The register's relief IS the control's edge, so a drawn border on top
        // of it reads as a seam around the shape.
        self.set_prop("BorderStyle", PropValue::String("None".into()));
        self.set_prop("ShadowEnabled", PropValue::Bool(!is_label));
        self.set_prop("ShadowLightColor", PropValue::String("#FFFFFFFF".into()));
        self.set_prop("ShadowOpacity", PropValue::Int(6));
        self.set_prop("ShadowDirection", PropValue::String("SouthEast".into()));
        self.set_prop("ShadowDistance", PropValue::Int(7));
        self.set_prop("ShadowBlur", PropValue::Bool(true));
        self.set_prop("ShadowBlurStrength", PropValue::Int(8));
        // A transparent Label paints no face, so a gradient on it would be a
        // fill it has just been told not to have.
        self.set_prop("BackgroundGradientEnabled", PropValue::Bool(!is_label));
        self.set_prop(
            "BackgroundGradientStartColor",
            PropValue::String(NEUMORPHIC_GRADIENT_START.into()),
        );
        self.set_prop(
            "BackgroundGradientEndColor",
            PropValue::String(NEUMORPHIC_GRADIENT_END.into()),
        );
        self.set_prop(
            "BackgroundGradientDirection",
            PropValue::String("South".into()),
        );
    }

    /// Seed one control for **Neumorphic Dark** — the same four rules as
    /// [`apply_neumorphic_defaults`](Self::apply_neumorphic_defaults), extended
    /// to the dark register by the operator on 2026-09-02.
    ///
    /// The Label's "high contrast ink" half needs nothing extra here: this
    /// style already forces white on every control, and white on the dark form
    /// ground (`#36383E`) measures 11.7:1. What a Label needed was the other
    /// half — no face and no relief, so a caption stops being an opaque card
    /// floating over the surface.
    pub fn apply_neumorphic_dark_defaults(&mut self) {
        let is_label = matches!(self.control_type, ControlType::Label);
        self.set_prop(
            "BackgroundColor",
            PropValue::String(if is_label {
                TRANSPARENT_COLOR.into()
            } else {
                NEUMORPHIC_DARK_SURFACE_COLOR.into()
            }),
        );
        // Unconditional, unlike the light register: this style has always
        // forced white on every control, and `dark_to_light_style_switch_keeps_
        // label_contrast` asserts exactly that as the thing the light switch
        // then has to remap.
        self.set_prop("ForegroundColor", PropValue::String("#FFFFFFFF".into()));
        self.set_prop("CornerRadius", PropValue::Int(NEUMORPHIC_CORNER_RADIUS));
        self.set_prop("BorderStyle", PropValue::String("None".into()));
        self.set_prop("ShadowEnabled", PropValue::Bool(!is_label));
        self.set_prop("ShadowOpacity", PropValue::Int(6));
        self.set_prop("ShadowColor", PropValue::String("#000000FF".into()));
        self.set_prop(
            "ShadowLightColor",
            PropValue::String(NEUMORPHIC_DARK_LIGHT_SHADOW.into()),
        );
        self.set_prop("ShadowDirection", PropValue::String("SouthEast".into()));
        self.set_prop("ShadowDistance", PropValue::Int(7));
        self.set_prop("ShadowBlur", PropValue::Bool(true));
        self.set_prop("ShadowBlurStrength", PropValue::Int(8));
        // A transparent Label paints no face, so a gradient on it would be a
        // fill it has just been told not to have.
        self.set_prop("BackgroundGradientEnabled", PropValue::Bool(!is_label));
        self.set_prop(
            "BackgroundGradientStartColor",
            PropValue::String(NEUMORPHIC_DARK_GRADIENT_START.into()),
        );
        self.set_prop(
            "BackgroundGradientEndColor",
            PropValue::String(NEUMORPHIC_DARK_GRADIENT_END.into()),
        );
        self.set_prop(
            "BackgroundGradientDirection",
            PropValue::String("South".into()),
        );
    }

    /// The Spatial look on one control: the Neumorphic Dark faces — dark
    /// gradient, soft shadow, no border, white text — with the faces of buttons
    /// and containers see-through, so the window's glass shows in them while
    /// what they hold keeps its own colours. One definition with Neumorphic
    /// Dark, so the two cannot drift apart.
    pub fn apply_spatial_defaults(&mut self) {
        self.apply_neumorphic_dark_defaults();
        if matches!(self.control_type, ControlType::Button | ControlType::Panel | ControlType::GroupBox) {
            self.set_prop("BackgroundColor", PropValue::String(SPATIAL_FACE_COLOR.into()));
            self.set_prop("BackgroundGradientStartColor", PropValue::String(SPATIAL_FACE_GRADIENT_START.into()));
            self.set_prop("BackgroundGradientEndColor", PropValue::String(SPATIAL_FACE_GRADIENT_END.into()));
        }
    }

    /// Put every [`THEME_OWNED_PROPS`] entry back to what a **new** control of
    /// this type carries, so a style switch starts from a clean surface rather
    /// than the previous style's stamps.
    ///
    /// Operator rule, 2026-08-21: *"No property is left behind if the new form
    /// default property for a control or the form is different from the one
    /// already applied for the old theme."* Without this, switching Neumorphic
    /// → Classic kept the neumorphic surface colour, black ink, 15 px corners
    /// and the whole shadow set on every control — a form that had visibly
    /// changed theme and had not.
    ///
    /// A property the fresh control does not carry at all is **removed**, not
    /// blanked: that is what "as new" means, and a leftover `ShadowColor` from
    /// Neumorphic Dark is exactly the kind of residue this exists to clear.
    ///
    /// # What is NOT reset, and why
    ///
    /// A value the **developer chose** is left exactly as it is. That is an
    /// older operator rule (2026-07-28: *"a developer-chosen foreground
    /// survives the switch"*) and it does not contradict the newer one — the
    /// newer rule is about the *previous theme's* leftovers, not about the
    /// developer's work. The two are told apart by asking whether the current
    /// value is one a theme could have written: [`Self::theme_stamped_values`]
    /// runs the appliers on a fresh control of this type and collects what each
    /// one produces. Anything else was typed by a human and is theirs.
    pub fn reset_theme_owned_props(&mut self) {
        let fresh = Control::new(&self.id, self.control_type.clone(), 0, 0);
        let stamped = self.theme_stamped_values();
        for key in THEME_OWNED_PROPS {
            // Only the previous theme's own marks are wiped.
            let current = self.get_prop(key).cloned();
            let is_theme_mark = match &current {
                Some(v) => stamped
                    .get(*key)
                    .map(|values| values.iter().any(|s| prop_values_match(s, v)))
                    .unwrap_or(false),
                None => true,
            };
            if !is_theme_mark {
                continue;
            }
            // A PROPERTY IS NEVER REMOVED (operator ruling, 2026-09-03).
            //
            // This used to `shift_remove` the key when the fresh control had no
            // seed for it, on the reading that "no seed" means "this control
            // does not have this property". It does not: the property exists,
            // the control simply has no opinion about its value — and removing
            // it takes the row out of the inspector, so a developer loses the
            // ABILITY to set it because of a theme switch they made for an
            // unrelated reason. That is how a Label kept losing its corner
            // radius.
            //
            // Restore the seed where there is one; where there is none, leave
            // the value alone. The lasting answer is that every control seeds
            // every theme-owned property, at which point this branch never
            // runs — see spec 016 Q2, the theme-defaults table.
            if let Some(v) = fresh.get_prop(key) {
                let v = v.clone();
                self.set_prop(*key, v);
            }
        }
    }

    /// Every value a theme or glass style could have written into each
    /// [`THEME_OWNED_PROPS`] entry for a control of this type.
    ///
    /// Derived by running the appliers rather than listed by hand, so a style
    /// that starts stamping a new colour is covered the day it does — a
    /// hand-written table would silently stop recognising its own marks.
    fn theme_stamped_values(&self) -> std::collections::HashMap<&'static str, Vec<PropValue>> {
        let mut out: std::collections::HashMap<&'static str, Vec<PropValue>> =
            std::collections::HashMap::new();
        let fresh = Control::new(&self.id, self.control_type.clone(), 0, 0);
        let mut candidates = vec![fresh.clone()];
        for style in [GlassStyle::Neumorphic, GlassStyle::NeumorphicDark] {
            // From a FRESH control, so what is collected is what the style
            // writes rather than what it happens to leave from a former one.
            let mut c = fresh.clone();
            match style {
                GlassStyle::Neumorphic => c.apply_neumorphic_defaults(),
                GlassStyle::NeumorphicDark => c.apply_neumorphic_dark_defaults(),
                _ => {}
            }
            candidates.push(c);
        }
        let mut spatial = fresh.clone();
        spatial.apply_spatial_defaults();
        candidates.push(spatial);
        for key in THEME_OWNED_PROPS {
            let values: Vec<PropValue> = candidates
                .iter()
                .filter_map(|c| c.get_prop(key).cloned())
                .collect();
            out.insert(*key, values);
        }
        out
    }

    pub fn apply_glass_style_defaults(&mut self, style: GlassStyle) {
        self.apply_glass_style_defaults_with(style, None);
    }

    /// [`Self::apply_glass_style_defaults`], with the project's own table for
    /// this theme laid over the shipped one (spec 016 Q2).
    ///
    /// The table is the source of truth (operator, 2026-09-03): the built-in
    /// appliers are the values PowerRustCOBOL *ships*, and the project's table
    /// is what this project has decided they are. So the shipped stamp goes on
    /// first and the table over it, property by property — a table that names
    /// three properties adjusts three and leaves the rest as they came.
    ///
    /// A value the DEVELOPER chose on a particular control is still untouched:
    /// `reset_theme_owned_props` only clears marks a theme could have written,
    /// which is what lets a form using a theme override it (operator, same
    /// ruling).
    pub fn apply_glass_style_defaults_with(
        &mut self,
        style: GlassStyle,
        defaults: Option<&ThemeDefaults>,
    ) {
        // Reset first, then stamp: the target's defaults are what a NEW control
        // would carry, which is not the same as "the old values plus whatever
        // the new style happens to write".
        self.reset_theme_owned_props();
        match style {
            GlassStyle::Neumorphic => self.apply_neumorphic_defaults(),
            GlassStyle::NeumorphicDark => self.apply_neumorphic_dark_defaults(),
            GlassStyle::Classic | GlassStyle::Enhanced => {}
        }
        if let Some(d) = defaults {
            d.apply_to(self);
        }
    }


    /// Remove an animation by name.
    pub fn remove_animation(&mut self, name: &str) {
        self.animations.retain(|a| a.name != name);
    }
}

// ── BgImageMode ───────────────────────────────────────────────────────────────

/// Which Liquid Glass recipe to use for control surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlassStyle {
    /// Original frosted-glass look (shadow + gradient fill + rim stroke).
    #[default]
    Classic,
    /// Enhanced stack: adds inner stroke, full highlight band, micro-noise,
    /// and structural state changes per the Liquid Glass spec.
    Enhanced,
    /// Neumorphic ("soft UI"): dual opposing soft shadows (light top-left,
    /// dark bottom-right) on a flat matte surface. Depth from illumination,
    /// not transparency.
    Neumorphic,
    /// Dark soft-UI variant with charcoal surfaces and non-white highlights.
    NeumorphicDark,
}

impl GlassStyle {
    /// Every selectable style, in the exact spelling `from_str` accepts and
    /// `as_str` returns. Agents are shown this list so they never invent an
    /// identifier — `from_str` silently falls back to `Classic`, so a wrong
    /// spelling is not an error the caller can observe.
    pub const ALL: &'static [&'static str] = &[
        "Classic",
        "Enhanced",
        "Neumorphic Light",
        "Neumorphic Dark",
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GlassStyle::Classic => "Classic",
            GlassStyle::Enhanced => "Enhanced",
            GlassStyle::Neumorphic => "Neumorphic Light",
            GlassStyle::NeumorphicDark => "Neumorphic Dark",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "Enhanced" => GlassStyle::Enhanced,
            "Neumorphic" | "Neumorphic Light" => GlassStyle::Neumorphic,
            "Neumorphic Dark" => GlassStyle::NeumorphicDark,
            _ => GlassStyle::Classic,
        }
    }

    pub fn is_neumorphic(self) -> bool {
        matches!(self, GlassStyle::Neumorphic | GlassStyle::NeumorphicDark)
    }
}

impl ControlType {
    /// The types Tab (and Enter, where enabled) can land on at run time.
    pub fn is_tab_stop(&self) -> bool {
        matches!(
            self,
            ControlType::Button
                | ControlType::TextBox
                | ControlType::CheckBox
                | ControlType::RadioButton
                | ControlType::ListBox
                | ControlType::ComboBox
                | ControlType::DataGrid
                | ControlType::DateTimePicker
                | ControlType::NumericUpDown
                | ControlType::TreeView
                | ControlType::Slider
                | ControlType::TabControl
                // WASM-006 R9 — a link keeps the focus and Enter follows it.
                | ControlType::Hyperlink
                | ControlType::Custom { .. }
        )
    }

    /// The types that hold a place in the form's tab order: every tab stop,
    /// plus `Label`. A Label cannot keep the focus — when Tab or Enter reaches
    /// one it raises `onGotFocus` and the focus walks straight on to the next
    /// control — but it is numbered beside its field so the order reads the
    /// way the form does, and so a screen reader can announce it.
    pub fn takes_tab_order(&self) -> bool {
        self.is_tab_stop() || matches!(self, ControlType::Label)
    }

    /// The types whose Enter key may move to the next control, as Tab does.
    /// Controls that use Enter for themselves — a multi-line TextBox, a
    /// ListBox, a DataGrid, a TreeView — are not among them.
    pub fn supports_enter_as_tab(&self) -> bool {
        matches!(
            self,
            ControlType::TextBox
                | ControlType::ComboBox
                | ControlType::NumericUpDown
                | ControlType::DateTimePicker
                | ControlType::CheckBox
                | ControlType::RadioButton
        )
    }

    pub fn is_data_input_control(&self) -> bool {
        matches!(
            self,
            ControlType::TextBox
                | ControlType::CheckBox
                | ControlType::RadioButton
                | ControlType::ListBox
                | ControlType::ComboBox
                | ControlType::DataGrid
                | ControlType::DateTimePicker
                | ControlType::NumericUpDown
                | ControlType::TreeView
                | ControlType::Slider
                | ControlType::Knob
                | ControlType::Switch
        )
    }

    pub fn uses_neumorphic_black_foreground(&self) -> bool {
        self.is_data_input_control()
            || matches!(self, ControlType::Button | ControlType::TabControl)
    }
}

/// How the form background image is scaled / tiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BgImageMode {
    /// Stretch to fill the form rectangle (may distort).
    #[default]
    Stretch,
    /// Tile the image across the form (repeat like wallpaper).
    Tile,
    /// Center the image without scaling.
    Center,
    /// Scale uniformly to cover the entire form (may clip edges).
    Fill,
    /// Scale uniformly to fit fully inside the form (may leave empty margins).
    Fit,
}

impl BgImageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            BgImageMode::Stretch => "Stretch",
            BgImageMode::Tile => "Tile",
            BgImageMode::Center => "Center",
            BgImageMode::Fill => "Fill",
            BgImageMode::Fit => "Fit",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "Tile" => BgImageMode::Tile,
            "Center" => BgImageMode::Center,
            "Fill" => BgImageMode::Fill,
            "Fit" => BgImageMode::Fit,
            _ => BgImageMode::Stretch,
        }
    }
    pub fn all() -> &'static [&'static str] {
        &["Stretch", "Tile", "Center", "Fill", "Fit"]
    }
}

// ── Form COBOL structure (spec 005) ───────────────────────────────────────────

/// Editable raw-COBOL blocks woven into the form's generated outer program,
/// besides WORKING-STORAGE (which is [`Form::user_ws_source`]). The developer
/// writes normal COBOL — including `GLOBAL`/`EXTERNAL` clauses; codegen inserts
/// each non-empty block into the matching division/section. (BASED-STORAGE and
/// CONSTANT are intentionally out of scope.)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CobolStructure {
    /// ENVIRONMENT DIVISION → CONFIGURATION SECTION → `SPECIAL-NAMES`.
    pub special_names: String,
    /// ENVIRONMENT DIVISION → CONFIGURATION SECTION → `REPOSITORY` (COBOL-2002;
    /// the Rust-FFI type bindings live here).
    pub repository: String,
    /// ENVIRONMENT DIVISION → INPUT-OUTPUT SECTION → `FILE-CONTROL`.
    pub file_control: String,
    /// DATA DIVISION → `FILE SECTION`.
    pub file_section: String,
}

/// The curated "first-cut" Rust-FFI bridge: basic Rust types declared as COBOL
/// classes in `REPOSITORY` form. The literal is the type's path in the Rust
/// hierarchy (analogous to `System.String` in .NET), so a data item can be
/// `USAGE OBJECT REFERENCE RUST-STRING`. New forms start with these.
/// The table itself lives in [`cobolt_ast::rust_types`] — semantic analysis
/// needs the same answer about which `Rust.*` types exist (spec 041 R8), and a
/// second copy here would drift the moment either side gained a type.
pub fn default_repository() -> String {
    cobolt_ast::rust_types::SHIPPED_RUST_TYPES
        .iter()
        .map(|(name, path)| format!("           CLASS {name} IS \"{path}\""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A developer-written named procedure on a form. Woven as a nested program in
/// the form's outer program, callable by name from event handlers and from other
/// user procedures, and able to see the form's `GLOBAL` data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserProcedure {
    /// Procedure name (the nested PROGRAM-ID / CALL target).
    pub name: String,
    /// Full COBOL body (`ENVIRONMENT DIVISION` … `PROCEDURE DIVISION` +
    /// statements), like an event handler's `code`.
    pub code: String,
}

// ── Form ─────────────────────────────────────────────────────────────────────

/// Initial window state of a running form (spec 037 R13). Orthogonal to
/// `Form::full_screen` (R14): leaving fullscreen returns to this state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowState {
    #[default]
    Normal,
    Minimized,
    Maximized,
}

impl WindowState {
    pub fn as_str(self) -> &'static str {
        match self {
            WindowState::Normal => "Normal",
            WindowState::Minimized => "Minimized",
            WindowState::Maximized => "Maximized",
        }
    }

    /// Lenient parse; anything unrecognised is Normal so old/hand-edited
    /// `.cfrm` files never fail to load over this field.
    pub fn from_str(value: &str) -> Self {
        let v = value.trim();
        if v.eq_ignore_ascii_case("Minimized") {
            WindowState::Minimized
        } else if v.eq_ignore_ascii_case("Maximized") {
            WindowState::Maximized
        } else {
            WindowState::Normal
        }
    }
}

/// How a form may be loaded (spec 049 R1).
///
/// `Standalone` is the default, and it is what every `.cfrm` written before this
/// field parses to — so an existing project keeps opening one window per form
/// and nothing about it changes (049 R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormFormat {
    /// Its own OS window, per spec 037. Reached by `OpenFormSync`/`OpenFormAsync`.
    #[default]
    Standalone,
    /// Loaded into the application shell's ContentPane by a menu item.
    Embedded,
    /// Valid on either path — a reusable lookup screen that is a modal dialog in
    /// one place and a pane occupant in another.
    Both,
}

impl FormFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            FormFormat::Standalone => "Standalone",
            FormFormat::Embedded => "Embedded",
            FormFormat::Both => "Both",
        }
    }

    /// Lenient parse; anything unrecognised is `Standalone`, so an old or
    /// hand-edited `.cfrm` never fails to load over this field.
    pub fn from_str(value: &str) -> Self {
        let v = value.trim();
        if v.eq_ignore_ascii_case("Embedded") {
            FormFormat::Embedded
        } else if v.eq_ignore_ascii_case("Both") {
            FormFormat::Both
        } else {
            FormFormat::Standalone
        }
    }

    /// May a menu item load this form into the ContentPane? (049 R17)
    pub fn allows_embedded(self) -> bool {
        matches!(self, FormFormat::Embedded | FormFormat::Both)
    }

    /// May `OpenFormSync`/`OpenFormAsync` open this form as a window? (049 R17)
    pub fn allows_standalone(self) -> bool {
        matches!(self, FormFormat::Standalone | FormFormat::Both)
    }
}

/// How this form's own face looks while a Sync-opened (modal) child of ITS
/// blocks it (051 R19/R28) — a child window, or a modal opened by a
/// ContentPane occupant blocking the shell underneath it. Either way `blocked`
/// already disables input (`ui.disable()`); this only controls the paint on
/// top of that, so the operator can SEE the form is waiting, not just fail to
/// click it.
///
/// `SemiTransparent` is the default, and it is what every `.cfrm` written
/// before this field parses to — the closest match to the fade `disable()`
/// already gave every blocked form before this property existed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModalOverlayStyle {
    /// No layer at all — the default. The form still BEHAVES blocked while a
    /// Sync-opened child lives (input refused, focus returned to the child);
    /// it just does not look any different. An Async-opened child never
    /// blocks its opener, so for it every style reads as `None`.
    #[default]
    None,
    /// A light grey layer (25 % opaque) over the whole form — the form keeps
    /// exactly the transparency it was designed with; only this layer dims.
    SemiTransparent,
    /// The same grey layer, heavier (~60 % opaque) — the classic dimmed /
    /// greyed-out modal backdrop.
    Greyed,
}

impl ModalOverlayStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            ModalOverlayStyle::None => "None",
            ModalOverlayStyle::SemiTransparent => "SemiTransparent",
            ModalOverlayStyle::Greyed => "Greyed",
        }
    }

    /// Lenient parse; anything unrecognised is `None` (the default), so an
    /// old or hand-edited `.cfrm` never fails to load over this field.
    pub fn from_str(value: &str) -> Self {
        let v = value.trim();
        if v.eq_ignore_ascii_case("Greyed") {
            ModalOverlayStyle::Greyed
        } else if v.eq_ignore_ascii_case("SemiTransparent") {
            ModalOverlayStyle::SemiTransparent
        } else {
            ModalOverlayStyle::None
        }
    }
}

/// Which edge of its OPENER a window docks to (form `DockToOpener`, operator
/// 2026-10-04). A docked window sits just outside that edge, centred along
/// it, `DockGap` pixels away; when the opener moves or changes size the docked
/// window follows, once per change, so the gaps stay as designed. It never
/// moves its opener. A floating toolbar above a dashboard, a tab strip below
/// it, a rail beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockEdge {
    /// Not docked — the default: the window goes where its StartPosition or
    /// its opener puts it, and moves alone.
    #[default]
    None,
    Top,
    Bottom,
    Left,
    Right,
}

impl DockEdge {
    pub const ALL: [DockEdge; 5] = [DockEdge::None, DockEdge::Top, DockEdge::Bottom, DockEdge::Left, DockEdge::Right];

    pub fn as_str(self) -> &'static str {
        match self {
            DockEdge::None => "None",
            DockEdge::Top => "Top",
            DockEdge::Bottom => "Bottom",
            DockEdge::Left => "Left",
            DockEdge::Right => "Right",
        }
    }

    /// Lenient parse; anything unrecognised is `None`.
    pub fn from_str(value: &str) -> Self {
        let v = value.trim();
        DockEdge::ALL
            .into_iter()
            .find(|e| e.as_str().eq_ignore_ascii_case(v))
            .unwrap_or_default()
    }
}

/// Where a window docked to `edge` of its opener goes: just outside that
/// edge, `gap` away, centred along it. `opener` is the opener's outer rect
/// `(x, y, width, height)`, `window` the docked window's outer size. `None`
/// when it is not docked.
pub fn dock_position(
    edge: DockEdge,
    gap: f32,
    opener: (f32, f32, f32, f32),
    window: (f32, f32),
) -> Option<(f32, f32)> {
    let (ox, oy, ow, oh) = opener;
    let (ww, wh) = window;
    let across_x = ox + (ow - ww) / 2.0;
    let across_y = oy + (oh - wh) / 2.0;
    Some(match edge {
        DockEdge::None => return None,
        DockEdge::Top => (across_x, oy - gap - wh),
        DockEdge::Bottom => (across_x, oy + oh + gap),
        DockEdge::Left => (ox - gap - ww, across_y),
        DockEdge::Right => (ox + ow + gap, across_y),
    })
}

/// The inner size a window docked to `edge` with `DockLength` (`length_percent`
/// of its opener's edge) takes: the opener's outer `(width, height)` scaled
/// along that edge; the other axis keeps `window`'s. `frame` is how much the
/// window's outer size exceeds its inner size, so the OUTER length is the
/// share. `None` when not docked or the length is 0 (the designed size).
pub fn dock_size(
    edge: DockEdge,
    length_percent: u32,
    opener: (f32, f32),
    window: (f32, f32),
    frame: (f32, f32),
) -> Option<(f32, f32)> {
    if length_percent == 0 {
        return None;
    }
    let f = length_percent.min(100) as f32 / 100.0;
    match edge {
        DockEdge::None => None,
        DockEdge::Top | DockEdge::Bottom => Some(((opener.0 * f - frame.0).max(64.0), window.1)),
        DockEdge::Left | DockEdge::Right => Some((window.0, (opener.1 * f - frame.1).max(64.0))),
    }
}

/// The size a window with `ScreenFill` (a percentage of the screen, operator
/// 2026-10-04) opens at: that share of `screen` on each axis, kept within the
/// window's own limits — a responsive form's smallest layout (`min`) and
/// largest (`max`). `None` for 0, which keeps the designed size.
pub fn screen_fill_size(
    fill_percent: u32,
    screen: (f32, f32),
    min: (f32, f32),
    max: (f32, f32),
) -> Option<(f32, f32)> {
    if fill_percent == 0 {
        return None;
    }
    let f = fill_percent.min(100) as f32 / 100.0;
    let axis = |screen: f32, min: f32, max: f32| (screen * f).min(max).max(min).max(64.0);
    Some((axis(screen.0, min.0, max.0), axis(screen.1, min.1, max.1)))
}

/// A window docked to the main window, as [`fit_window_group`] sees it: the
/// edge it sits on, its gap, and its outer thickness across that edge (its
/// height on Top/Bottom, its width on Left/Right), in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockedExtent {
    pub edge: DockEdge,
    pub gap: f32,
    pub across: f32,
}

/// Where and how large the main window goes so that it and every window docked
/// to it are all on the screen ([`fit_window_group`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupFit {
    /// The application's zoom: 1 when the group fits at its own size, less
    /// when even the smallest layout of the group is larger than the screen.
    pub zoom: f32,
    /// The main window's inner size, in points at `zoom`.
    pub inner: (f32, f32),
    /// The main window's outer top-left corner, in screen points (unzoomed).
    pub pos: (f32, f32),
}

/// The smallest the application is ever zoomed to, so a tiny screen does not
/// turn the forms into something nobody can read.
pub const GROUP_MIN_ZOOM: f32 = 0.5;

/// Fit the main window and the windows docked to it on a screen (operator,
/// 2026-10-04: "I was supposed to be able to see all forms no matter what the
/// resolution"). `area` is the usable screen `(x, y, width, height)` in screen
/// points — without the menu bar and the dock or task bar. `frame` is how much
/// the main window's outer size exceeds its inner size, in screen points.
/// `min`/`max`/`current` are the main window's inner limits and size in points;
/// `current_pos` its outer corner in screen points.
///
/// With `place` (the first fit, and every time the screen changes)
/// `ScreenFill` is a share of the screen for the whole group, and `start`
/// places the group; otherwise the size is kept and the group is only pulled
/// back onto the screen. The main window shrinks — never below its smallest
/// layout — before anything is zoomed; only a group whose smallest layout is
/// still too large zooms, down to [`GROUP_MIN_ZOOM`].
#[allow(clippy::too_many_arguments)]
pub fn fit_window_group(
    area: (f32, f32, f32, f32),
    frame: (f32, f32),
    fill_percent: u32,
    min: (f32, f32),
    max: (f32, f32),
    current: (f32, f32),
    current_pos: (f32, f32),
    docked: &[DockedExtent],
    start: FormStartPosition,
    place: bool,
) -> GroupFit {
    let (ax, ay, aw, ah) = area;
    let side = |edges: &[DockEdge]| -> f32 {
        docked.iter().filter(|d| edges.contains(&d.edge)).map(|d| d.across + d.gap).sum()
    };
    let (left, top) = (side(&[DockEdge::Left]), side(&[DockEdge::Top]));
    let extra = (left + side(&[DockEdge::Right]), top + side(&[DockEdge::Bottom]));
    // The largest zoom at which the smallest layout of the group fits.
    let zoom_for = |avail: f32, frame: f32, need: f32| if need > 0.0 { (avail - frame).max(1.0) / need } else { 1.0 };
    let zoom = zoom_for(aw, frame.0, min.0 + extra.0)
        .min(zoom_for(ah, frame.1, min.1 + extra.1))
        .clamp(GROUP_MIN_ZOOM, 1.0);
    // The room left for the main window's inside, in points at `zoom`.
    let room = |avail: f32, frame: f32, extra: f32| ((avail - frame) / zoom - extra).max(1.0);
    let room = (room(aw, frame.0, extra.0), room(ah, frame.1, extra.1));
    let wanted = match (place, fill_percent) {
        (true, f) if f > 0 => {
            let f = f.min(100) as f32 / 100.0;
            (((aw * f - frame.0) / zoom - extra.0), ((ah * f - frame.1) / zoom - extra.1))
        }
        _ => current,
    };
    let axis = |want: f32, room: f32, min: f32, max: f32| want.min(max).min(room).max(min).max(64.0);
    let inner = (axis(wanted.0, room.0, min.0, max.0), axis(wanted.1, room.1, min.1, max.1));
    // The group's outer size and the main window's place inside it.
    let group = ((inner.0 + extra.0) * zoom + frame.0, (inner.1 + extra.1) * zoom + frame.1);
    let offset = (left * zoom, top * zoom);
    let corner = match place.then(|| resolved_start_position(start, (aw, ah), group)).flatten() {
        Some((x, y)) => (ax + x, ay + y),
        None => (current_pos.0 - offset.0, current_pos.1 - offset.1),
    };
    // Pulled back onto the screen; a group larger than it keeps its top-left.
    let onto = |p: f32, lo: f32, avail: f32, size: f32| p.min(lo + avail - size).max(lo);
    let corner = (onto(corner.0, ax, aw, group.0), onto(corner.1, ay, ah, group.1));
    GroupFit { zoom, inner, pos: (corner.0 + offset.0, corner.1 + offset.1) }
}

#[cfg(test)]
mod window_group_tests {
    use super::*;

    #[test]
    fn a_docked_window_sits_outside_its_openers_edge_centred_along_it() {
        let opener = (100.0, 200.0, 800.0, 500.0);
        assert_eq!(dock_position(DockEdge::None, 16.0, opener, (300.0, 60.0)), None);
        assert_eq!(dock_position(DockEdge::Top, 16.0, opener, (600.0, 60.0)), Some((200.0, 124.0)));
        assert_eq!(dock_position(DockEdge::Bottom, 16.0, opener, (400.0, 60.0)), Some((300.0, 716.0)));
        assert_eq!(dock_position(DockEdge::Left, 20.0, opener, (80.0, 300.0)), Some((0.0, 300.0)));
        assert_eq!(dock_position(DockEdge::Right, 20.0, opener, (80.0, 300.0)), Some((920.0, 300.0)));
        assert_eq!(DockEdge::from_str("bottom"), DockEdge::Bottom);
        // DockLength: a share of the opener's edge, along that edge only.
        assert_eq!(dock_size(DockEdge::Top, 0, (1000.0, 600.0), (400.0, 60.0), (0.0, 0.0)), None);
        assert_eq!(dock_size(DockEdge::Top, 100, (1000.0, 600.0), (400.0, 60.0), (0.0, 0.0)), Some((1000.0, 60.0)));
        assert_eq!(dock_size(DockEdge::Bottom, 60, (1000.0, 600.0), (400.0, 60.0), (0.0, 0.0)), Some((600.0, 60.0)));
        assert_eq!(dock_size(DockEdge::Left, 50, (1000.0, 600.0), (80.0, 200.0), (0.0, 10.0)), Some((80.0, 290.0)), "the outer length is the share");
        assert_eq!(dock_size(DockEdge::None, 50, (1000.0, 600.0), (80.0, 200.0), (0.0, 0.0)), None);
        assert_eq!(DockEdge::from_str("sideways"), DockEdge::None);
    }

    #[test]
    fn screen_fill_takes_its_share_within_the_windows_limits() {
        let screen = (1920.0, 1080.0);
        assert_eq!(screen_fill_size(0, screen, (0.0, 0.0), (8192.0, 8192.0)), None, "0 keeps the design");
        assert_eq!(screen_fill_size(80, screen, (0.0, 0.0), (8192.0, 8192.0)), Some((1536.0, 864.0)));
        assert_eq!(
            screen_fill_size(30, screen, (900.0, 600.0), (8192.0, 8192.0)),
            Some((900.0, 600.0)),
            "never smaller than the smallest layout"
        );
        assert_eq!(
            screen_fill_size(100, screen, (0.0, 0.0), (1400.0, 900.0)),
            Some((1400.0, 900.0)),
            "never larger than the largest"
        );
        assert_eq!(screen_fill_size(250, screen, (0.0, 0.0), (8192.0, 8192.0)), Some((1920.0, 1080.0)), "capped at 100 %");
    }

    /// PowerSpatial's group: a 1000×600-minimum dashboard with a 76-point
    /// toolbar above, a 64-point room bar below and a 70-point rail beside it,
    /// 14 points apart — on the three screens of the operator's report.
    fn power_spatial(area: (f32, f32, f32, f32), place: bool, current: (f32, f32), pos: (f32, f32)) -> GroupFit {
        let docked = [
            DockedExtent { edge: DockEdge::Top, gap: 14.0, across: 76.0 },
            DockedExtent { edge: DockEdge::Bottom, gap: 14.0, across: 64.0 },
            DockedExtent { edge: DockEdge::Left, gap: 14.0, across: 70.0 },
        ];
        fit_window_group(area, (0.0, 0.0), 70, (1000.0, 600.0), (8192.0, 8192.0), current, pos, &docked, FormStartPosition::Center, place)
    }

    /// The whole group's outer rect on screen, `(x, y, right, bottom)`.
    fn group_rect(f: &GroupFit) -> (f32, f32, f32, f32) {
        let z = f.zoom;
        (
            f.pos.0 - 84.0 * z,
            f.pos.1 - 90.0 * z,
            f.pos.0 + f.inner.0 * z,
            f.pos.1 + (f.inner.1 + 78.0) * z,
        )
    }

    #[test]
    fn every_window_of_a_docked_group_is_on_the_screen_at_any_resolution() {
        for area in [(0.0, 25.0, 1800.0, 1069.0), (0.0, 25.0, 1352.0, 778.0), (0.0, 25.0, 1147.0, 645.0), (0.0, 25.0, 800.0, 500.0)] {
            let fit = power_spatial(area, true, (1000.0, 600.0), (0.0, 0.0));
            let (x, y, r, b) = group_rect(&fit);
            let tol = 0.01;
            assert!(
                x >= area.0 - tol && y >= area.1 - tol && r <= area.0 + area.2 + tol && b <= area.1 + area.3 + tol,
                "{area:?}: {fit:?} puts the group at {:?}",
                (x, y, r, b)
            );
            assert!(fit.inner.0 >= 1000.0 && fit.inner.1 >= 600.0, "never below the smallest layout: {fit:?}");
        }
    }

    #[test]
    fn a_group_zooms_only_when_its_smallest_layout_does_not_fit() {
        let big = power_spatial((0.0, 25.0, 1800.0, 1069.0), true, (1000.0, 600.0), (0.0, 0.0));
        assert_eq!(big.zoom, 1.0, "room to spare: no zoom");
        // 70 % of the screen for the whole group, the rest is the bars'.
        assert_eq!(big.inner, (1800.0 * 0.7 - 84.0, 600.0), "its share, never below the smallest layout");
        let small = power_spatial((0.0, 25.0, 1147.0, 645.0), true, (1000.0, 600.0), (0.0, 0.0));
        assert!(small.zoom < 1.0, "600 + 168 points cannot fit in 645: {small:?}");
        assert!((small.zoom - 645.0 / 768.0).abs() < 1e-4, "zoomed just enough: {small:?}");
        let tiny = power_spatial((0.0, 0.0, 300.0, 200.0), true, (1000.0, 600.0), (0.0, 0.0));
        assert_eq!(tiny.zoom, GROUP_MIN_ZOOM, "never past the readable floor");
    }

    #[test]
    fn a_refit_keeps_the_size_and_only_pulls_the_group_back_on_screen() {
        let area = (0.0, 25.0, 1800.0, 1069.0);
        let fit = power_spatial(area, false, (1100.0, 650.0), (1500.0, 900.0));
        assert_eq!((fit.zoom, fit.inner), (1.0, (1100.0, 650.0)), "the size the operator left it at");
        let (_, _, r, b) = group_rect(&fit);
        assert!(r <= 1800.0 && b <= 25.0 + 1069.0, "pulled back: {fit:?}");
        let stay = power_spatial(area, false, (1100.0, 650.0), (200.0, 200.0));
        assert_eq!(stay.pos, (200.0, 200.0), "a group already on screen stays where it is");
    }
}

/// The shell MenuPane's own background (spec 049 R39), persisted on the main
/// form — the shell's owner (spec Q7). Deliberately the same field shapes as the
/// form background so `paint_backdrop` renders both: one background dialect.
///
/// This is a model-side mirror of `render::Backdrop`, which cannot be persisted
/// directly because it holds a resolved egui `TextureId` instead of the image
/// path. `None` on the form ⇒ the shell's default chrome fill.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuPaneBackground {
    /// `#RRGGBB[AA]`.
    pub color: String,
    pub gradient_enabled: bool,
    pub gradient_start_color: String,
    pub gradient_end_color: String,
    pub gradient_direction: String,
    /// 0–100 (0 = opaque), the form-background convention.
    pub transparency: u8,
    /// Image path; empty = none.
    pub image: String,
    pub image_mode: BgImageMode,
}

impl Default for MenuPaneBackground {
    fn default() -> Self {
        Self {
            color: DEFAULT_FORM_BACKGROUND_COLOR.into(),
            gradient_enabled: false,
            gradient_start_color: String::new(),
            gradient_end_color: String::new(),
            gradient_direction: "South".into(),
            transparency: 0,
            image: String::new(),
            image_mode: BgImageMode::default(),
        }
    }
}

// ── 091 Form layers ──────────────────────────────────────────────────────

/// The name of the base: the form as it exists without layers (spec 091 R1,
/// R6). No layer may carry it, in any letter case, and a control whose
/// [`Control::layer`] is `None` belongs to it.
pub const BASE_LAYER_NAME: &str = "Form";

/// The designer's fixed tab for the non-visual controls (spec 091 R46). It is
/// not a layer — a program cannot address it (R55) — and no layer may carry its
/// name (R6).
pub const NON_VISUALS_TAB_NAME: &str = "Non-Visuals";

/// A form holds at most this many layers above the base (spec 091 R7, Q5).
pub const MAX_LAYERS: usize = 64;

/// A new layer's colour: fully transparent, so adding a layer changes nothing
/// that is drawn (spec 091 R15).
pub const LAYER_TRANSPARENT_COLOR: &str = "#00000000";

/// A plane stacked above the form's base (spec 091): its own name and its own
/// backdrop, holding the controls that name it in [`Control::layer`].
///
/// The backdrop is the model-side backdrop shape the shell's MenuPane already
/// uses — the form's own background fields in one struct, so `paint_backdrop`
/// renders a layer exactly as it renders a form.
///
/// There is deliberately **no `Visible` here**. Whether a layer is shown is a
/// state of the running form and of the designer's canvas, never saved: every
/// layer starts hidden (R35), and what the designer was left showing is not an
/// edit (R25, Q26; operator, 2026-10-09).
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// A COBOL-addressable name, drawn from the same namespace as control names
    /// (R4, R6): `LAYER-NAME::Visible`.
    pub name: String,
    pub backdrop: MenuPaneBackground,
    /// What this layer is for and when it is shown, written for an AI agent ("Definition for AI").
    pub definition: String,
}

impl Layer {
    /// A new layer: fully transparent (R15), every other backdrop field at the
    /// form-background default.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            backdrop: MenuPaneBackground {
                color: LAYER_TRANSPARENT_COLOR.into(),
                ..MenuPaneBackground::default()
            },
            definition: String::new(),
        }
    }
}

/// Why a layer operation was refused (spec 091 R5–R8, R47). The designer turns
/// each into a message in the IDE's language; nothing here is user-facing text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerError {
    /// [`MAX_LAYERS`] layers already sit above the base (R7).
    TooMany,
    /// Not a layer name: see [`is_valid_layer_name`] (R6).
    InvalidName,
    /// A control or another layer already has the name, in any letter case
    /// (R4, R5).
    NameTaken,
    /// No layer has that name.
    NoSuchLayer,
    /// No control has that id.
    NoSuchControl,
    /// A control inside a container follows its container (R8).
    InsideContainer,
    /// A non-visual control belongs to no layer (R47).
    NonVisual,
    /// A position outside the stack.
    BadPosition,
}

/// Whether `name` may name a layer (spec 091 R6): a valid control name, and not
/// `Form` or `Non-Visuals` in any letter case.
pub fn is_valid_layer_name(name: &str) -> bool {
    is_valid_control_id(name)
        && !name.eq_ignore_ascii_case(BASE_LAYER_NAME)
        && !name.eq_ignore_ascii_case(NON_VISUALS_TAB_NAME)
}

/// What a program can read of a layer (spec 091 R33), in the names a control's
/// own backdrop properties already carry. `Name` can be read and never written:
/// a layer is renamed in the designer, where its references are followed.
pub const LAYER_PROPS: &[&str] = &[
    "Name",
    "Visible",
    "Transparency",
    "BackgroundColor",
    "BackgroundGradientEnabled",
    "BackgroundGradientStartColor",
    "BackgroundGradientEndColor",
    "BackgroundGradientDirection",
    "BackgroundImage",
    "BackgroundImageMode",
];

/// Whether `prop` is a layer property a program can read (case-insensitive).
pub fn layer_prop(prop: &str) -> bool {
    LAYER_PROPS.iter().any(|p| p.eq_ignore_ascii_case(prop.trim()))
}

/// Whether a program may WRITE `prop` on a layer: every property but `Name`.
pub fn layer_writable(prop: &str) -> bool {
    layer_prop(prop) && !prop.trim().eq_ignore_ascii_case("Name")
}

/// Why a write to a layer property is refused, fit to put in front of the
/// developer. A refused write is an ERROR rather than a no-op, as a toolbar
/// button's is: a line that silently does nothing is how an afternoon is lost.
pub fn layer_refusal(layer: &str, prop: &str) -> String {
    let writable: Vec<&str> = LAYER_PROPS
        .iter()
        .copied()
        .filter(|p| !p.eq_ignore_ascii_case("Name"))
        .collect();
    if prop.trim().eq_ignore_ascii_case("Name") {
        format!(
            "'{}::Name' cannot be written: a layer is renamed in the designer, where every reference to it is followed",
            layer.trim()
        )
    } else {
        format!(
            "'{}::{}' is not a property of a layer (a layer has: {})",
            layer.trim(),
            prop.trim(),
            writable.join(", ")
        )
    }
}

/// Whether a stored property text means "on": anything but empty, `0` and
/// `false` in any letter case.
fn text_is_on(text: &str) -> bool {
    !matches!(text.trim().to_ascii_lowercase().as_str(), "" | "0" | "false")
}

/// The alpha of a `#RRGGBB[AA]` colour: 255 when it carries no alpha pair (or an
/// unreadable one), `None` when it is not a colour. Reads the text exactly as the
/// painter's `paint::parse_hex` does, without egui, so the web player and the
/// desktop answer [`Layer::is_opaque`] alike.
pub fn hex_alpha(s: &str) -> Option<u8> {
    let h = s.trim().trim_start_matches('#');
    let pair = |r: std::ops::Range<usize>| h.get(r).and_then(|p| u8::from_str_radix(p, 16).ok());
    if h.len() < 6 {
        return None;
    }
    pair(0..2)?;
    pair(2..4)?;
    pair(4..6)?;
    Some(if h.len() >= 8 { pair(6..8).unwrap_or(255) } else { 255 })
}

impl Layer {
    /// Whether the layer's background hides everything beneath it wherever it is
    /// (spec 091 R20, Q8b; WASM-004 Q7): fully opaque — `Transparency` 0 and a
    /// colour, or the gradient that replaces it, at full alpha at every stop. An
    /// image never makes a layer opaque: its pixels are not inspected, so a layer
    /// is opaque only by the colour or gradient under it. A dimming scrim that must
    /// also block needs a control over it, as a `Panel` does. The desktop
    /// (`render.rs::layer_is_opaque`) and the web player both ask this.
    pub fn is_opaque(&self) -> bool {
        let b = &self.backdrop;
        if b.transparency != 0 {
            return false;
        }
        let alpha = |hex: &str| hex_alpha(hex).unwrap_or(0);
        if b.gradient_enabled {
            alpha(&b.gradient_start_color) == 255 && alpha(&b.gradient_end_color) == 255
        } else {
            alpha(&b.color) == 255
        }
    }

    /// The layer as the interpreter is seeded with it: every property of
    /// [`LAYER_PROPS`] as text, and `Visible` **hidden** — a layer starts hidden
    /// at run time, whatever the designer was left showing (R35).
    pub fn runtime_props(&self) -> Vec<(String, String)> {
        let b = &self.backdrop;
        vec![
            ("Name".into(), self.name.clone()),
            ("Visible".into(), bool_text(false).to_string()),
            ("Transparency".into(), b.transparency.to_string()),
            ("BackgroundColor".into(), b.color.clone()),
            ("BackgroundGradientEnabled".into(), bool_text(b.gradient_enabled).to_string()),
            ("BackgroundGradientStartColor".into(), b.gradient_start_color.clone()),
            ("BackgroundGradientEndColor".into(), b.gradient_end_color.clone()),
            ("BackgroundGradientDirection".into(), b.gradient_direction.clone()),
            ("BackgroundImage".into(), b.image.clone()),
            ("BackgroundImageMode".into(), b.image_mode.as_str().to_string()),
        ]
    }

    /// The layer with what a running program has written over the design (R33,
    /// R34): the backdrop the painter draws this frame. `live` is the layer's
    /// stored properties, in any letter case; what it does not hold stays as
    /// designed. `Visible` is not part of this — whether a layer is shown is the
    /// state's own answer, [`FormState::layer_visible`] in the engine.
    pub fn with_live<'a>(&self, live: impl IntoIterator<Item = (&'a String, &'a String)>) -> Layer {
        let mut out = self.clone();
        for (key, value) in live {
            let b = &mut out.backdrop;
            match key.to_ascii_lowercase().as_str() {
                "transparency" => {
                    if let Ok(t) = value.trim().parse::<f32>() {
                        b.transparency = t.clamp(0.0, 100.0) as u8;
                    }
                }
                "backgroundcolor" => b.color = value.trim().to_owned(),
                "backgroundgradientenabled" => b.gradient_enabled = text_is_on(value),
                "backgroundgradientstartcolor" => b.gradient_start_color = value.trim().to_owned(),
                "backgroundgradientendcolor" => b.gradient_end_color = value.trim().to_owned(),
                "backgroundgradientdirection" => b.gradient_direction = value.trim().to_owned(),
                "backgroundimage" => b.image = value.trim().to_owned(),
                "backgroundimagemode" => b.image_mode = BgImageMode::from_str(value.trim()),
                _ => {}
            }
        }
        out
    }
}

/// [`Form::layer_rank`] for a bare stack — what the painters and the hit-test
/// hold, which have the layers but not the form.
pub fn layer_rank_in(layers: &[Layer], name: Option<&str>) -> usize {
    name.and_then(|n| layers.iter().position(|l| l.name.eq_ignore_ascii_case(n)))
        .map_or(0, |i| i + 1)
}

impl Form {
    /// Position in [`Form::layers`] of the layer called `name`, ignoring letter
    /// case.
    pub fn layer_index(&self, name: &str) -> Option<usize> {
        self.layers
            .iter()
            .position(|l| l.name.eq_ignore_ascii_case(name))
    }

    /// Place in the stack of the layer called `name`: 0 for the base — for
    /// `None`, for `Form`, and for a name this form does not define, which R40
    /// keeps in the base rather than dropping — then 1 for the layer nearest
    /// the base, and so on up.
    pub fn layer_rank(&self, name: Option<&str>) -> usize {
        layer_rank_in(&self.layers, name)
    }

    /// The layer name the control `id` is declared in: its own
    /// [`Control::layer`], or — for a control inside a container — the
    /// outermost container's (R8). `None` is the base. The name is as written in
    /// the file, so it may name a layer the form does not define
    /// ([`Form::unknown_layer_refs`]); read its place through
    /// [`Form::layer_rank`].
    pub fn layer_of(&self, id: &str) -> Option<&str> {
        let by_id = |id: &str| self.controls.iter().find(|c| c.id.eq_ignore_ascii_case(id));
        let mut cur = by_id(id)?;
        // A hand-edited file can hold a parent cycle: stop after one lap.
        for _ in 0..=self.controls.len() {
            match cur.parent.as_deref().and_then(by_id) {
                Some(parent) => cur = parent,
                None => break,
            }
        }
        cur.layer.as_deref()
    }

    /// Whether a control or a layer already has `name`, ignoring letter case —
    /// the one namespace of R4.
    pub fn name_in_use(&self, name: &str) -> bool {
        fn in_controls(controls: &[Control], name: &str) -> bool {
            controls
                .iter()
                .any(|c| c.id.eq_ignore_ascii_case(name) || in_controls(&c.children, name))
        }
        self.layer_index(name).is_some() || in_controls(&self.controls, name)
    }

    /// Every name two or more of the form's controls and layers share, ignoring
    /// letter case, spelled as first met — layers first, then controls (R5). A
    /// form the designer wrote has none; a hand-edited `.cfrm` may, and it is
    /// reported and left as it is, never repaired by deleting.
    pub fn name_collisions(&self) -> Vec<String> {
        fn collect<'a>(controls: &'a [Control], out: &mut Vec<&'a str>) {
            for c in controls {
                out.push(c.id.as_str());
                collect(&c.children, out);
            }
        }
        let mut names: Vec<&str> = self.layers.iter().map(|l| l.name.as_str()).collect();
        collect(&self.controls, &mut names);
        let mut counts: IndexMap<String, (&str, usize)> = IndexMap::new();
        for name in names {
            counts
                .entry(name.to_ascii_lowercase())
                .or_insert((name, 0))
                .1 += 1;
        }
        counts
            .into_values()
            .filter(|(_, n)| *n > 1)
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// Controls that name a layer this form does not define, as
    /// `(control id, layer name)` (R40). Such a control is kept and shown in the
    /// base; the caller reports it.
    pub fn unknown_layer_refs(&self) -> Vec<(String, String)> {
        self.controls
            .iter()
            .filter_map(|c| {
                let layer = c.layer.as_deref()?;
                let known =
                    layer.eq_ignore_ascii_case(BASE_LAYER_NAME) || self.layer_index(layer).is_some();
                (!known).then(|| (c.id.clone(), layer.to_owned()))
            })
            .collect()
    }

    /// The first free layer name: `Layer-1`, `Layer-2`… (R6).
    pub fn next_layer_name(&self) -> String {
        (1..)
            .map(|n| format!("Layer-{n}"))
            .find(|name| !self.name_in_use(name))
            .expect("an unbounded range has a free name")
    }

    /// Add a transparent layer on top of the stack and return its name (R6,
    /// R7, R15).
    pub fn add_layer(&mut self) -> Result<String, LayerError> {
        if self.layers.len() >= MAX_LAYERS {
            return Err(LayerError::TooMany);
        }
        let name = self.next_layer_name();
        self.layers.push(Layer::new(name.clone()));
        Ok(name)
    }

    /// Rename a layer throughout the form: the layer itself, every control that
    /// names it, and the references in handler and procedure code
    /// (`OLD::Visible`). Refused when `new` is not a layer name (R6) or is taken
    /// by a control or another layer (R4, R5); a change of letter case alone is
    /// allowed.
    pub fn rename_layer(&mut self, old: &str, new: &str) -> Result<(), LayerError> {
        let new = new.trim();
        let idx = self.layer_index(old).ok_or(LayerError::NoSuchLayer)?;
        if !is_valid_layer_name(new) {
            return Err(LayerError::InvalidName);
        }
        let old_name = self.layers[idx].name.clone();
        if !new.eq_ignore_ascii_case(&old_name) && self.name_in_use(new) {
            return Err(LayerError::NameTaken);
        }
        self.layers[idx].name = new.to_owned();
        for ctrl in &mut self.controls {
            if ctrl
                .layer
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(&old_name))
            {
                ctrl.layer = Some(new.to_owned());
            }
            for ev in &mut ctrl.events {
                rename_control_refs_in_code(&mut ev.code, &old_name, new);
            }
        }
        for ev in &mut self.form_events {
            rename_control_refs_in_code(&mut ev.code, &old_name, new);
        }
        for up in &mut self.user_procedures {
            rename_control_refs_in_code(&mut up.code, &old_name, new);
        }
        Ok(())
    }

    /// Move the layer at `from` to position `to` in the stack (R11): positions
    /// count layers above the base, 0 nearest it. The base never moves.
    pub fn move_layer(&mut self, from: usize, to: usize) -> Result<(), LayerError> {
        let n = self.layers.len();
        if from >= n || to >= n {
            return Err(LayerError::BadPosition);
        }
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        Ok(())
    }

    /// Put the control `id` in `layer` (`None`, or `Form`, is the base) — the
    /// model half of R31. A control inside a container cannot move on its own
    /// (R8); moving a container moves everything inside it, whose own layer
    /// names are cleared so none contradicts the container's. A non-visual
    /// control belongs to no layer (R47). Dock, Anchor and the undo step are the
    /// designer's: they are properties and history, not model structure.
    pub fn set_control_layer(&mut self, id: &str, layer: Option<&str>) -> Result<(), LayerError> {
        let target = match layer {
            None => None,
            Some(n) if n.eq_ignore_ascii_case(BASE_LAYER_NAME) => None,
            Some(n) => {
                let i = self.layer_index(n).ok_or(LayerError::NoSuchLayer)?;
                Some(self.layers[i].name.clone())
            }
        };
        let i = self
            .controls
            .iter()
            .position(|c| c.id.eq_ignore_ascii_case(id))
            .ok_or(LayerError::NoSuchControl)?;
        if self.controls[i].parent.is_some() {
            return Err(LayerError::InsideContainer);
        }
        if target.is_some() && self.controls[i].control_type.is_non_visual() {
            return Err(LayerError::NonVisual);
        }
        for d in crate::containers::collect_descendants(&self.controls, i) {
            self.controls[d].layer = None;
        }
        self.controls[i].layer = target;
        Ok(())
    }
}

/// Where a form's window opens on screen (operator, 2026-07-31). `Form::x` /
/// `Form::y` are the design-time coordinates; whether they are ever USED
/// depends on this.
///
/// `System` is the default, and it means exactly what happens today for
/// every form that predates this field: the OS/window manager places the
/// window, and `x`/`y` are not applied at all. A `.cfrm` written before this
/// existed has no `start-position` attribute, parses to `System`, and opens
/// exactly where it always has — this field cannot change a single existing
/// form's behavior on its own. `Custom` is the only variant that reads
/// `x`/`y`; the eight edge/corner positions and `Center` instead compute a
/// position from the screen and window size at launch, which `x`/`y` cannot
/// express and are ignored for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormStartPosition {
    #[default]
    System,
    Custom,
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl FormStartPosition {
    pub const ALL: [FormStartPosition; 11] = [
        FormStartPosition::System,
        FormStartPosition::Custom,
        FormStartPosition::TopLeft,
        FormStartPosition::TopCenter,
        FormStartPosition::TopRight,
        FormStartPosition::MiddleLeft,
        FormStartPosition::Center,
        FormStartPosition::MiddleRight,
        FormStartPosition::BottomLeft,
        FormStartPosition::BottomCenter,
        FormStartPosition::BottomRight,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            FormStartPosition::System => "System",
            FormStartPosition::Custom => "Custom",
            FormStartPosition::TopLeft => "TopLeft",
            FormStartPosition::TopCenter => "TopCenter",
            FormStartPosition::TopRight => "TopRight",
            FormStartPosition::MiddleLeft => "MiddleLeft",
            FormStartPosition::Center => "Center",
            FormStartPosition::MiddleRight => "MiddleRight",
            FormStartPosition::BottomLeft => "BottomLeft",
            FormStartPosition::BottomCenter => "BottomCenter",
            FormStartPosition::BottomRight => "BottomRight",
        }
    }

    /// Lenient parse; anything unrecognised is `System` — the one value that
    /// changes nothing for a form that does not (or no longer) name a real
    /// variant, exactly like `WindowState::from_str`.
    pub fn from_str(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(value.trim()))
            .unwrap_or(FormStartPosition::System)
    }

    /// Does this variant compute its position from the screen at launch,
    /// rather than from `Form::x`/`Form::y` or the OS default?
    pub fn is_screen_relative(self) -> bool {
        !matches!(self, FormStartPosition::System | FormStartPosition::Custom)
    }
}

/// The window's top-left corner for `pos`, given the screen's and the
/// window's own size — pure geometry, unit-tested without an egui context or
/// a real monitor.
///
/// `None` for `System` (do not touch the OS-placed position at all) and for
/// `Custom` (the caller already has `Form::x`/`Form::y` and does not need
/// this function to tell it what they are). Every screen-relative variant
/// clamps into `0.0..=(screen - window)`, so a window larger than the screen
/// is pinned to the near edge instead of computing a negative, off-screen
/// origin.
pub fn resolved_start_position(
    pos: FormStartPosition,
    screen: (f32, f32),
    window: (f32, f32),
) -> Option<(f32, f32)> {
    if !pos.is_screen_relative() {
        return None;
    }
    let axis = |screen: f32, window: f32, near: bool, mid: bool| {
        if mid {
            ((screen - window) / 2.0).max(0.0)
        } else if near {
            0.0
        } else {
            (screen - window).max(0.0)
        }
    };
    let (sw, sh) = screen;
    let (ww, wh) = window;
    let (left, center_x, right) = (
        axis(sw, ww, true, false),
        axis(sw, ww, false, true),
        axis(sw, ww, false, false),
    );
    let (top, middle_y, bottom) = (
        axis(sh, wh, true, false),
        axis(sh, wh, false, true),
        axis(sh, wh, false, false),
    );
    Some(match pos {
        FormStartPosition::TopLeft => (left, top),
        FormStartPosition::TopCenter => (center_x, top),
        FormStartPosition::TopRight => (right, top),
        FormStartPosition::MiddleLeft => (left, middle_y),
        FormStartPosition::Center => (center_x, middle_y),
        FormStartPosition::MiddleRight => (right, middle_y),
        FormStartPosition::BottomLeft => (left, bottom),
        FormStartPosition::BottomCenter => (center_x, bottom),
        FormStartPosition::BottomRight => (right, bottom),
        FormStartPosition::System | FormStartPosition::Custom => unreachable!(
            "is_screen_relative() already excluded these two variants"
        ),
    })
}

#[derive(Debug, Clone)]
pub struct Form {
    pub name: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub background_color: String,
    /// Optional eight-direction linear background gradient.
    pub background_gradient_enabled: bool,
    pub background_gradient_start_color: String,
    pub background_gradient_end_color: String,
    pub background_gradient_direction: String,
    /// Window-level transparency: 0 = fully opaque, 100 = fully transparent.
    pub transparency: u8,
    /// Optional background image path (empty = none).
    pub background_image: String,
    /// How the background image is scaled / tiled.
    pub bg_image_mode: BgImageMode,
    pub controls: Vec<Control>,
    /// The layers stacked above the base, nearest the base first (spec 091 R1,
    /// R9). Empty for every form that predates layers, and then the form writes
    /// nothing about them (R2). A control names its layer in [`Control::layer`].
    pub layers: Vec<Layer>,
    /// Form-level data bindings. Missing in old `.cfrm` files means no bindings.
    pub data_bindings: Vec<DataBindingDef>,
    /// Form-level animations (e.g. form entrance effect).
    pub animations: Vec<AnimationDef>,
    /// Designer grid dot spacing in pixels (4–64). Default 8.
    pub grid_size: u8,
    /// Whether controls snap to the grid when moved or resized. Default true.
    pub snap_to_grid: bool,
    /// Target device preset name (e.g. "iPhone 15", "Custom"). Controls default width/height.
    pub target: String,

    // ── v1.0 nested-program fields ────────────────────────────────────────────
    /// Raw COBOL text for the WORKING-STORAGE section — emitted verbatim into the
    /// outer program's WS after the generated control-bound items.
    /// The user writes normal COBOL declarations here, including GLOBAL / EXTERNAL.
    pub user_ws_source: String,

    /// Editable COBOL-structure blocks (SPECIAL-NAMES, REPOSITORY, FILE-CONTROL,
    /// FILE SECTION) woven into the generated outer program (spec 005).
    pub cobol_structure: CobolStructure,

    /// Developer-written named procedures, woven as nested programs callable from
    /// event handlers (spec 005).
    pub user_procedures: Vec<UserProcedure>,

    /// Form-level lifecycle event handlers (OnLoad, OnClose).
    /// Uses the same `EventBinding` struct as control events; `control_id` is "".
    pub form_events: Vec<EventBinding>,

    /// Recycle bin: code preserved from deleted controls.
    /// Never emitted into generated .cbl — only stored in .cfrm.
    pub deleted_code: Vec<DeletedControlCode>,

    // ── 007 Form themes ─────────────────────────────────────────────────────────
    /// Per-form theme override (a catalog id, e.g. `"stainless-steel"`).
    /// `None` ⇒ inherit the project default; absent in old `.cfrm` ⇒ `None` ⇒
    /// Liquid Glass, so existing forms render exactly as before.
    pub theme: Option<String>,
    /// Opt into the theme's optional background image. When `false`, the form's
    /// own `background_color` / `background_image` apply (007 R8).
    pub use_theme_background: bool,
    /// Which Liquid Glass recipe to apply to control surfaces.
    pub glass_style: GlassStyle,

    /// Spec 109 S5 (R29, R35): opt-in. When set, the generator leaves out the
    /// `WS-<ID>` storage group of a control that no authored code names.
    pub compact_storage: bool,
    /// What this form is for, who uses it and how it is reached, written for an AI agent ("Definition for AI").
    pub definition: String,

    // ── 037 Main form & window lifecycle ────────────────────────────────────
    /// Exactly one form per project holds this (spec 037 R1–R3); enforced by
    /// the IDE (normalisation + reassignment), not by this crate.
    pub main_form: bool,
    /// Taskbar/dock icon image path — only meaningful on the main form (R9).
    pub taskbar_icon: String,
    /// Native minimize / maximize-restore title-bar controls (R12).
    pub can_minimize: bool,
    pub can_maximize: bool,
    /// State the window opens in; runtime-settable thereafter (R13).
    pub window_state: WindowState,
    /// Open in fullscreen; orthogonal to `window_state` (R14).
    pub full_screen: bool,
    /// Show the native title bar; false = chromeless window (R15).
    pub title_visible: bool,
    /// The window's corner radius in pixels (operator, 2026-10-03). It rounds
    /// the window only while it has no title bar — a titled window's corners
    /// belong to the OS — so read it through [`Form::window_corner_radius`].
    /// 0 = square, the default.
    pub corner_radius: u32,
    /// The operator may resize the window by dragging its borders. `false`
    /// fixes the size the window opened at — the layout still adapts to it.
    /// Default true.
    pub resizable: bool,
    /// Open the window at this percentage of the screen on each axis (1–100),
    /// within the form's own size limits; 0 — the default — opens it at the
    /// designed size. With a responsive layout, the form adapts to it.
    pub screen_fill: u32,
    /// Dock this window to an edge of the form that opened it ([`DockEdge`]):
    /// it sits outside that edge, and moves with its opener as one group.
    pub dock_to_opener: DockEdge,
    /// The gap between a docked window and its opener, in pixels. Default 16.
    pub dock_gap: u32,
    /// How long a docked window is along its opener's edge, as a percentage
    /// of that edge (1–100) — it follows when the opener changes size; 0, the
    /// default, keeps the designed size.
    pub dock_length: u32,
    /// How this form's own face looks while blocked by a Sync-opened (modal)
    /// child of its own — a child window, or a modal a ContentPane occupant
    /// opened (051 R19/R28). Defaults to `None` (the enum's default).
    pub modal_overlay_style: ModalOverlayStyle,

    // ── 049 Application shell ───────────────────────────────────────────────
    /// How this form may be loaded: its own window, the shell's ContentPane, or
    /// either (spec 049 R1). Defaults to `Standalone`.
    pub form_format: FormFormat,
    /// WASM-009 R11 (Q4, a form-level property): a signed-out user who opens this form is shown
    /// the application's sign-in form first, then this one. Web and Mobile forms only. It is
    /// navigation, not security: the backend's token check on non-public programs is the boundary.
    pub requires_sign_in: bool,
    /// The shell MenuPane's background (049 R39) — only meaningful on the main
    /// form, which owns the shell. `None` = the default chrome fill.
    pub menu_pane_background: Option<MenuPaneBackground>,

    // ── 038 Window effects ──────────────────────────────────────────────────
    /// Play the PROJECT's window entrance/exit effects (spec 038 R3). Forms
    /// never choose effects — only this on/off; false opens/closes instantly.
    pub window_effects: bool,

    // ── Window start position (operator, 2026-07-31) ─────────────────────────
    /// Design-time window coordinates, in screen pixels. Only ever APPLIED
    /// when `start_position` is `Custom` — see [`FormStartPosition`].
    pub x: i32,
    pub y: i32,
    /// Where the window opens. Defaults to `System` (OS/window manager
    /// decides, `x`/`y` unused) so a form that predates this field opens
    /// exactly where it always has.
    pub start_position: FormStartPosition,

    // ── 056 Responsive design ───────────────────────────────────────────────
    /// `Responsive design` (R1). False unless the `.cfrm` says `responsive="true"`
    /// (R2), so no form that exists changes behaviour on load.
    pub responsive: bool,
    /// The look a control dropped on this form starts with (spec 079): empty
    /// is the classic seeding `Control::new` gives, `"modern"` the flat,
    /// rounded, light look of [`crate::style`]. Written to the `.cfrm` only
    /// when set, so every existing form reads as it did.
    pub control_style: String,
    /// The form's own layout properties — `LayoutMode` and its container
    /// properties, `Padding`, `FontScaling`, the font-scale limits and the
    /// smallest form size. Only what differs from the seeded default is held
    /// or saved (R87); the layout reads the defaults table for the rest.
    pub layout: std::collections::BTreeMap<String, PropValue>,
    /// The breakpoint table and its overrides (R58, R63).
    pub breakpoints: Vec<crate::layout::breakpoints::Breakpoint>,

    // ── WASM-017 R2 ─────────────────────────────────────────────────────────
    /// `Instances`: how many copies of this form a browser module may hold
    /// at once — each has its own fixed region of the module's memory. `None`
    /// uses [`Form::effective_instances`]'s default. Kept as written, even out
    /// of range; [`Form::instances_problem`] refuses it at Build.
    pub instances: Option<u32>,
}

/// The range `Instances` accepts (WASM-017 R2). The bound is the plan's
/// (§1.1); the operator may change it.
pub const INSTANCES_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

/// Run `f` on every control in `controls` and, depth first, on the children
/// held inside each — a style switch reaches a container's contents as it
/// reaches the form's own controls. The table stamp already recursed; the
/// reset and the built-in appliers did not, so a switch from Neumorphic Dark
/// to Classic left a container's children with no border while stamping the
/// incoming theme over them.
fn each_control(controls: &mut [Control], f: &mut impl FnMut(&mut Control)) {
    for c in controls {
        f(c);
        each_control(&mut c.children, f);
    }
}

impl Form {
    /// Whether the responsive engine lays this form out: `Responsive` is on,
    /// or an obsolete scaling style is set (spec 081 R4). The stored
    /// `responsive` flag is never changed by the second.
    pub fn lays_out(&self) -> bool {
        self.responsive || crate::layout::scale::style(&crate::layout::props::FormBag(&self.layout)) != 0
    }

    /// The radius the window's corners are drawn with: [`Form::corner_radius`]
    /// while the window has no title bar, 0 while it has one — the title bar
    /// and the corners above it are the OS's (operator, 2026-10-03).
    pub fn window_corner_radius(&self) -> u32 {
        if self.title_visible {
            0
        } else {
            self.corner_radius
        }
    }

    pub fn new(name: impl Into<String>, title: impl Into<String>, width: u32, height: u32) -> Self {
        let form_name = name.into();
        // Pre-populate onLoad and onClose with empty stubs so the Code View
        // always shows them even before the user writes anything.
        let form_events = vec![
            EventBinding {
                event: "onLoad".into(),
                paragraph: derive_paragraph_name(&form_name, "onLoad"),
                code: String::new(),
            },
            EventBinding {
                event: "onClose".into(),
                paragraph: derive_paragraph_name(&form_name, "onClose"),
                code: String::new(),
            },
        ];
        let mut form = Self {
            name: form_name,
            title: title.into(),
            width,
            height,
            // OPAQUE, deliberately. A fully transparent form (`00000000`) shows
            // the desktop through it, so the legibility of every control on it
            // depends on whatever window or wallpaper happens to be behind —
            // white default text was readable when the form opened over a dark
            // desktop and invisible when it opened over the IDE, flipping run
            // to run with no code change and looking exactly like a bug in the
            // COBOL. A form's own appearance must not be decided by what is
            // behind it; a developer who wants the glass look sets the alpha
            // themselves. Matches DEFAULT_FOREGROUND_COLOR (white) at AA.
            background_color: DEFAULT_FORM_BACKGROUND_COLOR.to_owned(),
            background_gradient_enabled: false,
            background_gradient_start_color: "#F0F0F0FF".to_owned(),
            background_gradient_end_color: "#C8D0DCFF".to_owned(),
            background_gradient_direction: "South".to_owned(),
            transparency: 0,
            background_image: String::new(),
            bg_image_mode: BgImageMode::Stretch,
            controls: Vec::new(),
            layers: Vec::new(),
            data_bindings: Vec::new(),
            animations: Vec::new(),
            grid_size: 8,
            snap_to_grid: true,
            target: "Custom".to_owned(),
            user_ws_source: String::new(),
            cobol_structure: CobolStructure::default(),
            user_procedures: Vec::new(),
            form_events,
            deleted_code: Vec::new(),
            theme: None,
            use_theme_background: false,
            glass_style: GlassStyle::default(),
            compact_storage: false,
            definition: String::new(),
            main_form: false,
            taskbar_icon: String::new(),
            can_minimize: true,
            can_maximize: true,
            window_state: WindowState::default(),
            full_screen: false,
            title_visible: true,
            corner_radius: 0,
            resizable: true,
            screen_fill: 0,
            dock_to_opener: DockEdge::None,
            dock_gap: 16,
            dock_length: 0,
            modal_overlay_style: ModalOverlayStyle::default(),
            form_format: FormFormat::default(),
            requires_sign_in: false,
            menu_pane_background: None,
            window_effects: true,
            x: 0,
            y: 0,
            start_position: FormStartPosition::default(),
            responsive: false,
            control_style: String::new(),
            layout: std::collections::BTreeMap::new(),
            breakpoints: crate::layout::defaults::default_breakpoints(),
            instances: None,
        };
        form.seed_repository_if_empty();
        form
    }

    /// How many instances of this form a browser module reserves (WASM-017
    /// R2): the value set, else 1 for the project's main form and 4 for every
    /// other — the working reading of "4 for a form `OpenFormSync`/
    /// `OpenFormAsync` can open" (Q-17a, open), since a form name may arrive
    /// in a data item and the Build cannot know which forms are opened.
    pub fn effective_instances(&self, is_main: bool) -> u32 {
        self.instances.unwrap_or(if is_main { 1 } else { 4 })
    }

    /// Why this form's `Instances` cannot be built, naming the form; `None`
    /// when it is unset or within [`INSTANCES_RANGE`]. The one copy of the
    /// rule — the Web/Mobile Build and the Check call it.
    pub fn instances_problem(&self) -> Option<String> {
        let n = self.instances?;
        if INSTANCES_RANGE.contains(&n) {
            return None;
        }
        Some(format!(
            "form {}: Instances is {n}; it must be between {} and {}",
            self.name,
            INSTANCES_RANGE.start(),
            INSTANCES_RANGE.end()
        ))
    }

    /// 049 R2 — does this form carry a SideMenu control (anywhere in its
    /// tree)? On the MAIN form this is what puts the application in shell
    /// mode; a `MenuBar` deliberately does NOT count (R3/R45 — an existing
    /// project must never become a shell app by accident).
    pub fn has_side_menu(&self) -> bool {
        fn walk(controls: &[Control]) -> bool {
            controls
                .iter()
                .any(|c| c.control_type == ControlType::SideMenu || walk(&c.children))
        }
        walk(&self.controls)
    }

    /// 049 R2 — the first SideMenu control's id, for mounting its sidecar
    /// menu and routing its events.
    pub fn side_menu_control_id(&self) -> Option<String> {
        fn walk(controls: &[Control]) -> Option<String> {
            for c in controls {
                if c.control_type == ControlType::SideMenu {
                    return Some(c.id.clone());
                }
                if let Some(id) = walk(&c.children) {
                    return Some(id);
                }
            }
            None
        }
        walk(&self.controls)
    }

    /// 049 — pin every `FullHeight` SideMenu to the form's whole vertical
    /// extent. `FullHeight` says the sidebar IS the window's full height, so
    /// its `Y` and `Height` are not the developer's to place: this keeps the
    /// designed geometry telling the truth instead of leaving a 400 px stub
    /// that renders full-height anyway.
    ///
    /// Idempotent, and cheap enough to call every designer frame — that is
    /// what keeps the control following a form resize. A SideMenu whose
    /// `FullHeight` is off keeps whatever the developer placed.
    /// 049 — every SideMenu owns a Panel in its footer pane, and this is what
    /// creates and pins it.
    ///
    /// The Panel is the developer's: they drop controls into it and style it
    /// through the ordinary inspector. What they do NOT own is where it sits —
    /// the sidebar's footer band decides that, so the rect is re-pinned here
    /// every frame rather than being dragged around. Idempotent, and the one
    /// call site is what makes the Panel follow a form resize, a `FooterHeight`
    /// edit and a `Collapsed` toggle without any of those knowing about it.
    ///
    /// A collapsed rail has no footer pane, so the Panel is pinned to zero
    /// height: nothing to see, and nothing that can be dropped into.
    pub fn sync_side_menu_footer_panels(&mut self) {
        let sides: Vec<(String, Rect, i32, bool)> = self
            .controls
            .iter()
            .filter(|c| c.control_type == ControlType::SideMenu)
            .map(|c| {
                (
                    c.id.clone(),
                    c.rect,
                    c.side_menu_footer_height(),
                    c.side_menu_collapsed(),
                )
            })
            .collect();

        for (side_id, side_rect, footer_h, _collapsed) in sides {
            // The footer keeps the developer's height in BOTH rail states, so
            // the Panel does not vanish (and its children with it) the moment
            // the operator collapses the rail.
            let h = footer_h;
            let pinned = Rect::new(side_rect.x, side_rect.y + side_rect.h - h, side_rect.w, h);
            let footer_id = side_menu_footer_id(&side_id);
            if let Some(p) = self.controls.iter_mut().find(|c| c.id == footer_id) {
                p.rect = pinned;
                p.parent = Some(side_id.clone());
                continue;
            }
            let mut p = Control::new(&footer_id, ControlType::Panel, pinned.x, pinned.y);
            p.rect = pinned;
            p.parent = Some(side_id.clone());
            // The marker the designer's locks and the renderers key off, so a
            // footer Panel stays recognisable after a rename or a reload.
            p.set_prop(SIDE_MENU_FOOTER_PROP, true);
            self.controls.push(p);
        }
    }

    /// Spec 066 R13a — the controls a row of SideMenu `side_id` can host: its
    /// DIRECT children that are drawn, minus the two Panels the rail owns for its
    /// bands (they belong to the rail, not to a row). In form order, so the menu
    /// editor lists them as the designer's tree does.
    ///
    /// A direct child only: the rail places the control from its row, and a
    /// control nested deeper has a container that places it already.
    pub fn hosted_row_candidates(&self, side_id: &str) -> Vec<String> {
        self.controls
            .iter()
            .filter(|c| c.parent.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(side_id)))
            .filter(|c| !c.control_type.is_non_visual())
            .filter(|c| !c.is_side_menu_header() && !c.is_side_menu_footer())
            .map(|c| c.id.clone())
            .collect()
    }

    /// Spec 066 Phase B — a SideMenu with a `HeaderBandHeight` owns a Panel in
    /// the band under its logo header, and this is what creates and pins it.
    ///
    /// The footer's rule for the other band: the Panel is the developer's (they
    /// drop controls into it, style it through the inspector); what they do not
    /// own is where it sits, so the rect is re-pinned here every frame. Nothing
    /// is created while the height is 0 — a form that never asked for a band
    /// gains no control — and a Panel that exists when the height is set back to
    /// 0 is KEPT, at zero height, with whatever the developer put in it: turning
    /// the band off must never delete what they built.
    ///
    /// The collapsed rail has no band; hiding it is the surfaces' business
    /// ([`crate::sidebar::rail_view`] and the shell's band pass), not the
    /// model's, so the design is the same in both rail states.
    pub fn sync_side_menu_header_panels(&mut self) {
        let sides: Vec<(String, Rect, i32, i32)> = self
            .controls
            .iter()
            .filter(|c| c.control_type == ControlType::SideMenu)
            .map(|c| (c.id.clone(), c.rect, c.side_menu_header_height(), c.side_menu_header_band_height()))
            .collect();

        for (side_id, side_rect, header_h, band_h) in sides {
            let pinned = Rect::new(side_rect.x, side_rect.y + header_h, side_rect.w, band_h);
            let header_id = side_menu_header_id(&side_id);
            if let Some(p) = self.controls.iter_mut().find(|c| c.id == header_id) {
                p.rect = pinned;
                p.parent = Some(side_id.clone());
                continue;
            }
            if band_h == 0 {
                continue;
            }
            let mut p = Control::new(&header_id, ControlType::Panel, pinned.x, pinned.y);
            p.rect = pinned;
            p.parent = Some(side_id.clone());
            p.set_prop(SIDE_MENU_HEADER_PROP, true);
            self.controls.push(p);
        }
    }

    /// Every Splitter owns two Panels — pane 1 and pane 2 — and this is what
    /// creates and pins them.
    ///
    /// The panes are the developer's: they drop controls into them and style
    /// them through the ordinary inspector. What they do NOT own is the
    /// geometry — the division line decides that — so the rects are re-derived
    /// here every frame rather than being dragged around. Idempotent, and the
    /// one call site is what makes the panes follow a `SplitPosition` edit, a
    /// splitter resize and an `Orientation` flip without any of those knowing
    /// about it.
    ///
    /// Seeded borderless and transparent: a pane is a place to put controls,
    /// not a second frame drawn inside the splitter's own.
    pub fn sync_splitter_panes(&mut self) {
        let splitters: Vec<(String, crate::splitter::Geometry)> = self
            .controls
            .iter()
            .filter(|c| c.control_type == ControlType::Splitter)
            .map(|c| (c.id.clone(), crate::splitter::geometry(c, c.rect)))
            .collect();

        for (sid, g) in splitters {
            for (n, pinned) in [(1u8, g.pane1), (2u8, g.pane2)] {
                let pid = crate::splitter::pane_id(&sid, n);
                if let Some(p) = self.controls.iter_mut().find(|c| c.id == pid) {
                    p.rect = pinned;
                    p.parent = Some(sid.clone());
                    continue;
                }
                let mut p = Control::new(&pid, ControlType::Panel, pinned.x, pinned.y);
                p.rect = pinned;
                p.parent = Some(sid.clone());
                // The marker the designer's locks and both renderers key off,
                // so a pane stays recognisable after a rename or a reload.
                p.set_prop(crate::splitter::PANE_PROP, n as i64);
                p.set_prop("BorderStyle", "None");
                p.set_prop("BorderWidth", 0i64);
                // `HideBackground` is what "no face of its own" means — and it
                // is the ONLY thing that means it. `Transparency` was seeded to
                // 100 here, which reads the same and is not: it dims the whole
                // SUBTREE, so every control dropped into a pane was painted at
                // alpha 0 and lost its face (operator, 2026-08-23: a Knob in a
                // splitter "became a white rectangle").
                p.set_prop("HideBackground", true);
                // What the pane does with its contents when the division moves.
                // Translate is what the panes shipped with, so a form saved
                // before the property existed behaves as it did.
                p.set_prop(
                    crate::splitter::PANE_RESIZE_PROP,
                    crate::splitter::PaneResize::ALL[0],
                );
                self.controls.push(p);
            }
        }
    }

    /// Pin every `Responsive` MenuBar to the form's full width.
    ///
    /// The same shape as [`Self::sync_side_menu_full_height`], on the other
    /// axis, and for the same reason: applying it to the MODEL means every
    /// surface — designer canvas, preview, Run Form, a compiled application —
    /// gets the corrected rect without any of them knowing the property
    /// exists. Only x and width are taken; the bar's Y and Height stay the
    /// developer's.
    pub fn sync_menu_bar_responsive(&mut self) {
        let form_w = self.width as i32;
        fn walk(controls: &mut [Control], form_w: i32) {
            for c in controls {
                if c.menu_bar_responsive() {
                    c.rect.x = 0;
                    c.rect.w = form_w.max(1);
                }
                walk(&mut c.children, form_w);
            }
        }
        walk(&mut self.controls, form_w);
    }

    /// The run-time half of [`Self::sync_menu_bar_responsive`] and
    /// [`Self::sync_status_bars`]: stretch every `Responsive` MenuBar and every
    /// StatusBar to `width`, the width the running window shows right now.
    /// The design pins them to the FORM's width; a window the operator widens
    /// past it left them stopping short of the right edge. Only x and width
    /// change — never the design, only the copy a frame paints.
    pub fn stretch_window_bars(controls: &mut [Control], width: f32) {
        let w = width.round().max(1.0) as i32;
        for c in controls {
            if c.menu_bar_responsive() || c.control_type == ControlType::StatusBar {
                c.rect.x = 0;
                c.rect.w = w;
            }
            Self::stretch_window_bars(&mut c.children, width);
        }
    }

    /// Pin every StatusBar to the form's full width, and take it out of any
    /// container it has ended up in (operator, 2026-09-09).
    ///
    /// Unlike the MenuBar's `Responsive`, this is not a property and there is
    /// no opt-out: a status bar reports on the WINDOW, so a strip narrower than
    /// the window — or one clipped inside a Panel, a GroupBox or a tab page —
    /// is not a status bar. Applying it to the MODEL is what makes every
    /// surface agree without any of them knowing the rule exists: designer
    /// canvas, preview, Run Form and a compiled application all read one
    /// corrected rect.
    ///
    /// Only x and width are taken. The bar's Y and Height stay the
    /// developer's — where along the bottom edge it sits, and how tall it is,
    /// are still theirs to choose.
    ///
    /// Un-parenting is not deletion: the control, its properties and its
    /// handlers are untouched, and it reappears on the form itself.
    pub fn sync_status_bars(&mut self) {
        let form_w = self.width as i32;
        fn walk(controls: &mut [Control], form_w: i32) {
            for c in controls {
                if c.control_type == ControlType::StatusBar {
                    c.parent = None;
                    c.tab = None;
                    c.rect.x = 0;
                    c.rect.w = form_w.max(1);
                }
                walk(&mut c.children, form_w);
            }
        }
        walk(&mut self.controls, form_w);
    }

    pub fn sync_side_menu_full_height(&mut self) {
        let form_h = self.height as i32;
        fn walk(controls: &mut [Control], form_h: i32) {
            for c in controls {
                if c.control_type == ControlType::SideMenu && c.side_menu_full_height() {
                    c.rect.y = 0;
                    c.rect.h = form_h.max(1);
                }
                walk(&mut c.children, form_h);
            }
        }
        walk(&mut self.controls, form_h);
    }

    pub fn apply_neumorphic_defaults(&mut self) {
        self.glass_style = GlassStyle::Neumorphic;
        self.background_color = NEUMORPHIC_FORM_BACKGROUND.into();
        self.background_gradient_enabled = false;
        each_control(&mut self.controls, &mut Control::apply_neumorphic_defaults);
    }

    pub fn apply_neumorphic_dark_defaults(&mut self) {
        self.glass_style = GlassStyle::NeumorphicDark;
        self.background_color = NEUMORPHIC_DARK_FORM_BACKGROUND.into();
        self.background_gradient_enabled = true;
        self.background_gradient_start_color = NEUMORPHIC_DARK_GRADIENT_START.into();
        self.background_gradient_end_color = NEUMORPHIC_DARK_GRADIENT_END.into();
        self.background_gradient_direction = "South".into();
        each_control(&mut self.controls, &mut Control::apply_neumorphic_dark_defaults);
    }

    /// The form's own appearance, back to what a **new** form carries — the
    /// form-level half of [`Control::reset_theme_owned_props`].
    ///
    /// These live as struct fields rather than in a property map, so they need
    /// their own reset; without it, switching away from Neumorphic Dark left
    /// the form wearing that style's gradient while every control had moved on.
    /// Only appearance is touched: the title, size, events, main-form
    /// designation, hosting and COBOL structure are the developer's.
    pub fn reset_theme_owned_appearance(&mut self) {
        let fresh = Form::new("_", "_", self.width, self.height);
        // The Spatial look's window glass is taken back off; a transparency
        // the developer chose is theirs and stays.
        if i64::from(self.transparency) == SPATIAL_FORM_TRANSPARENCY && self.background_color == SPATIAL_FORM_BACKGROUND {
            self.transparency = fresh.transparency;
        }
        self.background_color = fresh.background_color;
        self.background_gradient_enabled = fresh.background_gradient_enabled;
        self.background_gradient_start_color = fresh.background_gradient_start_color;
        self.background_gradient_end_color = fresh.background_gradient_end_color;
        self.background_gradient_direction = fresh.background_gradient_direction;
    }

    /// Apply the defaults a **new** form would carry under `style`, to the form
    /// and to every control — clearing whatever the previous style stamped
    /// (operator rule, 2026-08-21).
    pub fn apply_glass_style_defaults(&mut self, style: GlassStyle) {
        self.apply_glass_style_defaults_with(style, None);
    }

    /// [`Self::apply_glass_style_defaults`], with the project's own table for
    /// this theme laid over the shipped one (spec 016 Q2) — every control on
    /// the form, and the children inside its containers.
    pub fn apply_glass_style_defaults_with(
        &mut self,
        style: GlassStyle,
        defaults: Option<&ThemeDefaults>,
    ) {
        self.reset_theme_owned_appearance();
        each_control(&mut self.controls, &mut Control::reset_theme_owned_props);
        match style {
            GlassStyle::Neumorphic => self.apply_neumorphic_defaults(),
            GlassStyle::NeumorphicDark => self.apply_neumorphic_dark_defaults(),
            GlassStyle::Classic | GlassStyle::Enhanced => self.glass_style = style,
        }
        if let Some(d) = defaults {
            fn stamp(cs: &mut [Control], d: &ThemeDefaults) {
                for c in cs {
                    d.apply_to(c);
                    stamp(&mut c.children, d);
                }
            }
            stamp(&mut self.controls, d);
        }
    }


    /// The Spatial look on the whole form: the window's dim glass, and every
    /// control (children included) wearing [`Control::apply_spatial_defaults`].
    /// The glass style is left as it is — Spatial owns the look, so it is
    /// inert under it.
    pub fn apply_spatial_defaults(&mut self) {
        self.background_color = SPATIAL_FORM_BACKGROUND.into();
        self.transparency = SPATIAL_FORM_TRANSPARENCY as u8;
        each_control(&mut self.controls, &mut Control::apply_spatial_defaults);
    }

    /// [`Self::apply_glass_style_defaults_with`], or — when the theme the form
    /// actually wears is Spatial (`spatial`) — the Spatial look in place of the
    /// glass style's, with the project's table over it either way.
    pub fn apply_look_defaults_with(&mut self, spatial: bool, style: GlassStyle, defaults: Option<&ThemeDefaults>) {
        if !spatial {
            self.apply_glass_style_defaults_with(style, defaults);
            return;
        }
        self.reset_theme_owned_appearance();
        each_control(&mut self.controls, &mut Control::reset_theme_owned_props);
        self.apply_spatial_defaults();
        if let Some(d) = defaults {
            each_control(&mut self.controls, &mut |c: &mut Control| d.apply_to(c));
        }
    }

    /// Re-apply the defaults a new form would carry, after the **Theme** was
    /// changed (spec 007 / 050) — the theme's own half of the same rule.
    ///
    /// A procedural or asset-pack theme stamps no properties: it paints at
    /// render time. So "the defaults for the target theme" are the base ones
    /// plus whatever the glass style contributes — which is precisely
    /// [`Self::apply_glass_style_defaults`] with the style already in force.
    /// Switching theme therefore *clears* the outgoing theme's residue instead
    /// of leaving a form half dressed in each.
    pub fn apply_theme_defaults(&mut self, theme: Option<String>) {
        self.apply_theme_defaults_with(theme, None);
    }

    /// [`Self::apply_theme_defaults`], with the project's table for the theme
    /// being switched TO.
    pub fn apply_theme_defaults_with(
        &mut self,
        theme: Option<String>,
        defaults: Option<&ThemeDefaults>,
    ) {
        self.theme = theme.filter(|t| !t.trim().is_empty());
        let style = self.glass_style;
        self.apply_glass_style_defaults_with(style, defaults);
    }


    /// Fill the `REPOSITORY` block with the curated Rust-FFI type bridge
    /// ([`default_repository`]) **only when it is empty**. A developer who has
    /// written their own entries — even after removing the Rust types — is never
    /// overwritten. Called on form creation and on load.
    pub fn seed_repository_if_empty(&mut self) {
        if self.cobol_structure.repository.trim().is_empty() {
            self.cobol_structure.repository = default_repository();
        }
    }

    pub fn find_control(&self, id: &str) -> Option<&Control> {
        let upper = id.to_ascii_uppercase();
        self.controls.iter().find_map(|c| find_in(c, &upper))
    }

    /// Spec 063 R65 — the ids of the `AgentObject`s that are set to offer no tools, when
    /// **two or more** are: a form whose agents cannot call tools runs without tool calling
    /// (R66) rather than fail, and the developer is told so at design time. A single such agent
    /// is a plain chat, so it says nothing.
    pub fn agents_without_tools(&self) -> Vec<&str> {
        let ids: Vec<&str> = self.controls.iter().filter(|c| c.offers_no_tools()).map(|c| c.id.as_str()).collect();
        if ids.len() >= 2 {
            ids
        } else {
            Vec::new()
        }
    }

    pub fn find_control_mut(&mut self, id: &str) -> Option<&mut Control> {
        let upper = id.to_ascii_uppercase();
        self.controls
            .iter_mut()
            .find_map(|c| find_in_mut(c, &upper))
    }

    /// The existing data binding whose target is `control_id` (or, for a control
    /// array, the GroupBox hosting `control_id`'s array). Lets the binding editor
    /// re-open an already-configured control's settings for editing instead of
    /// starting blank. `None` when the control has no binding.
    pub fn binding_for_control(&self, control_id: &str) -> Option<&DataBindingDef> {
        let array_id = self
            .find_control(control_id)
            .and_then(|c| c.explicit_control_array_id());
        self.data_bindings.iter().find(|b| match &b.target {
            BindingTargetDescriptor::DataGrid { control_id: c }
            | BindingTargetDescriptor::Chart { control_id: c, .. }
            | BindingTargetDescriptor::ComboBox { control_id: c }
            | BindingTargetDescriptor::ListBox { control_id: c }
            | BindingTargetDescriptor::ScalarControl { control_id: c }
            | BindingTargetDescriptor::MarkerCollection { control_id: c } => {
                c.eq_ignore_ascii_case(control_id)
            }
            BindingTargetDescriptor::ControlArray { array_id: a, .. } => array_id
                .as_deref()
                .is_some_and(|aid| a.eq_ignore_ascii_case(aid)),
        })
    }

    pub fn binding_target_descriptor_for_control(
        &self,
        id: &str,
    ) -> Option<BindingTargetDescriptor> {
        let control = self.find_control(id)?;
        match control.approved_binding_target_kind()? {
            ApprovedBindingTargetKind::ControlArray => {
                let array_id = control.explicit_control_array_id()?;
                let parent_upper = control.id.to_ascii_uppercase();
                let mut member_control_ids: Vec<String> = self
                    .controls
                    .iter()
                    .filter(|candidate| {
                        candidate
                            .parent
                            .as_deref()
                            .map(|parent| parent.eq_ignore_ascii_case(&parent_upper))
                            .unwrap_or(false)
                    })
                    .map(|candidate| candidate.id.clone())
                    .collect();
                if member_control_ids.is_empty() {
                    member_control_ids = control
                        .children
                        .iter()
                        .map(|child| child.id.clone())
                        .collect();
                }
                member_control_ids.sort_by_key(|id| id.to_ascii_uppercase());
                Some(BindingTargetDescriptor::ControlArray {
                    array_id,
                    member_control_ids,
                })
            }
            _ => control.binding_target_descriptor(),
        }
    }

    pub fn array_binding_context_for_member(&self, id: &str) -> Option<(String, String)> {
        let control = self.find_control(id)?;
        let parent_id = control.parent.as_deref()?;
        let parent = self.find_control(parent_id)?;
        let array_id = parent.explicit_control_array_id()?;
        Some((array_id, control.id.clone()))
    }

    pub fn add_control(&mut self, mut ctrl: Control) {
        ctrl.tab_order = self.controls.len() as u32;
        ctrl.z_order = self.controls.len() as i32;
        self.controls.push(ctrl);
    }

    /// Remove a control unconditionally (no code preservation).
    /// Call `remove_control_with_code_check` from the IDE for interactive deletion.
    pub fn remove_control(&mut self, id: &str) {
        let upper = id.to_ascii_uppercase();
        self.controls.retain(|c| c.id.to_ascii_uppercase() != upper);
    }

    /// Check whether a control has any non-empty event code.
    /// Returns the list of (event_name, line_count) pairs that have code.
    pub fn control_has_code(&self, id: &str) -> Vec<(String, usize)> {
        let Some(ctrl) = self.find_control(id) else {
            return Vec::new();
        };
        ctrl.events
            .iter()
            .filter(|ev| ev.has_code())
            .map(|ev| (ev.event.clone(), ev.code_line_count()))
            .collect()
    }

    /// Rename a control's id throughout the form: children `parent` links,
    /// `LabelFor` associations, the control's own event handler ids + paragraph
    /// names, data-binding target/source references, and control references in
    /// handler / procedure code (`Old::…` / `Old(i)…`). Returns `false` (no
    /// change) when `new` is empty, unchanged, invalid, or already taken —
    /// by a control or by a layer (case-insensitive).
    pub fn rename_control(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty()
            || new.eq_ignore_ascii_case(old)
            || !is_valid_control_id(new)
            || self
                .controls
                .iter()
                .any(|c| c.id.eq_ignore_ascii_case(new) && !c.id.eq_ignore_ascii_case(old))
            // A layer shares the control namespace (spec 091 R4, R5).
            || self.layer_index(new).is_some()
        {
            return false;
        }
        let new = new.to_owned();

        for ctrl in &mut self.controls {
            // Events live on their control, so the renamed control's handlers are
            // exactly this control's events — re-derive their paragraph names.
            let is_target = ctrl.id.eq_ignore_ascii_case(old);
            if is_target {
                if matches!(ctrl.control_type, ControlType::GroupBox)
                    && ctrl
                        .get_prop("Caption")
                        .map(|v| {
                            let caption = v.as_str();
                            caption.eq_ignore_ascii_case(old)
                                || is_legacy_groupbox_generated_caption(caption)
                        })
                        .unwrap_or(false)
                {
                    ctrl.set_prop("Caption", PropValue::String(String::new()));
                }
                ctrl.id = new.clone();
            }
            if ctrl
                .parent
                .as_deref()
                .map(|p| p.eq_ignore_ascii_case(old))
                .unwrap_or(false)
            {
                ctrl.parent = Some(new.clone());
            }
            if ctrl
                .get_prop("LabelFor")
                .map(|v| v.as_str().eq_ignore_ascii_case(old))
                .unwrap_or(false)
            {
                ctrl.set_prop("LabelFor", PropValue::String(new.clone()));
            }
            for ev in &mut ctrl.events {
                if is_target {
                    ev.paragraph = derive_paragraph_name(&new, &ev.event);
                }
                rename_control_refs_in_code(&mut ev.code, old, &new);
            }
        }
        for ev in &mut self.form_events {
            rename_control_refs_in_code(&mut ev.code, old, &new);
        }
        for up in &mut self.user_procedures {
            rename_control_refs_in_code(&mut up.code, old, &new);
        }
        for binding in &mut self.data_bindings {
            rename_binding_control_refs(binding, old, &new);
        }
        true
    }

    /// Move a control's event code to the recycle bin, then remove the control.
    /// Called when the user chooses "Preserve in Recycle" in the deletion dialog.
    pub fn recycle_control(&mut self, id: &str, deleted_at: impl Into<String>) {
        let upper = id.to_ascii_uppercase();
        if let Some(ctrl) = self.find_control(&upper) {
            let events_with_code: Vec<EventBinding> = ctrl
                .events
                .iter()
                .filter(|ev| ev.has_code())
                .cloned()
                .collect();
            if !events_with_code.is_empty() {
                self.deleted_code.push(DeletedControlCode {
                    control_id: ctrl.id.clone(),
                    deleted_at: deleted_at.into(),
                    events: events_with_code,
                });
            }
        }
        self.controls.retain(|c| c.id.to_ascii_uppercase() != upper);
        // A deleted control must not leave dangling data-binding info behind:
        // drop any binding whose target control (or its host GroupBox for a
        // control array) or control-based source no longer exists, and drop any
        // per-field mapping pointing at a now-deleted member/column control.
        self.prune_orphaned_data_bindings();
    }

    /// Indices of the user procedures left orphaned by control deletions —
    /// the ones nothing can reach and that can no longer compile.
    ///
    /// A procedure is orphaned when all three hold:
    /// 1. it addresses at least one control (`receiver::member`) — a procedure
    ///    of pure COBOL depends on no control and is never orphaned;
    /// 2. NONE of the controls it addresses still exists;
    /// 3. no surviving handler, form event or other procedure names it, so
    ///    nothing calls it.
    ///
    /// All three are required because this decides the removal of code the
    /// developer may have written: a procedure that still has one live control
    /// or one live caller is a procedure with a defect, not an orphan, and the
    /// developer must be the one to resolve it.
    ///
    /// Run to a fixpoint: removing a procedure can leave the only procedure it
    /// called with no caller either. Indices are ascending and refer to the
    /// list as it stands, so remove them from the highest down.
    ///
    /// Observed live: an agent created `UPDATE-CONCATENATION` over fifteen
    /// TextBoxes; the developer deleted every control, and the procedure —
    /// which is form-level, not control-level — stayed behind. Its body ended
    /// with its own `GOBACK.`, so the form could no longer be launched at all
    /// ("paragraph 'GOBACK' is declared more than once"), and nothing on
    /// screen explained why (operator, 2026-07-31).
    pub fn orphaned_user_procedures(&self) -> Vec<usize> {
        // Every control, at every depth. `controls` is a **tree**: a Button
        // inside a GroupBox lives in that GroupBox's `children`, so a scan of
        // the top level alone misses most of a real form — and then a procedure
        // addressing a nested control looks like one whose controls were all
        // deleted. Since a newly created procedure has no caller yet either, it
        // was removed the first time the developer pressed Save.
        let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
        for ctrl in &self.controls {
            collect_control_ids(ctrl, &mut live);
        }
        let mut doomed: std::collections::HashSet<usize> = std::collections::HashSet::new();
        loop {
            let mut grew = false;
            for (i, proc) in self.user_procedures.iter().enumerate() {
                if doomed.contains(&i) {
                    continue;
                }
                let refs = control_refs_in_code(&proc.code);
                if refs.is_empty() || refs.iter().any(|r| live.contains(r)) {
                    continue;
                }
                // Handlers at every depth too: the button that calls a common
                // procedure is usually inside a GroupBox or a panel, and reading
                // only top-level handlers made such a procedure look uncalled.
                let called = self
                    .controls
                    .iter()
                    .flat_map(control_events)
                    .chain(self.form_events.iter())
                    .any(|ev| code_mentions_word(&ev.code, &proc.name))
                    || self
                        .user_procedures
                        .iter()
                        .enumerate()
                        .any(|(j, other)| {
                            j != i
                                && !doomed.contains(&j)
                                && code_mentions_word(&other.code, &proc.name)
                        });
                if !called {
                    doomed.insert(i);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let mut out: Vec<usize> = doomed.into_iter().collect();
        out.sort_unstable();
        out
    }

    /// Remove data bindings orphaned by a control deletion. A whole binding is
    /// dropped when its **target** control is gone (for a control array, its host
    /// GroupBox — resolved by array id), or when its control-based **source**
    /// (SQL / REST / Agent host control) is gone. Surviving bindings additionally
    /// lose any field mapping that points at a deleted member/column control, so
    /// a repeating-group or grid binding never keeps a dangling mapping after one
    /// of its member controls is removed. Idempotent — safe to call after every
    /// single-control delete in a cascade, and safe to call before Run/Save to
    /// self-heal a form whose orphan was created before delete-time pruning
    /// existed (the guardian would otherwise block on `missing-target-control`).
    ///
    /// Returns the number of orphaned items removed (whole bindings + dangling
    /// mappings on survivors); `0` means nothing changed.
    pub fn prune_orphaned_data_bindings(&mut self) -> usize {
        use std::collections::HashSet;
        // Every control at every depth — `controls` is a tree. A DataGrid or a
        // ComboBox inside a GroupBox is the normal case, not the exotic one, and
        // reading only the top level made every binding onto one look like a
        // binding whose target had been deleted.
        let mut ctrl_ids: HashSet<String> = HashSet::new();
        for ctrl in &self.controls {
            collect_control_ids(ctrl, &mut ctrl_ids);
        }
        let mut array_ids: HashSet<String> = HashSet::new();
        for ctrl in &self.controls {
            collect_control_array_ids(ctrl, &mut array_ids);
        }
        let has_ctrl = |id: &str| ctrl_ids.contains(&id.to_ascii_uppercase());
        let has_array = |id: &str| array_ids.contains(&id.to_ascii_uppercase());

        // 1. Drop whole bindings whose target (or control-based source) is gone.
        let before_bindings = self.data_bindings.len();
        self.data_bindings.retain(|binding| {
            let target_ok = match &binding.target {
                BindingTargetDescriptor::DataGrid { control_id }
                | BindingTargetDescriptor::Chart { control_id, .. }
                | BindingTargetDescriptor::ComboBox { control_id }
                | BindingTargetDescriptor::ListBox { control_id }
                | BindingTargetDescriptor::ScalarControl { control_id }
                | BindingTargetDescriptor::MarkerCollection { control_id } => has_ctrl(control_id),
                BindingTargetDescriptor::ControlArray { array_id, .. } => has_array(array_id),
            };
            let source_ok = match &binding.source {
                BindingSourceDescriptor::Sql {
                    source_control_id, ..
                }
                | BindingSourceDescriptor::RestApi {
                    source_control_id, ..
                }
                | BindingSourceDescriptor::AgentAi {
                    source_control_id, ..
                }
                | BindingSourceDescriptor::PartiQl {
                    source_control_id, ..
                } => source_control_id.trim().is_empty() || has_ctrl(source_control_id),
                _ => true,
            };
            target_ok && source_ok
        });
        let mut removed = before_bindings - self.data_bindings.len();

        // 2. On surviving bindings, drop dangling per-field mappings (a
        //    member/column control deleted while its host grid/array survives).
        for binding in &mut self.data_bindings {
            let before = binding.mappings.len();
            binding.mappings.retain(|m| match &m.target {
                BindingTargetPath::GridColumn { control_id, .. }
                | BindingTargetPath::ChartCategory { control_id }
                | BindingTargetPath::ChartValueSeries { control_id, .. }
                | BindingTargetPath::ChartSeriesLabel { control_id, .. }
                | BindingTargetPath::ListDisplayItem { control_id }
                | BindingTargetPath::ListValue { control_id }
                | BindingTargetPath::ScalarValue { control_id }
                | BindingTargetPath::MarkerField { control_id, .. }
                | BindingTargetPath::ControlProperty { control_id, .. } => has_ctrl(control_id),
            });
            removed += before - binding.mappings.len();
        }

        removed
    }

    /// Restore a recycled control's code entries back into an existing control
    /// (e.g. if the user re-added the control and wants its old code back).
    pub fn restore_from_recycle(&mut self, deleted_at: &str, target_control_id: &str) {
        let Some(pos) = self
            .deleted_code
            .iter()
            .position(|d| d.deleted_at == deleted_at)
        else {
            return;
        };
        let recycled = self.deleted_code.remove(pos);
        let upper = target_control_id.to_ascii_uppercase();
        if let Some(ctrl) = self.find_control_mut(&upper) {
            for recycled_ev in recycled.events {
                if let Some(existing) = ctrl
                    .events
                    .iter_mut()
                    .find(|e| e.event == recycled_ev.event)
                {
                    existing.code = recycled_ev.code;
                } else {
                    ctrl.events.push(recycled_ev);
                }
            }
        }
    }

    /// Return controls sorted by z_order ascending (for rendering back-to-front).
    pub fn controls_by_z(&self) -> Vec<&Control> {
        let mut v: Vec<&Control> = self.controls.iter().collect();
        v.sort_by_key(|c| c.z_order);
        v
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

fn find_in<'a>(ctrl: &'a Control, id: &str) -> Option<&'a Control> {
    if ctrl.id.to_ascii_uppercase() == id {
        return Some(ctrl);
    }
    ctrl.children.iter().find_map(|c| find_in(c, id))
}

/// Collect `ctrl`'s id and every descendant's, upper-cased.
fn collect_control_ids(ctrl: &Control, out: &mut std::collections::HashSet<String>) {
    out.insert(ctrl.id.to_ascii_uppercase());
    for child in &ctrl.children {
        collect_control_ids(child, out);
    }
}

/// Collect the explicit control-array id of `ctrl` and every descendant.
fn collect_control_array_ids(ctrl: &Control, out: &mut std::collections::HashSet<String>) {
    if let Some(id) = ctrl.explicit_control_array_id() {
        out.insert(id.to_ascii_uppercase());
    }
    for child in &ctrl.children {
        collect_control_array_ids(child, out);
    }
}

/// Every event binding on `ctrl` and its descendants.
///
/// A form is a tree, so "the handlers of this form" is never
/// `controls.iter().flat_map(|c| c.events.iter())` — that reads the top level
/// and stops.
fn control_events(ctrl: &Control) -> Vec<&EventBinding> {
    let mut out: Vec<&EventBinding> = ctrl.events.iter().collect();
    for child in &ctrl.children {
        out.extend(control_events(child));
    }
    out
}

fn find_in_mut<'a>(ctrl: &'a mut Control, id: &str) -> Option<&'a mut Control> {
    if ctrl.id.to_ascii_uppercase() == id {
        return Some(ctrl);
    }
    ctrl.children.iter_mut().find_map(|c| find_in_mut(c, id))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod orphan_procedure_tests {
    use super::*;

    fn proc(name: &str, code: &str) -> UserProcedure {
        UserProcedure {
            name: name.into(),
            code: code.into(),
        }
    }

    fn form_with(controls: &[&str], procs: Vec<UserProcedure>) -> Form {
        let mut form = Form::new("F", "T", 400, 300);
        for (i, id) in controls.iter().enumerate() {
            form.controls
                .push(Control::new(*id, ControlType::TextBox, 0, i as i32 * 30));
        }
        form.user_procedures = procs;
        form
    }

    /// The shape that broke PowerDemo3: a procedure over fifteen TextBoxes,
    /// every one of them deleted. It is form-level, so deleting the controls
    /// left it behind, invisible on the canvas — and its body was enough to
    /// stop the form from launching at all.
    #[test]
    fn a_procedure_whose_every_control_is_gone_is_orphaned() {
        let body = "       PROCEDURE DIVISION.\n           STRING txt1::Text DELIMITED BY SIZE \
                    txt2::Text DELIMITED BY SIZE INTO WS-X\n           MOVE WS-X TO \
                    lblConcat::Caption.";
        let form = form_with(&[], vec![proc("UPDATE-CONCATENATION", body)]);
        assert_eq!(form.orphaned_user_procedures(), vec![0]);
        // One surviving control it addresses is enough to keep it: that is a
        // defect for the developer to resolve, not an orphan to remove.
        let form = form_with(&["TXT2"], vec![proc("UPDATE-CONCATENATION", body)]);
        assert!(form.orphaned_user_procedures().is_empty());
    }

    /// The same blind spot, in the code that deletes **data bindings**: it runs
    /// on the same Save, and a DataGrid inside a GroupBox is the normal case.
    /// Losing a binding costs the developer a whole configuration dialog's
    /// worth of work, silently.
    #[test]
    fn a_binding_onto_a_nested_control_is_not_pruned() {
        let mut form = Form::new("F", "T", 400, 300);
        let mut group = Control::new("PANEL-1", ControlType::GroupBox, 0, 0);
        group
            .children
            .push(Control::new("GRID-1", ControlType::DataGrid, 10, 10));
        form.controls.push(group);
        form.data_bindings.push(DataBindingDef::new(
            "b1",
            "Customers",
            BindingSourceDescriptor::CobolTable {
                table_name: "WS-CUSTOMERS".into(),
                occurs_item: "WS-CUST".into(),
                fields: Vec::new(),
                key_fields: Vec::new(),
                writable: false,
            },
            BindingTargetDescriptor::DataGrid {
                control_id: "GRID-1".into(),
            },
        ));

        let removed = form.prune_orphaned_data_bindings();
        assert_eq!(
            removed, 0,
            "a binding onto a control inside a container was pruned as orphaned"
        );
        assert_eq!(form.data_bindings.len(), 1);
    }

    /// **A control inside a container is still a control.** `Form::controls` is
    /// a tree — a Button inside a GroupBox lives in that GroupBox's `children`,
    /// not at the top level — so a scan that only walks the top level cannot see
    /// most of a real form's controls.
    ///
    /// The cost is not cosmetic: a procedure that addresses a nested control
    /// looks like one whose every control was deleted, and a brand-new procedure
    /// is never called by anything yet, so it is removed the first time the
    /// developer presses Save.
    #[test]
    fn a_procedure_addressing_a_nested_control_is_not_orphaned() {
        let mut form = Form::new("F", "T", 400, 300);
        let mut group = Control::new("PANEL-1", ControlType::GroupBox, 0, 0);
        group
            .children
            .push(Control::new("TXT1", ControlType::TextBox, 10, 10));
        form.controls.push(group);
        form.user_procedures = vec![proc(
            "UPDATE-TOTAL",
            "       PROCEDURE DIVISION.\n           MOVE txt1::Text TO WS-X.",
        )];

        assert!(
            form.orphaned_user_procedures().is_empty(),
            "a procedure addressing a control inside a container was treated as \
             an orphan — its control exists, it is just not at the top level"
        );
    }

    /// The same blind spot from the other direction: the handler that calls a
    /// procedure usually belongs to a control inside a container.
    #[test]
    fn a_procedure_called_from_a_nested_controls_handler_is_not_orphaned() {
        let mut form = Form::new("F", "T", 400, 300);
        let mut group = Control::new("PANEL-1", ControlType::GroupBox, 0, 0);
        let mut button = Control::new("SAVE-BTN", ControlType::Button, 10, 10);
        button.events.push(EventBinding {
            event: "onClick".into(),
            paragraph: "SAVE-BTN--onClick".into(),
            code: "       PROCEDURE DIVISION.\n           CALL \"UPDATE-TOTAL\".".into(),
        });
        group.children.push(button);
        form.controls.push(group);
        // Its own controls are all gone, so only the CALL can save it.
        form.user_procedures = vec![proc(
            "UPDATE-TOTAL",
            "       PROCEDURE DIVISION.\n           MOVE txtGone::Text TO WS-X.",
        )];

        assert!(
            form.orphaned_user_procedures().is_empty(),
            "a procedure called from a nested control's handler was treated as \
             uncalled — the CALL is there, just not on a top-level control"
        );
    }

    /// Deleting code is not a cleanup when someone still calls it.
    #[test]
    fn a_procedure_something_still_calls_is_never_removed() {
        let body = "       PROCEDURE DIVISION.\n           MOVE txt1::Text TO WS-X.";
        let caller = "       PROCEDURE DIVISION.\n           PERFORM UPDATE-CONCATENATION.";

        // Called from a surviving control's handler.
        let mut form = form_with(&["BTN"], vec![proc("UPDATE-CONCATENATION", body)]);
        form.controls[0].events.push(EventBinding {
            event: "onClick".into(),
            paragraph: "BTN--ONCLICK".into(),
            code: caller.into(),
        });
        assert!(form.orphaned_user_procedures().is_empty());

        // Called from a form event.
        let mut form = form_with(&[], vec![proc("UPDATE-CONCATENATION", body)]);
        form.form_events.push(EventBinding {
            event: "onLoad".into(),
            paragraph: "F--ONLOAD".into(),
            code: caller.into(),
        });
        assert!(form.orphaned_user_procedures().is_empty());

        // Called from another procedure that is itself still reachable.
        let mut form = form_with(&["TXT9"], vec![proc("UPDATE-CONCATENATION", body)]);
        form.user_procedures
            .push(proc("RECALC", "       PROCEDURE DIVISION.\n           PERFORM UPDATE-CONCATENATION.\n           MOVE txt9::Text TO WS-Y."));
        assert!(form.orphaned_user_procedures().is_empty());
    }

    /// A procedure of pure COBOL depends on no control, so no deletion can
    /// orphan it — however many controls disappear around it.
    #[test]
    fn a_procedure_that_addresses_no_control_is_left_alone() {
        let form = form_with(
            &[],
            vec![proc(
                "ROUND-TOTAL",
                "       PROCEDURE DIVISION.\n           COMPUTE WS-T = WS-A + WS-B.",
            )],
        );
        assert!(form.orphaned_user_procedures().is_empty());
    }

    /// Removing an orphan can strand the only procedure it called: the sweep
    /// runs to a fixpoint, so one deletion does not need a second sweep.
    #[test]
    fn an_orphan_takes_what_only_it_called_with_it() {
        let form = form_with(
            &[],
            vec![
                proc(
                    "TOP",
                    "       PROCEDURE DIVISION.\n           MOVE txt1::Text TO WS-X.\n           PERFORM HELPER.",
                ),
                proc(
                    "HELPER",
                    "       PROCEDURE DIVISION.\n           MOVE txt2::Text TO WS-Y.",
                ),
            ],
        );
        assert_eq!(form.orphaned_user_procedures(), vec![0, 1]);
    }

    #[test]
    fn control_references_are_read_from_the_member_operator() {
        let refs = control_refs_in_code(
            "MOVE txt1::Text TO WS-X\nSET Save-Button::Enabled TO 0\nMOVE WS-X TO WS-Y",
        );
        assert_eq!(refs, vec!["TXT1", "SAVE-BUTTON"]);
        // A bare word is any COBOL identifier, not a control.
        assert!(control_refs_in_code("PERFORM UPDATE-CONCATENATION.").is_empty());
    }
}

#[cfg(test)]
mod start_position_tests {
    use super::*;

    #[test]
    fn round_trips_every_variant_through_as_str_and_from_str() {
        for pos in FormStartPosition::ALL {
            assert_eq!(FormStartPosition::from_str(pos.as_str()), pos);
        }
        // Anything unrecognised — including an empty/absent attribute — is
        // System, the one variant a form that never opted in already has.
        assert_eq!(FormStartPosition::from_str(""), FormStartPosition::System);
        assert_eq!(FormStartPosition::from_str("bogus"), FormStartPosition::System);
        assert_eq!(FormStartPosition::default(), FormStartPosition::System);
    }

    #[test]
    fn only_the_nine_screen_relative_variants_compute_a_position() {
        for pos in [FormStartPosition::System, FormStartPosition::Custom] {
            assert!(
                resolved_start_position(pos, (1920.0, 1080.0), (800.0, 600.0)).is_none(),
                "{pos:?} must not compute a screen position — the caller \
                 already has its own answer (OS default, or Form::x/y)"
            );
        }
        let relative = [
            FormStartPosition::TopLeft,
            FormStartPosition::TopCenter,
            FormStartPosition::TopRight,
            FormStartPosition::MiddleLeft,
            FormStartPosition::Center,
            FormStartPosition::MiddleRight,
            FormStartPosition::BottomLeft,
            FormStartPosition::BottomCenter,
            FormStartPosition::BottomRight,
        ];
        assert_eq!(relative.len(), 9, "8 directions plus Screen Center");
        for pos in relative {
            assert!(resolved_start_position(pos, (1920.0, 1080.0), (800.0, 600.0)).is_some());
        }
    }

    /// The nine positions on a concrete screen/window pair — the numbers a
    /// developer would actually see, not just "some value came back".
    #[test]
    fn computes_the_expected_corner_edge_and_center_coordinates() {
        let screen = (1920.0, 1080.0);
        let window = (800.0, 600.0);
        let at = |pos| resolved_start_position(pos, screen, window).unwrap();

        assert_eq!(at(FormStartPosition::TopLeft), (0.0, 0.0));
        assert_eq!(at(FormStartPosition::TopRight), (1120.0, 0.0));
        assert_eq!(at(FormStartPosition::BottomLeft), (0.0, 480.0));
        assert_eq!(at(FormStartPosition::BottomRight), (1120.0, 480.0));
        assert_eq!(at(FormStartPosition::Center), (560.0, 240.0));
        assert_eq!(at(FormStartPosition::TopCenter), (560.0, 0.0));
        assert_eq!(at(FormStartPosition::BottomCenter), (560.0, 480.0));
        assert_eq!(at(FormStartPosition::MiddleLeft), (0.0, 240.0));
        assert_eq!(at(FormStartPosition::MiddleRight), (1120.0, 240.0));
    }

    /// A window bigger than the screen (an ultra-wide design opened on a
    /// laptop) must not compute a negative, off-screen origin — it pins to
    /// the near edge instead.
    #[test]
    fn a_window_larger_than_the_screen_clamps_to_the_near_edge() {
        let got = resolved_start_position(
            FormStartPosition::BottomRight,
            (800.0, 600.0),
            (1200.0, 900.0),
        )
        .unwrap();
        assert_eq!(got, (0.0, 0.0), "clamped, never negative: {got:?}");
        let center = resolved_start_position(
            FormStartPosition::Center,
            (800.0, 600.0),
            (1200.0, 900.0),
        )
        .unwrap();
        assert_eq!(center, (0.0, 0.0));
    }

    /// A brand-new form and one loaded from a `.cfrm` that never named the
    /// feature must be indistinguishable: `System`, `(0, 0)`.
    #[test]
    fn a_fresh_form_defaults_to_system_at_the_origin() {
        let form = Form::new("F", "T", 400, 300);
        assert_eq!(form.start_position, FormStartPosition::System);
        assert_eq!((form.x, form.y), (0, 0));
    }
}

#[cfg(test)]
mod tests {

    /// **A rotated line is clickable where it is DRAWN, not where its rect is.**
    ///
    /// A 200x4 line turned upright is painted as a vertical segment running far
    /// above and below its own rect, while the rect stays a thin horizontal
    /// strip. Hit-testing the rect asked the pointer to be somewhere the line
    /// is not, which is why a rotated line was almost unselectable (operator,
    /// 2026-09-06).
    #[test]
    fn a_rotated_line_is_hit_along_the_segment_it_draws() {
        // The default Line rect, turned upright.
        let (x, y, w, h) = (0.0, 0.0, 200.0, 4.0);
        let upright = Some(90);
        let rect = Rect::new(0, 0, 200, 4);

        // The drawn segment runs vertically through the rect's centre, well
        // outside the rect at both ends.
        let (a, b) = line_endpoints(x, y, w, h, upright, "Horizontal");
        // Approximately: cos(90 degrees) is not exactly zero in f32.
        let near = |got: (f32, f32), want: (f32, f32)| {
            assert!(
                (got.0 - want.0).abs() < 0.01 && (got.1 - want.1).abs() < 0.01,
                "got {got:?}, want {want:?}"
            );
        };
        near(a, (100.0, -98.0));
        near(b, (100.0, 102.0));

        // A point ON that segment but OUTSIDE the rect: the whole defect.
        assert!(
            !rect.contains(100, 80),
            "the point must be outside the rect, or this proves nothing"
        );
        assert!(
            line_contains_point(x, y, w, h, upright, "Horizontal", 1.0, 100.0, 80.0),
            "a click on the drawn line must select it"
        );
        assert!(
            line_contains_point(x, y, w, h, upright, "Horizontal", 1.0, 100.0, -90.0),
            "…at the other end too"
        );

        // And the converse: inside the rect but nowhere near the line. This is
        // the deliberate trade — the clickable area IS the line now.
        assert!(rect.contains(10, 2));
        assert!(
            !line_contains_point(x, y, w, h, upright, "Horizontal", 1.0, 10.0, 2.0),
            "the rect is no longer the target; the segment is"
        );
    }

    /// Spec 058 plan §5's highest-severity flagged risk, made concrete:
    /// `ControlType::from_str` is NOT an exhaustive match, so a forgotten
    /// `"Viewer" => ControlType::Viewer` arm compiles clean and silently
    /// deserializes a saved Viewer control back as `Custom` on the next load
    /// — no compile error, and until this test, nothing caught it either.
    #[test]
    fn from_str_recovers_viewer_not_custom() {
        let mut form = super::Form::new("F1", "Test", 400, 300);
        form.controls
            .push(super::Control::new("VWR-1", super::ControlType::Viewer, 10, 10));

        let xml = crate::form_to_string(&form).expect("form_to_string failed");
        let loaded = crate::load_form_from_str(&xml).expect("load_form_from_str failed");

        assert_eq!(loaded.controls.len(), 1, "the control must survive the round trip");
        assert_eq!(
            loaded.controls[0].control_type,
            super::ControlType::Viewer,
            "a saved Viewer must reload as ControlType::Viewer, not silently as Custom \
             (report the reloaded type: {:?})",
            loaded.controls[0].control_type
        );
    }

    /// Spec 058 plan §3 — the documented defaults a freshly-dropped Viewer
    /// seeds, printed so a wrong default is visible by name, not inferred
    /// from a failing assert with no context.
    #[test]
    fn viewer_seeds_the_documented_property_defaults() {
        let ctrl = super::Control::new("VWR-1", super::ControlType::Viewer, 0, 0);
        let expect_str = |name: &str, want: &str| {
            let got = ctrl.get_prop(name).map(|v| v.as_str().to_owned());
            println!("Viewer.{name} = {got:?} (want {want:?})");
            assert_eq!(got.as_deref(), Some(want), "Viewer.{name}");
        };
        let expect_int = |name: &str, want: i64| {
            let got = ctrl.get_prop(name).and_then(|v| match v {
                super::PropValue::Int(n) => Some(*n),
                _ => None,
            });
            println!("Viewer.{name} = {got:?} (want {want})");
            assert_eq!(got, Some(want), "Viewer.{name}");
        };
        let expect_bool = |name: &str, want: bool| {
            let got = ctrl.get_prop(name).and_then(|v| match v {
                super::PropValue::Bool(b) => Some(*b),
                _ => None,
            });
            println!("Viewer.{name} = {got:?} (want {want})");
            assert_eq!(got, Some(want), "Viewer.{name}");
        };

        expect_str("Format", "");
        expect_str("Layout", "Page");
        expect_bool("Fullscreen", false);
        expect_str("SplitMode", "None");
        expect_bool("RenderAsHtml", true);
        expect_str("HistoryList", "");
        expect_int("Progress", 0);
        expect_str("LastError", "");
        for view in ["View1", "View2"] {
            expect_str(&format!("{view}Source"), "");
            expect_int(&format!("{view}Page"), 1);
            expect_int(&format!("{view}Zoom"), 100);
            expect_str(&format!("{view}ViewMode"), "Full");
            expect_int(&format!("{view}CardSize"), 55);
            expect_bool(&format!("{view}ShowFilmstrip"), false);
            expect_int(&format!("{view}ScrollPosition"), 0);
            expect_str(&format!("{view}SearchText"), "");
            expect_bool(&format!("{view}SearchCaseSensitive"), false);
            expect_bool(&format!("{view}SearchHighlightEnabled"), true);
            expect_int(&format!("{view}SearchCurrentMatch"), 0);
            expect_int(&format!("{view}SearchMatchCount"), 0);
            expect_bool(&format!("{view}FindOpen"), false);
        }
        // FontSize is the universal prelude's, not Viewer's own — confirm it
        // was not accidentally shadowed by a duplicate insert.
        expect_int("FontSize", 14);
    }

    /// An unrotated line still behaves, and the slack makes a hairline grabbable.
    #[test]
    fn a_hairline_is_still_grabbable_and_a_thick_line_is_wider() {
        let (x, y, w, h) = (0.0, 0.0, 200.0, 4.0);
        // Horizontal preset: the segment runs along the rect's vertical centre.
        let on = |px: f32, py: f32, thickness: f32| {
            line_contains_point(x, y, w, h, None, "Horizontal", thickness, px, py)
        };
        assert!(on(100.0, 2.0, 1.0), "dead on the line");
        assert!(on(100.0, 2.0 + LINE_HIT_SLACK, 1.0), "within the slack");
        assert!(
            !on(100.0, 2.0 + LINE_HIT_SLACK + 2.0, 1.0),
            "and not beyond it"
        );

        // A thick line is grabbable across its own width, not just the slack.
        assert!(
            on(100.0, 2.0 + 10.0, 20.0),
            "half of a 20px stroke is inside the line itself"
        );

        // Past the ends, not just past the sides.
        assert!(!on(-20.0, 2.0, 1.0), "before the start");
        assert!(!on(220.0, 2.0, 1.0), "past the end");
    }

    /// The distance helper is the ordinary point-to-segment one, ends included.
    #[test]
    fn distance_to_a_segment_clamps_at_both_ends() {
        let a = (0.0, 0.0);
        let b = (10.0, 0.0);
        assert_eq!(distance_to_segment(5.0, 0.0, a, b), 0.0, "on it");
        assert_eq!(distance_to_segment(5.0, 3.0, a, b), 3.0, "perpendicular");
        // Beyond an end it is the distance to that END, not to the infinite line.
        assert_eq!(distance_to_segment(-4.0, 0.0, a, b), 4.0);
        assert_eq!(distance_to_segment(14.0, 0.0, a, b), 4.0);
        // A degenerate segment is a point.
        assert_eq!(distance_to_segment(3.0, 4.0, a, a), 5.0);
    }

    /// A status bar is as wide as its window, always — and unlike the MenuBar
    /// there is no property and no opt-out. Its Y and Height stay the
    /// developer's.
    #[test]
    fn a_status_bar_spans_the_form_width_and_keeps_its_own_height() {
        let mut form = Form::new("F", "F", 1288, 720);
        let mut bar = Control::new("SB", ControlType::StatusBar, 40, 690);
        bar.rect = Rect::new(40, 690, 400, 22);
        form.add_control(bar);

        form.sync_status_bars();
        let bar = form.find_control("SB").expect("bar");
        assert_eq!((bar.rect.x, bar.rect.w), (0, 1288), "full width, from x = 0");
        assert_eq!(
            (bar.rect.y, bar.rect.h),
            (690, 22),
            "where it sits and how tall it is stay the developer's"
        );

        // …and it follows a form resize with nothing to set.
        form.width = 640;
        form.sync_status_bars();
        assert_eq!(form.find_control("SB").expect("bar").rect.w, 640);
    }

    /// A status bar nested in a container — by a hand-edited `.cfrm`, or one
    /// saved before the rule existed — is moved out to the form. Moved, never
    /// removed: the control keeps its id, its properties and its handlers.
    #[test]
    fn a_status_bar_is_taken_out_of_any_container() {
        let mut form = Form::new("F", "F", 900, 600);
        form.add_control(Control::new("Panel-1", ControlType::Panel, 20, 20));
        let mut bar = Control::new("SB", ControlType::StatusBar, 30, 500);
        bar.rect = Rect::new(30, 500, 200, 22);
        bar.parent = Some("Panel-1".into());
        bar.tab = Some(2);
        bar.set_prop("Items", PropValue::String("Ready".into()));
        form.add_control(bar);

        form.sync_status_bars();
        let bar = form.find_control("SB").expect("the bar is never deleted");
        assert_eq!(bar.parent, None, "a status bar belongs to the form");
        assert_eq!(bar.tab, None, "and to no tab page either");
        assert_eq!(
            bar.get_prop("Items").map(|v| v.as_str().to_string()),
            Some("Ready".to_string()),
            "moving it must not touch what the developer put on it"
        );
        assert!(
            form.find_control("Panel-1").is_some(),
            "the container it came out of is untouched"
        );
    }

    /// A MenuBar ships `Free`: the width it was drawn at, exactly as before
    /// the property existed. Anything else would move every existing form.
    #[test]
    fn a_menu_bar_ships_free_and_a_free_bar_is_never_moved() {
        let bar = Control::new("MB", ControlType::MenuBar, 10, 10);
        assert_eq!(
            bar.get_prop("MenuBarStyle").map(|v| v.as_str().to_string()),
            Some("Free".to_string()),
            "the default must be the historical behaviour"
        );
        assert!(!bar.menu_bar_responsive());

        let mut form = Form::new("F", "F", 800, 600);
        let mut bar = Control::new("MB", ControlType::MenuBar, 10, 10);
        bar.rect = Rect::new(10, 12, 400, 24);
        form.add_control(bar);
        form.sync_menu_bar_responsive();
        let bar = form.find_control("MB").expect("bar");
        assert_eq!(
            (bar.rect.x, bar.rect.w),
            (10, 400),
            "a Free bar keeps the geometry it was drawn with"
        );
    }

    /// A form saved before `MenuBarStyle` existed carries no such property, and
    /// must read as `Free` rather than silently becoming responsive.
    #[test]
    fn a_bar_with_no_style_property_is_free() {
        let mut bar = Control::new("MB", ControlType::MenuBar, 0, 0);
        bar.properties.shift_remove("MenuBarStyle");
        assert!(
            !bar.menu_bar_responsive(),
            "a missing property is the old behaviour, never the new one"
        );
    }

    /// `Responsive` takes the form's full width — and ONLY the width. The
    /// bar's Y and Height stay the developer's, which is what separates this
    /// from the SideMenu's FullHeight taking the whole vertical extent.
    #[test]
    fn a_responsive_bar_spans_the_form_width_and_nothing_else() {
        let mut form = Form::new("F", "F", 1288, 720);
        let mut bar = Control::new("MB", ControlType::MenuBar, 10, 10);
        bar.rect = Rect::new(40, 12, 400, 28);
        bar.set_prop("MenuBarStyle", PropValue::String("Responsive".into()));
        form.add_control(bar);

        form.sync_menu_bar_responsive();
        let bar = form.find_control("MB").expect("bar");
        assert_eq!(bar.rect.x, 0, "a responsive bar starts at the left edge");
        assert_eq!(bar.rect.w, 1288, "and runs the form's whole width");
        assert_eq!((bar.rect.y, bar.rect.h), (12, 28), "Y and Height are untouched");
    }

    /// The bar follows a form resize, the way the sidebar follows one.
    #[test]
    fn a_responsive_bar_follows_a_form_resize() {
        let mut form = Form::new("F", "F", 800, 600);
        let mut bar = Control::new("MB", ControlType::MenuBar, 0, 0);
        bar.set_prop("MenuBarStyle", PropValue::String("Responsive".into()));
        form.add_control(bar);
        form.sync_menu_bar_responsive();
        assert_eq!(form.find_control("MB").unwrap().rect.w, 800);

        form.width = 1440;
        form.sync_menu_bar_responsive();
        assert_eq!(
            form.find_control("MB").unwrap().rect.w,
            1440,
            "the width is re-derived, not remembered"
        );
    }

    /// The style is spelled case-insensitively but means only the one word:
    /// a typo is Free, never a half-applied Responsive.
    #[test]
    fn only_the_word_responsive_turns_it_on() {
        let mut bar = Control::new("MB", ControlType::MenuBar, 0, 0);
        for word in ["Responsive", "responsive", "  RESPONSIVE  "] {
            bar.set_prop("MenuBarStyle", PropValue::String(word.into()));
            assert!(bar.menu_bar_responsive(), "{word:?} must turn it on");
        }
        for word in ["Free", "", "Responsivo", "Stretch", "true"] {
            bar.set_prop("MenuBarStyle", PropValue::String(word.into()));
            assert!(!bar.menu_bar_responsive(), "{word:?} must NOT turn it on");
        }
    }

    /// At run time a Responsive MenuBar and a StatusBar follow the WINDOW's
    /// width; a Free MenuBar and every other control keep their design rect,
    /// and each bar keeps its own Y and Height.
    #[test]
    fn window_bars_follow_the_running_windows_width() {
        let mut resp = Control::new("MB", ControlType::MenuBar, 0, 0);
        resp.set_prop("MenuBarStyle", PropValue::String("Responsive".into()));
        resp.rect = Rect::new(0, 0, 640, 28);
        let mut free = Control::new("MF", ControlType::MenuBar, 0, 0);
        free.rect = Rect::new(20, 40, 300, 28);
        let mut status = Control::new("SB", ControlType::StatusBar, 0, 0);
        status.rect = Rect::new(0, 452, 640, 24);
        let mut btn = Control::new("B", ControlType::Button, 0, 0);
        btn.rect = Rect::new(10, 100, 80, 30);
        let mut controls = vec![resp, free, status, btn];
        Form::stretch_window_bars(&mut controls, 1024.0);
        assert_eq!((controls[0].rect.x, controls[0].rect.w, controls[0].rect.h), (0, 1024, 28));
        assert_eq!(controls[1].rect, Rect::new(20, 40, 300, 28), "Free is the developer's");
        assert_eq!((controls[2].rect.y, controls[2].rect.w, controls[2].rect.h), (452, 1024, 24));
        assert_eq!(controls[3].rect, Rect::new(10, 100, 80, 30));
    }

    /// The property belongs to the bar alone — a SideMenu is the vertical
    /// mirror and has `FullHeight` for this.
    #[test]
    fn only_a_menu_bar_carries_the_style() {
        let side = Control::new("SM", ControlType::SideMenu, 0, 0);
        assert!(side.get_prop("MenuBarStyle").is_none());
        assert!(!side.menu_bar_responsive());
    }
    use super::*;

    /// Operator, 2026-07-28: switching a form from Neumorphic Dark to Light
    /// left labels with the dark style's white foreground on the light surface
    /// — no contrast. The light applier remaps the dark default to black but
    /// leaves a developer-chosen colour alone.
    #[test]
    fn dark_to_light_style_switch_keeps_label_contrast() {
        let mut form = Form::new("F", "T", 400, 300);
        form.controls
            .push(Control::new("L1", ControlType::Label, 0, 0));
        form.controls
            .push(Control::new("L2", ControlType::Label, 0, 40));

        form.apply_glass_style_defaults(GlassStyle::NeumorphicDark);
        assert_eq!(
            form.find_control("L1")
                .unwrap()
                .get_prop("ForegroundColor")
                .unwrap()
                .as_str(),
            "#FFFFFFFF",
            "dark forces white on every control"
        );
        // The developer picks their own colour on L2 after the dark switch.
        form.find_control_mut("L2")
            .unwrap()
            .set_prop("ForegroundColor", PropValue::String("#7A1F1F".into()));

        form.apply_glass_style_defaults(GlassStyle::Neumorphic);
        assert_eq!(
            form.find_control("L1")
                .unwrap()
                .get_prop("ForegroundColor")
                .unwrap()
                .as_str(),
            "#000000",
            "the dark default remaps to black on the light surface"
        );
        assert_eq!(
            form.find_control("L2")
                .unwrap()
                .get_prop("ForegroundColor")
                .unwrap()
                .as_str(),
            "#7A1F1F",
            "a developer-chosen foreground survives the switch"
        );
    }

    #[test]
    fn rename_control_updates_all_references() {
        let mut form = Form::new("MAIN", "Main", 800, 600);
        let mut label = Control::new("Label-1", ControlType::Label, 0, 0);
        // A handler on the control that also references it in code.
        let mut ev = EventBinding::for_control("Label-1", "onClick");
        ev.code = "       PROCEDURE DIVISION.\n           MOVE 1 TO Label-1::Caption.".to_owned();
        label.events.push(ev);
        let mut child = Control::new("Inner", ControlType::TextBox, 5, 5);
        child.parent = Some("Label-1".into());
        let mut assoc = Control::new("Assoc", ControlType::Label, 0, 40);
        assoc.set_prop("LabelFor", PropValue::String("Label-1".into()));
        let other = Control::new("Other", ControlType::Button, 0, 80);
        form.controls = vec![label, child, assoc, other];

        // Reject a taken name and an invalid name; accept a fresh one.
        assert!(
            !form.rename_control("Label-1", "Other"),
            "taken name rejected"
        );
        assert!(
            !form.rename_control("Label-1", "1bad"),
            "invalid name rejected"
        );
        assert!(form.rename_control("Label-1", "NameLabel"));

        assert!(form.find_control("NameLabel").is_some());
        assert!(form.find_control("Label-1").is_none());
        // Child parent, LabelFor, event paragraph, and code ref all updated.
        assert_eq!(
            form.find_control("Inner").unwrap().parent.as_deref(),
            Some("NameLabel")
        );
        assert_eq!(
            form.find_control("Assoc")
                .unwrap()
                .get_prop("LabelFor")
                .unwrap()
                .as_str(),
            "NameLabel"
        );
        let lbl = form.find_control("NameLabel").unwrap();
        assert_eq!(lbl.events[0].paragraph, "NAMELABEL--ONCLICK");
        assert!(lbl.events[0].code.contains("NameLabel::Caption"));
        assert!(!lbl.events[0].code.contains("Label-1::"));
    }

    #[test]
    fn new_controls_do_not_expose_label_for_property() {
        for control_type in [
            ControlType::Label,
            ControlType::TextBox,
            ControlType::Button,
            ControlType::GroupBox,
            ControlType::Panel,
            ControlType::DataGrid,
            ControlType::BarChart,
        ] {
            let type_name = format!("{control_type:?}");
            let ctrl = Control::new("C", control_type, 0, 0);
            assert!(
                ctrl.get_prop("LabelFor").is_none(),
                "{type_name} should not expose LabelFor by default"
            );
        }
    }

    fn sample_fields() -> Vec<BindingField> {
        vec![
            BindingField::new("CUSTOMER-ID", BindingDataType::Integer).key(),
            BindingField::new("CUSTOMER-NAME", BindingDataType::Text).required(),
        ]
    }

    #[test]
    fn data_binding_model_covers_all_source_variants() {
        let fields = sample_fields();
        let sources = vec![
            BindingSourceDescriptor::IndexedFile {
                definition_path: "data/customers.cidx".into(),
                record_name: "CUSTOMER-REC".into(),
                fields: fields.clone(),
                key_field: Some("CUSTOMER-ID".into()),
                writable: true,
            },
            BindingSourceDescriptor::Sql {
                source_control_id: "SQL-1".into(),
                query_name: "CUSTOMERS".into(),
                result_set_name: "CUSTOMERS-RS".into(),
                fields: fields.clone(),
                key_fields: vec!["CUSTOMER-ID".into()],
                writable: true,
                query: String::new(),
                table_name: String::new(),
            },
            BindingSourceDescriptor::CobolTable {
                table_name: "CUSTOMER-TABLE".into(),
                occurs_item: "CUSTOMER-ROW".into(),
                fields: fields.clone(),
                key_fields: vec!["CUSTOMER-ID".into()],
                writable: true,
            },
            BindingSourceDescriptor::RestApi {
                source_control_id: "REST-1".into(),
                endpoint_name: "GET-CUSTOMERS".into(),
                response_data_item: "REST-RESPONSE".into(),
                fields: fields.clone(),
                update: None,
            },
            BindingSourceDescriptor::AgentAi {
                source_control_id: "AGENT-1".into(),
                output_name: "CUSTOMERS".into(),
                fields: fields.clone(),
                update: None,
            },
        ];

        let kinds: Vec<BindingSourceKind> =
            sources.iter().map(BindingSourceDescriptor::kind).collect();
        assert_eq!(
            kinds,
            vec![
                BindingSourceKind::IndexedFile,
                BindingSourceKind::Sql,
                BindingSourceKind::CobolTable,
                BindingSourceKind::RestApi,
                BindingSourceKind::AgentAi,
            ]
        );

        for source in sources {
            let binding = DataBindingDef::new(
                format!("{:?}", source.kind()),
                "Customers",
                source,
                BindingTargetDescriptor::DataGrid {
                    control_id: "GRID-1".into(),
                },
            );
            assert_eq!(binding.schema_version, DATA_BINDING_SCHEMA_VERSION);
            assert_eq!(binding.mode, BindingMode::ReadOnly);
            assert_eq!(binding.saved_source_metadata.fields.len(), 2);
            assert_eq!(
                binding.validation.validated_with_schema_version,
                DATA_BINDING_SCHEMA_VERSION
            );
        }
    }

    #[test]
    fn data_binding_model_covers_all_target_variants() {
        let source = BindingSourceDescriptor::CobolTable {
            table_name: "SALES-TABLE".into(),
            occurs_item: "SALES-ROW".into(),
            fields: sample_fields(),
            key_fields: vec!["CUSTOMER-ID".into()],
            writable: true,
        };
        let targets = vec![
            BindingTargetDescriptor::DataGrid {
                control_id: "GRID-1".into(),
            },
            BindingTargetDescriptor::Chart {
                control_id: "CHART-1".into(),
                chart_kind: BindingChartKind::Bar,
            },
            BindingTargetDescriptor::ComboBox {
                control_id: "COMBO-1".into(),
            },
            BindingTargetDescriptor::ListBox {
                control_id: "LIST-1".into(),
            },
            BindingTargetDescriptor::ControlArray {
                array_id: "CUSTOMER-ROWS".into(),
                member_control_ids: vec!["CUSTOMER-NAME".into(), "CUSTOMER-ID".into()],
            },
        ];

        let ids: Vec<String> = targets
            .into_iter()
            .map(|target| {
                DataBindingDef::new("BINDING-1", "Sales", source.clone(), target)
                    .target
                    .primary_control_id()
                    .to_string()
            })
            .collect();

        assert_eq!(
            ids,
            vec!["GRID-1", "CHART-1", "COMBO-1", "LIST-1", "CUSTOMER-ROWS"]
        );
    }

    #[test]
    fn data_binding_model_sorts_mappings_deterministically() {
        let source = BindingSourceDescriptor::IndexedFile {
            definition_path: "data/customers.cidx".into(),
            record_name: "CUSTOMER-REC".into(),
            fields: sample_fields(),
            key_field: Some("CUSTOMER-ID".into()),
            writable: true,
        };
        let binding = DataBindingDef::new(
            "CUSTOMER-BINDING",
            "Customers",
            source,
            BindingTargetDescriptor::DataGrid {
                control_id: "GRID-1".into(),
            },
        )
        .with_mappings(vec![
            FieldMapping::new(
                "CUSTOMER-NAME",
                BindingTargetPath::GridColumn {
                    control_id: "GRID-1".into(),
                    column_id: "NAME".into(),
                },
            ),
            FieldMapping::new(
                "CUSTOMER-ID",
                BindingTargetPath::GridColumn {
                    control_id: "GRID-1".into(),
                    column_id: "ID".into(),
                },
            ),
        ]);

        let sorted: Vec<&str> = binding
            .sorted_mapping_refs()
            .iter()
            .map(|mapping| mapping.source_field.as_str())
            .collect();
        assert_eq!(sorted, vec!["CUSTOMER-ID", "CUSTOMER-NAME"]);

        let mut form = Form::new("MAIN-FORM", "Main", 800, 600);
        form.data_bindings.push(binding);
        assert_eq!(form.data_bindings.len(), 1);
    }

    #[test]
    fn data_binding_targets_accept_only_approved_control_types() {
        assert_eq!(
            ControlType::DataGrid.approved_binding_target_kind(),
            Some(ApprovedBindingTargetKind::DataGrid)
        );
        assert_eq!(
            ControlType::ComboBox.approved_binding_target_kind(),
            Some(ApprovedBindingTargetKind::ComboBox)
        );
        assert_eq!(
            ControlType::ListBox.approved_binding_target_kind(),
            Some(ApprovedBindingTargetKind::ListBox)
        );

        for (control_type, chart_kind) in [
            (ControlType::BarChart, BindingChartKind::Bar),
            (ControlType::LineChart, BindingChartKind::Line),
            (ControlType::PieChart, BindingChartKind::Pie),
            (ControlType::AreaChart, BindingChartKind::Area),
            (ControlType::ScatterChart, BindingChartKind::Scatter),
            (ControlType::DonutChart, BindingChartKind::Donut),
            (ControlType::RadarChart, BindingChartKind::Radar),
        ] {
            assert_eq!(
                control_type.approved_binding_target_kind(),
                Some(ApprovedBindingTargetKind::Chart(chart_kind))
            );
        }

        for control_type in [
            ControlType::TextBox,
            ControlType::Label,
            ControlType::Button,
            ControlType::Slider,
            ControlType::Panel,
            ControlType::RestClient,
            ControlType::AgentObject,
            ControlType::SqlDatabase,
        ] {
            assert_eq!(control_type.approved_binding_target_kind(), None);
        }
    }

    #[test]
    fn data_binding_targets_accept_explicit_arrays() {
        let mut group = Control::new("CUSTOMER-ROWS", ControlType::GroupBox, 0, 0);
        assert_eq!(group.approved_binding_target_kind(), None);

        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        assert_eq!(
            group.approved_binding_target_kind(),
            Some(ApprovedBindingTargetKind::ControlArray)
        );
        assert_eq!(
            group.explicit_control_array_id().as_deref(),
            Some("CUSTOMER-ROWS")
        );

        group.set_prop("ArrayName", PropValue::String("CUSTOMERS".into()));
        assert_eq!(
            group.explicit_control_array_id().as_deref(),
            Some("CUSTOMERS")
        );
        assert_eq!(
            group.binding_target_descriptor(),
            Some(BindingTargetDescriptor::ControlArray {
                array_id: "CUSTOMERS".into(),
                member_control_ids: Vec::new(),
            })
        );
    }

    #[test]
    fn data_binding_targets_resolve_array_member_context_without_scalar_target() {
        let mut form = Form::new("MAIN-FORM", "Main", 800, 600);
        let mut group = Control::new("CUSTOMER-ROWS", ControlType::GroupBox, 0, 0);
        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        group.set_prop("ArrayName", PropValue::String("CUSTOMERS".into()));

        let mut text = Control::new("CUSTOMER-NAME", ControlType::TextBox, 10, 10);
        text.parent = Some("CUSTOMER-ROWS".into());
        let mut combo = Control::new("CUSTOMER-STATUS", ControlType::ComboBox, 10, 40);
        combo.parent = Some("CUSTOMER-ROWS".into());

        form.add_control(group);
        form.add_control(combo);
        form.add_control(text);

        assert_eq!(
            form.binding_target_descriptor_for_control("CUSTOMER-ROWS"),
            Some(BindingTargetDescriptor::ControlArray {
                array_id: "CUSTOMERS".into(),
                member_control_ids: vec!["CUSTOMER-NAME".into(), "CUSTOMER-STATUS".into()],
            })
        );
        assert_eq!(
            form.array_binding_context_for_member("customer-name"),
            Some(("CUSTOMERS".into(), "CUSTOMER-NAME".into()))
        );
        assert_eq!(
            form.find_control("CUSTOMER-NAME")
                .unwrap()
                .approved_binding_target_kind(),
            None
        );
    }

    #[test]
    fn property_names_for_reflects_control_model() {
        // Type-specific properties are surfaced, not just the universal ones.
        let lb = property_names_for("ListBox");
        assert!(lb.contains(&"Items".to_string()));
        assert!(lb.contains(&"SelectedIndex".to_string()));
        assert!(lb.contains(&"Visible".to_string())); // universal

        assert!(property_names_for("Timer").contains(&"Interval".to_string()));
        assert!(property_names_for("ProgressBar").contains(&"BarColor".to_string()));
        assert!(property_names_for("TreeView").contains(&"ShowLines".to_string()));
        assert!(property_names_for("TextBox").contains(&"InnerPadding".to_string()));
        // sorted + non-empty for every named type
        for t in [
            "Button",
            "BarChart",
            "DateTimePicker",
            "NumericUpDown",
            "Shape",
        ] {
            let p = property_names_for(t);
            assert!(!p.is_empty(), "{t} has no properties");
            assert!(p.windows(2).all(|w| w[0] <= w[1]), "{t} not sorted");
        }
    }

    /// An async answer is a property a handler READS and nothing SETS, so it is
    /// absent from `Control::new` — and a save-time gate built only from that
    /// seed map rejected `Maps-1::ResponseBody`, which is the sole way to read
    /// what `Directions` returned (operator, 2026-08-21).
    #[test]
    fn the_runtime_delivers_properties_the_designer_never_seeds() {
        for t in ["Maps", "RestClient", "WebSearch"] {
            let runtime = runtime_property_names_for(t);
            assert!(
                runtime.contains(&"ResponseBody"),
                "{t} must expose ResponseBody at run time"
            );
            assert!(runtime.contains(&"LastError"), "{t} must expose LastError");
            // And they really are absent from the design-time list, which is
            // the whole reason this function exists.
            let design = property_names_for(t);
            assert!(
                !design.iter().any(|p| p == "ResponseBody"),
                "{t} unexpectedly seeds ResponseBody — collapse the two lists"
            );
        }
        // The map's interaction state, read by the click/hover handlers.
        for name in [
            "SelectedMarkerId",
            "SelectedRegionId",
            "HoveredMarkerId",
            "HoveredRegionId",
        ] {
            assert!(
                runtime_property_names_for("Maps").contains(&name),
                "Maps must expose {name} at run time"
            );
        }
        // A control with no async surface gains nothing.
        assert!(runtime_property_names_for("Button").is_empty());
        assert!(runtime_property_names_for("Label").is_empty());
    }

    /// `draw_control` falls back to `"Single"`/1px when a control carries no
    /// `BorderStyle`, and CheckBox is not in the frameless skip-list — so with
    /// no border keys of its own every checkbox was boxed in a grey rectangle
    /// the developer could not reach (operator, 2026-08-01). The keys must
    /// exist, and default to `None` so the fallback box is gone.
    /// A ListBox may not be dragged below one line of its own text — a list
    /// that cannot show a single item is a sliver, not a control — and the
    /// floor follows its `FontSize`, so raising the font raises the floor.
    #[test]
    fn a_listbox_cannot_be_dragged_below_one_line() {
        let mut lb = Control::new("ListBox-1", ControlType::ListBox, 0, 0);
        let (w14, h14) = min_control_size(&lb);
        assert!(w14 >= 24, "a list needs room for its text and a scrollbar");
        assert!(
            h14 as f32 >= text_line_height(&lb) + LIST_ROW_PAD * 2.0 + LIST_FRAME_PAD * 2.0 - 1.0,
            "the floor must hold one row: {h14}px"
        );

        lb.set_prop("FontSize", PropValue::Int(28));
        let (_, h28) = min_control_size(&lb);
        assert!(
            h28 > h14,
            "a bigger font needs a taller floor: {h14}px at 14pt, {h28}px at 28pt"
        );

        // Everything else keeps the universal 8x8.
        let button = Control::new("Button-1", ControlType::Button, 0, 0);
        assert_eq!(min_control_size(&button), (8, 8));

        println!(
            "\n  minimum sizes — a ListBox floors at {h14}px tall at 14pt and {h28}px at 28pt; \
             other controls stay at 8x8\n"
        );
    }

    #[test]
    fn checkbox_and_radio_button_expose_border_properties() {
        for t in ["CheckBox", "RadioButton"] {
            let names = property_names_for(t);
            for key in ["BorderStyle", "BorderColor", "BorderWidth"] {
                assert!(names.contains(&key.to_string()), "{t} is missing {key}");
            }
            let ctrl = Control::new("_", ControlType::from_str(t), 0, 0);
            assert_eq!(
                ctrl.get_prop("BorderStyle").unwrap().as_str(),
                "None",
                "{t} must not draw a frame by default"
            );
            // The check glyph keeps its own, separate colour.
            assert_eq!(ctrl.get_prop("CheckColor").unwrap().as_str(), "#0078D7");

            // …and the BOX is a surface of its own, with its own four. The
            // frame's `BorderStyle` above rims the whole control; these rim the
            // tick square. One `BackgroundColor` used to answer for both
            // surfaces and was visible on neither (operator, 2026-08-22).
            for key in [
                "CheckBoxColor",
                "CheckBoxBorderStyle",
                "CheckBoxBorderColor",
                "CheckBoxBorderWidth",
            ] {
                assert!(names.contains(&key.to_string()), "{t} is missing {key}");
            }
            assert_eq!(
                ctrl.get_prop("CheckBoxColor").unwrap().as_str(),
                "",
                "{t}: the box starts unnamed, so the theme keeps painting it"
            );
            assert_eq!(
                ctrl.get_prop("CheckBoxBorderStyle").unwrap().as_str(),
                "None",
                "{t}: the box keeps the theme's own rim until asked otherwise"
            );
        }
    }

    /// Switching theme applies the target's defaults to the form and every
    /// control, and leaves **nothing** behind from the theme being left
    /// (operator rule, 2026-08-21).
    ///
    /// Before this, only the Neumorphic styles wrote anything and nothing ever
    /// un-wrote it: switching Neumorphic → Classic kept the neumorphic surface,
    /// black ink, 15 px corners and the whole shadow set, so a form that had
    /// visibly changed theme had not actually changed.
    #[test]
    fn switching_theme_leaves_no_property_behind() {
        let mut form = Form::new("F", "F", 640, 480);
        form.controls
            .push(Control::new("BTN", ControlType::Button, 10, 10));
        let fresh = Control::new("BTN", ControlType::Button, 10, 10);

        form.apply_glass_style_defaults(GlassStyle::Neumorphic);
        let stamped = &form.controls[0];
        assert_eq!(
            stamped.get_prop("BackgroundColor").unwrap().as_str(),
            NEUMORPHIC_SURFACE_COLOR,
            "the switch must actually apply the style"
        );
        assert_eq!(
            stamped.get_prop("CornerRadius").unwrap().as_i64(),
            NEUMORPHIC_CORNER_RADIUS
        );

        // …and switching away puts every one of them back as new.
        form.apply_glass_style_defaults(GlassStyle::Classic);
        let after = &form.controls[0];
        for key in THEME_OWNED_PROPS {
            let expected = fresh.get_prop(key).cloned();
            let actual = after.get_prop(key).cloned();
            assert_eq!(
                actual.as_ref().map(|v| v.as_str().to_owned()),
                expected.as_ref().map(|v| v.as_str().to_owned()),
                "`{key}` was left behind by the outgoing style"
            );
        }
        // The form's own appearance too — it is fields, not properties, so it
        // needs its own reset and used to keep the old gradient.
        form.apply_glass_style_defaults(GlassStyle::NeumorphicDark);
        assert!(form.background_gradient_enabled);
        form.apply_glass_style_defaults(GlassStyle::Classic);
        let new_form = Form::new("F", "F", 640, 480);
        assert_eq!(
            form.background_gradient_enabled,
            new_form.background_gradient_enabled
        );
        assert_eq!(form.background_color, new_form.background_color);
    }

    /// Two operator rules that look opposed, holding at once.
    ///
    /// 2026-07-28: *"a developer-chosen foreground survives the switch"*.
    /// 2026-08-21: *"no property is left behind"*. Both are true because they
    /// speak about different values: the second is about the previous THEME's
    /// marks, the first about the developer's. A switch clears the one and
    /// keeps the other, and this pins the line between them — a reset written
    /// as "wipe everything" passes the newer rule and destroys the older one,
    /// which is exactly what the first cut of it did.
    #[test]
    fn a_switch_clears_the_old_themes_marks_and_keeps_the_developers() {
        let mut form = Form::new("F", "T", 400, 300);
        form.controls
            .push(Control::new("STAMPED", ControlType::Label, 0, 0));
        form.controls
            .push(Control::new("CHOSEN", ControlType::Label, 0, 40));
        form.apply_glass_style_defaults(GlassStyle::Neumorphic);

        // One control keeps what the style stamped; on the other the developer
        // picks colours of their own afterwards.
        let chosen = form.find_control_mut("CHOSEN").unwrap();
        chosen.set_prop("BackgroundColor", PropValue::String("#204060".into()));
        chosen.set_prop("CornerRadius", PropValue::Int(3));
        chosen.set_prop("ShadowDistance", PropValue::Int(22));

        form.apply_glass_style_defaults(GlassStyle::Classic);

        let fresh = Control::new("X", ControlType::Label, 0, 0);
        let stamped = form.find_control("STAMPED").unwrap();
        // Compared as `Option`, because "as new" includes being ABSENT: a
        // fresh Label carries no CornerRadius at all, so the style's 15 px is
        // removed rather than blanked to some other number.
        let as_text = |c: &Control, k: &str| c.get_prop(k).map(|v| v.as_str().to_owned());
        for key in THEME_OWNED_PROPS {
            assert_eq!(
                as_text(stamped, key),
                as_text(&fresh, key),
                "`{key}`: the style's own mark must go"
            );
        }

        let chosen = form.find_control("CHOSEN").unwrap();
        assert_eq!(
            chosen.get_prop("BackgroundColor").unwrap().as_str(),
            "#204060",
            "a colour the developer picked is not the old theme's residue"
        );
        assert_eq!(chosen.get_prop("CornerRadius").unwrap().as_i64(), 3);
        assert_eq!(chosen.get_prop("ShadowDistance").unwrap().as_i64(), 22);
    }

    /// Appearance is the theme's; content and behaviour are the developer's.
    /// A theme switch that ate a caption, a tab order or an event binding
    /// would be destroying work, not restyling it.
    #[test]
    fn switching_theme_never_touches_content_or_behaviour() {
        let mut form = Form::new("F", "F", 640, 480);
        let mut btn = Control::new("BTN", ControlType::Button, 10, 10);
        btn.set_prop("Caption", PropValue::String("Save invoice".into()));
        btn.set_prop("Tooltip", PropValue::String("Writes the record".into()));
        btn.tab_order = 7;
        btn.enabled = false;
        btn.ensure_event("onClick").code = "           CONTINUE.".to_owned();
        let mut box_ = Control::new("TXT", ControlType::TextBox, 10, 60);
        box_.set_prop("Text", PropValue::String("ACME Ltd".into()));
        box_.set_prop("MaximumLength", PropValue::Int(40));
        box_.set_prop("PasswordCharacter", PropValue::String("*".into()));
        form.controls.push(btn);
        form.controls.push(box_);

        for style in [
            GlassStyle::Neumorphic,
            GlassStyle::NeumorphicDark,
            GlassStyle::Classic,
        ] {
            form.apply_glass_style_defaults(style);
            let btn = &form.controls[0];
            assert_eq!(btn.get_prop("Caption").unwrap().as_str(), "Save invoice");
            assert_eq!(btn.get_prop("Tooltip").unwrap().as_str(), "Writes the record");
            assert_eq!(btn.tab_order, 7, "{style:?} moved the tab order");
            assert!(!btn.enabled, "{style:?} re-enabled the control");
            assert_eq!(btn.rect.x, 10, "{style:?} moved the control");
            assert_eq!(btn.events.len(), 1, "{style:?} lost the handler");
            assert!(btn.events[0].code.contains("CONTINUE"));
            let box_ = &form.controls[1];
            assert_eq!(box_.get_prop("Text").unwrap().as_str(), "ACME Ltd");
            assert_eq!(box_.get_prop("MaximumLength").unwrap().as_i64(), 40);
            assert_eq!(box_.get_prop("PasswordCharacter").unwrap().as_str(), "*");
        }
    }

    /// The Theme dropdown goes through the same rule: a pack stamps nothing at
    /// design time, so the defaults for the target are the base ones plus the
    /// glass style in force — and the outgoing theme's residue is cleared.
    #[test]
    fn changing_the_theme_reapplies_defaults_and_records_the_choice() {
        let mut form = Form::new("F", "F", 640, 480);
        form.controls
            .push(Control::new("BTN", ControlType::Button, 10, 10));
        form.apply_glass_style_defaults(GlassStyle::Neumorphic);

        form.apply_theme_defaults(Some("elegance".to_owned()));
        assert_eq!(form.theme.as_deref(), Some("elegance"));
        // The glass style survives a theme change — it is a separate setting —
        // so its defaults are re-applied, not dropped.
        assert_eq!(form.glass_style, GlassStyle::Neumorphic);
        assert_eq!(
            form.controls[0].get_prop("BackgroundColor").unwrap().as_str(),
            NEUMORPHIC_SURFACE_COLOR
        );
        // An empty id means "no per-form override", not a theme called "".
        form.apply_theme_defaults(Some("   ".to_owned()));
        assert_eq!(form.theme, None);
    }

    #[test]
    fn new_controls_use_neumorphic_shadow_baseline_defaults() {
        let c = Control::new("AnyControl", ControlType::Button, 0, 0);
        assert_eq!(c.get_prop("FontSize").unwrap().as_i64(), 14);
        assert!(!c.get_prop("ShadowEnabled").unwrap().as_bool());
        assert_eq!(c.get_prop("ShadowOpacity").unwrap().as_i64(), 6);
        assert_eq!(c.get_prop("ShadowColor").unwrap().as_str(), "#000000");
        assert_eq!(c.get_prop("ShadowDirection").unwrap().as_str(), "SouthEast");
        assert_eq!(c.get_prop("ShadowDistance").unwrap().as_i64(), 7);
        assert!(c.get_prop("ShadowBlur").unwrap().as_bool());
        assert_eq!(c.get_prop("ShadowBlurStrength").unwrap().as_i64(), 8);
    }

    #[test]
    fn data_input_controls_default_to_black_foreground() {
        for t in [
            ControlType::TextBox,
            ControlType::CheckBox,
            ControlType::RadioButton,
            ControlType::ListBox,
            ControlType::ComboBox,
            ControlType::DataGrid,
            ControlType::DateTimePicker,
            ControlType::NumericUpDown,
            ControlType::TreeView,
            ControlType::Slider,
            ControlType::Knob,
            ControlType::Switch,
        ] {
            let c = Control::new("Input", t, 0, 0);
            assert_eq!(c.get_prop("ForegroundColor").unwrap().as_str(), "#000000");
        }
    }

    #[test]
    fn applying_neumorphic_defaults_updates_form_and_controls() {
        let mut form = Form::new("MAIN", "Main", 320, 200);
        form.controls
            .push(Control::new("Button-1", ControlType::Button, 10, 10));
        let mut text = Control::new("TextBox-1", ControlType::TextBox, 10, 50);
        text.set_prop("ForegroundColor", PropValue::String("#FFFFFF".into()));
        form.controls.push(text);
        form.controls.push(Control::new(
            "TabControl-1",
            ControlType::TabControl,
            10,
            90,
        ));
        form.apply_neumorphic_defaults();

        assert_eq!(form.glass_style, GlassStyle::Neumorphic);
        assert_eq!(form.background_color, NEUMORPHIC_FORM_BACKGROUND);
        for c in &form.controls {
            assert_eq!(
                c.get_prop("BackgroundColor").unwrap().as_str(),
                NEUMORPHIC_SURFACE_COLOR
            );
            assert_eq!(c.get_prop("ForegroundColor").unwrap().as_str(), "#000000");
            // Named, not literal: the operator moved this from 15 to 10 on
            // 2026-09-02, and a second literal is a second place to forget.
            assert_eq!(
                c.get_prop("CornerRadius").unwrap().as_i64(),
                NEUMORPHIC_CORNER_RADIUS
            );
            assert_eq!(c.get_prop("BorderStyle").unwrap().as_str(), "None");
            assert!(c.get_prop("ShadowEnabled").unwrap().as_bool());
            assert_eq!(c.get_prop("ShadowOpacity").unwrap().as_i64(), 6);
            assert_eq!(c.get_prop("ShadowDistance").unwrap().as_i64(), 7);
            assert_eq!(c.get_prop("ShadowDirection").unwrap().as_str(), "SouthEast");
            assert!(c.get_prop("ShadowBlur").unwrap().as_bool());
            assert_eq!(c.get_prop("ShadowBlurStrength").unwrap().as_i64(), 8);
        }
    }

    /// The seeded values are ordinary property values the developer can edit
    /// afterwards, not painting constants — the form takes a solid background
    /// A theme switch must never take a property AWAY.
    ///
    /// Removing it takes the row out of the inspector, so the developer loses
    /// the ability to set that property at all — because of a theme switch they
    /// made for an unrelated reason (operator ruling, 2026-09-03).
    #[test]
    fn a_theme_switch_never_removes_a_property() {
        let mut c = Control::new("C", ControlType::Label, 0, 0);
        // A key with no seed on this control type, written by a style.
        c.set_prop("ShadowColor", PropValue::String("#123456".into()));
        let before: Vec<String> = c.properties.keys().cloned().collect();

        c.apply_neumorphic_defaults();
        c.reset_theme_owned_props();

        for key in &before {
            assert!(
                c.get_prop(key).is_some(),
                "{key} was removed by a theme switch"
            );
        }
        // And a seeded key comes back to its seed rather than lingering.
        assert_eq!(c.get_prop("CornerRadius").unwrap().as_i64(), 0);
    }

    /// Every control seeds `CornerRadius`, which is what
    /// `paint::themed_corner_radius` already claims — and a Label was the
    /// exception that made the claim false and the inspector row vanish at
    /// every theme switch.
    #[test]
    fn every_control_seeds_a_corner_radius() {
        for kind in [
            ControlType::Label,
            ControlType::Button,
            ControlType::TextBox,
            ControlType::CheckBox,
            ControlType::RadioButton,
            ControlType::Panel,
            ControlType::ProgressBar,
        ] {
            let c = Control::new("C", kind.clone(), 0, 0);
            assert!(
                c.get_prop("CornerRadius").is_some(),
                "{kind:?} must seed CornerRadius, or the inspector hides the row"
            );
        }
        // The documented defaults, unchanged.
        let l = Control::new("L", ControlType::Label, 0, 0);
        assert_eq!(l.get_prop("CornerRadius").unwrap().as_i64(), 0);
        let b = Control::new("B", ControlType::Button, 0, 0);
        assert_eq!(b.get_prop("CornerRadius").unwrap().as_i64(), 3);
    }

    /// And it SURVIVES a theme switch, which is the path that lost it.
    #[test]
    fn a_theme_switch_leaves_the_label_its_corner_radius() {
        let mut l = Control::new("L", ControlType::Label, 0, 0);
        l.apply_neumorphic_defaults();
        assert_eq!(l.get_prop("CornerRadius").unwrap().as_i64(), NEUMORPHIC_CORNER_RADIUS);
        l.reset_theme_owned_props();
        assert!(
            l.get_prop("CornerRadius").is_some(),
            "the reset must restore the seed, not remove the property"
        );
        assert_eq!(l.get_prop("CornerRadius").unwrap().as_i64(), 0);
    }

    /// The four rules the operator laid down (2026-09-02), and the Label
    /// exception to three of them — held by **both** neumorphic registers.
    ///
    /// Parameterised rather than duplicated: the rules are the same, only the
    /// surface and the ink differ, and two copies is how one register quietly
    /// drifts from the other.
    #[test]
    fn both_neumorphic_registers_seed_the_operators_four_defaults() {
        for (style, surface, ink) in [
            (GlassStyle::Neumorphic, NEUMORPHIC_SURFACE_COLOR, "#000000"),
            (
                GlassStyle::NeumorphicDark,
                NEUMORPHIC_DARK_SURFACE_COLOR,
                "#FFFFFFFF",
            ),
        ] {
            let mut form = Form::new("F", "Four defaults", 400, 300);
            for (i, kind) in [
                ControlType::Button,
                ControlType::TextBox,
                ControlType::GroupBox,
                ControlType::DateTimePicker,
                ControlType::Label,
            ]
            .into_iter()
            .enumerate()
            {
                form.controls
                    .push(Control::new(format!("C{i}"), kind, 10, 10 + i as i32 * 30));
            }
            form.apply_glass_style_defaults(style);

            for c in &form.controls {
                let is_label = matches!(c.control_type, ControlType::Label);
                let what = format!("{style:?}/{:?}", c.control_type);

                // 1 — corner radius 10, every control.
                assert_eq!(
                    c.get_prop("CornerRadius").map(|v| v.as_i64()),
                    Some(NEUMORPHIC_CORNER_RADIUS),
                    "{what} corner radius"
                );
                // 3 — no border, every control.
                assert_eq!(
                    c.get_prop("BorderStyle").map(|v| v.as_str().to_owned()),
                    Some("None".to_owned()),
                    "{what} border style"
                );
                // 2 — shadow on, except a Label.
                assert_eq!(
                    c.get_prop("ShadowEnabled").map(|v| v.as_bool()),
                    Some(!is_label),
                    "{what} shadow"
                );
                // 4 — a Label is transparent with a high-contrast ink;
                // everything else takes the register's own surface.
                let bg = c.get_prop("BackgroundColor").map(|v| v.as_str().to_owned());
                if is_label {
                    assert_eq!(bg, Some(TRANSPARENT_COLOR.to_owned()), "{what} background");
                    assert_eq!(
                        c.get_prop("ForegroundColor").map(|v| v.as_str().to_owned()),
                        Some(ink.to_owned()),
                        "{what} ink must be a real value, not the #FFFFFF sentinel"
                    );
                    assert_eq!(
                        c.get_prop("BackgroundGradientEnabled").map(|v| v.as_bool()),
                        Some(false),
                        "{what}: a transparent label must not also paint a gradient"
                    );
                } else {
                    assert_eq!(bg, Some(surface.to_owned()), "{what} background");
                }
            }
        }
    }

    /// `border_style_default` is the table the load-time backfill seeds from,
    /// and it must say exactly what `Control::new` gives a fresh control of the
    /// same type — otherwise a form coming off disk renders differently from
    /// the identical form built on the canvas.
    ///
    /// This is the guard for 1.63.39: the backfill seeded a flat `"Single"`,
    /// so every saved Switch (and Label, CheckBox, PictureBox, …) whose own
    /// default is `"None"` came back from disk carrying a border nobody asked
    /// for. Walking `ControlType::ALL` means a new control type cannot be
    /// added on one side of that boundary only.
    #[test]
    fn every_control_types_seeded_border_style_matches() {
        for ct in ControlType::ALL {
            if ct.is_non_visual() || matches!(ct, ControlType::Line) {
                continue; // No face to border — deliberately seeds neither.
            }
            let fresh = Control::new("C", ct.clone(), 0, 0);
            assert_eq!(
                fresh.get_prop("BorderStyle").map(|v| v.as_str().to_owned()),
                Some(border_style_default(ct).to_owned()),
                "{ct:?}: Control::new and border_style_default disagree"
            );
        }
    }

    /// The same thing said from the backfill's side: seeding an EMPTY property
    /// bag — what a control saved before `BorderStyle` existed looks like —
    /// leaves a Switch frameless and a Panel bordered.
    #[test]
    fn the_backfill_seeds_a_switch_no_border_and_a_panel_one() {
        let mut switch_props = IndexMap::new();
        seed_theme_owned_appearance(&ControlType::Switch, &mut switch_props);
        assert_eq!(
            switch_props.get("BorderStyle").map(|v| v.as_str().to_owned()),
            Some("None".to_owned()),
            "a switch backfilled with a border grows a white rim around its pill"
        );

        let mut panel_props = IndexMap::new();
        seed_theme_owned_appearance(&ControlType::Panel, &mut panel_props);
        assert_eq!(
            panel_props.get("BorderStyle").map(|v| v.as_str().to_owned()),
            Some("Single".to_owned()),
            "a panel's own default is a border, and must stay one"
        );
    }

    /// The Label ink each register seeds must actually be legible on the form
    /// ground that register paints. Asserting the hex alone would pass on a
    /// value that is simply the wrong pole for the surface.
    #[cfg(feature = "render")]
    #[test]
    fn each_registers_label_ink_is_legible_on_its_own_form_ground() {
        for (style, form_bg, ink) in [
            (GlassStyle::Neumorphic, NEUMORPHIC_FORM_BACKGROUND, "#000000"),
            (
                GlassStyle::NeumorphicDark,
                NEUMORPHIC_DARK_FORM_BACKGROUND,
                "#FFFFFFFF",
            ),
        ] {
            let mut form = Form::new("F", "T", 320, 200);
            form.controls
                .push(Control::new("L", ControlType::Label, 10, 10));
            form.apply_glass_style_defaults(style);

            assert_eq!(form.background_color, form_bg);
            let ground = crate::paint::parse_color(form_bg);
            let seeded = crate::paint::parse_color(ink);
            let ratio = crate::paint::contrast_ratio(seeded, ground);
            assert!(
                ratio >= 4.5,
                "{style:?}: label ink {ink} on form ground {form_bg} is {ratio:.2}:1"
            );
        }
    }

    /// A transparent Label must read downstream as "no face of its own", which
    /// is the property the whole high-contrast story rests on: it is what makes
    /// the ink resolve against the FORM's backdrop rather than against a card
    /// the Label is no longer painting.
    #[cfg(feature = "render")]
    #[test]
    fn a_neumorphic_label_background_is_seen_as_absent_downstream() {
        let mut label = Control::new("L", ControlType::Label, 0, 0);
        label.apply_neumorphic_defaults();
        assert!(
            crate::paint::user_background_color(&label).is_none(),
            "zero alpha must read as no background, or the label inks against a \
             card it does not paint"
        );
        let mut button = Control::new("B", ControlType::Button, 0, 0);
        button.apply_neumorphic_defaults();
        assert!(
            crate::paint::user_background_color(&button).is_none(),
            "the register's own surface is a default, not a developer choice"
        );
    }

    /// and every control takes a South gradient, mirroring Neumorphic Dark.
    #[test]
    fn neumorphic_light_seeds_the_form_colour_and_a_south_control_gradient() {
        let mut form = Form::new("F".to_string(), "F".to_string(), 400, 300);
        form.controls
            .push(Control::new("Button-1", ControlType::Button, 10, 10));
        form.apply_neumorphic_defaults();

        // Form colours are stored without the leading '#'.
        assert_eq!(form.background_color, "EAEBEFFF");
        // The form itself takes a solid colour, not a gradient.
        assert!(!form.background_gradient_enabled);

        for c in &form.controls {
            assert!(
                c.get_prop("BackgroundGradientEnabled").unwrap().as_bool(),
                "a neumorphic-light control is seeded with its gradient on"
            );
            assert_eq!(
                c.get_prop("BackgroundGradientStartColor").unwrap().as_str(),
                "#F8F8F8FF"
            );
            assert_eq!(
                c.get_prop("BackgroundGradientEndColor").unwrap().as_str(),
                "#DFE0E1FF"
            );
            assert_eq!(
                c.get_prop("BackgroundGradientDirection").unwrap().as_str(),
                "South"
            );
        }
    }

    /// Seeding must go through the same per-style entry point the designer
    /// calls on a toolbox drop, or a dropped control is styled by one path and
    /// a generated one by another.
    #[test]
    fn a_control_seeded_through_the_style_entry_point_gets_the_gradient() {
        let mut c = Control::new("Button-1", ControlType::Button, 0, 0);
        c.apply_glass_style_defaults(GlassStyle::Neumorphic);
        assert!(c.get_prop("BackgroundGradientEnabled").unwrap().as_bool());
        assert_eq!(
            c.get_prop("BackgroundGradientStartColor").unwrap().as_str(),
            NEUMORPHIC_GRADIENT_START
        );

        // The dark variant keeps its own, different gradient.
        let mut d = Control::new("Button-2", ControlType::Button, 0, 0);
        d.apply_glass_style_defaults(GlassStyle::NeumorphicDark);
        assert_eq!(
            d.get_prop("BackgroundGradientStartColor").unwrap().as_str(),
            NEUMORPHIC_DARK_GRADIENT_START
        );

        // Classic seeds nothing — it is not a neumorphic style.
        let mut plain = Control::new("Button-3", ControlType::Button, 0, 0);
        plain.apply_glass_style_defaults(GlassStyle::Classic);
        assert!(!plain.get_prop("BackgroundGradientEnabled").unwrap().as_bool());
    }

    #[test]
    fn charts_have_hide_background_defaulting_off() {
        // Every chart type exposes a HideBackground bool defaulting to false.
        for t in [
            ControlType::BarChart,
            ControlType::LineChart,
            ControlType::PieChart,
            ControlType::AreaChart,
            ControlType::ScatterChart,
            ControlType::DonutChart,
            ControlType::RadarChart,
        ] {
            let c = Control::new("C1", t, 0, 0);
            let v = c
                .get_prop("HideBackground")
                .expect("chart missing HideBackground");
            assert!(!v.as_bool(), "HideBackground must default to false");
        }
        // Non-chart controls do not gain the property.
        assert!(Control::new("B", ControlType::Button, 0, 0)
            .get_prop("HideBackground")
            .is_none());
    }

    #[test]
    fn charts_have_monochrome_props_defaulting_off() {
        // Spec 013: every chart exposes Monochrome (off) + a MonochromeColor.
        for t in [
            ControlType::BarChart,
            ControlType::LineChart,
            ControlType::PieChart,
            ControlType::AreaChart,
            ControlType::ScatterChart,
            ControlType::DonutChart,
            ControlType::RadarChart,
        ] {
            let c = Control::new("C1", t, 0, 0);
            assert!(!c
                .get_prop("Monochrome")
                .expect("missing Monochrome")
                .as_bool());
            let col = c
                .get_prop("MonochromeColor")
                .expect("missing MonochromeColor");
            assert!(
                col.as_str().starts_with('#'),
                "MonochromeColor should be a hex colour"
            );
            // Grid visibility is the existing ShowGridLines (not a new ShowGrid prop).
            assert!(c.get_prop("ShowGridLines").is_some());
            assert!(
                c.get_prop("ShowGrid").is_none(),
                "no duplicate ShowGrid prop"
            );
        }
        assert!(Control::new("B", ControlType::Button, 0, 0)
            .get_prop("Monochrome")
            .is_none());
    }

    /// The RadarChart takes the multi-series data model of the Bar, Line and
    /// Area charts and the shared chart appearance, adds the radar's own
    /// scale and grid, and carries nothing that belongs to an X/Y chart.
    #[test]
    fn a_radar_chart_is_a_multi_series_chart_without_xy_axes() {
        let c = Control::new("R", ControlType::RadarChart, 0, 0);
        assert_eq!((c.rect.w, c.rect.h), (280, 260), "dropped at 280x260");
        assert_eq!(ControlType::from_str("RadarChart"), ControlType::RadarChart);
        assert_eq!(ControlType::RadarChart.as_str(), "RadarChart");
        assert!(ControlType::ALL.contains(&ControlType::RadarChart));
        assert_eq!(ControlType::RadarChart.primary_event(), "onDataChanged");
        assert!(ControlType::RadarChart.supported_events().contains(&"onDataChanged"));
        assert_eq!(c.approved_binding_target_kind(), Some(ApprovedBindingTargetKind::Chart(BindingChartKind::Radar)));

        let ints = [("GridLevels", 5), ("FillOpacity", 35), ("PointRadius", 3), ("MinValue", 0), ("MaxValue", 0)];
        for (key, want) in ints {
            assert_eq!(c.get_prop(key).unwrap_or_else(|| panic!("{key} not seeded")).as_i64(), want, "{key}");
        }
        assert!(c.get_prop("ShowPoints").unwrap().as_bool());
        assert!(!c.get_prop("ShowAxisValues").unwrap().as_bool());
        for key in [
            "Title", "TitleFontSize", "TitleColor", "ShowLegend", "ShowGridLines", "ShowTooltips", "AnimateOnLoad",
            "AnimateValues", "AnimationDuration", "HideBackground", "Monochrome", "MonochromeColor",
            "MonochromeGradient", "SeriesColors", "DataSource", "DataCount", "LabelField", "ValueFields",
            "SeriesLabels", "BorderStyle", "BorderWidth", "BorderColor", "BorderGradientEnabled", "BorderBlur",
            "BorderTransparency", "CornerRadius", "Transparency",
        ] {
            assert!(c.get_prop(key).is_some(), "a radar shares {key} with the other charts");
        }
        for key in ["ShowXAxis", "ShowYAxis", "XAxisLabel", "YAxisLabel", "Horizontal", "Stacked", "Smooth", "FillAlpha"] {
            assert!(c.get_prop(key).is_none(), "{key} does not apply to a radar");
        }
        assert_eq!(c.get_prop("CornerRadius").unwrap().as_i64(), 8, "charts are rounded at 8");
    }

    #[test]
    fn containers_expose_container_props_and_helpers() {
        // GroupBox, Panel, TabControl are containers with a corner radius +
        // AutoScroll and a working Opacity; content_rect insets for chrome.
        for t in [
            ControlType::GroupBox,
            ControlType::Panel,
            ControlType::TabControl,
        ] {
            let is_tab = t == ControlType::TabControl;
            let c = Control::new("C1", t, 10, 20);
            assert!(
                c.is_container(),
                "{:?} should be a container",
                c.control_type
            );
            // Unified corner radius (spec 016) replaces the old BorderRadius default.
            assert!(c.get_prop("CornerRadius").is_some(), "missing CornerRadius");
            assert_eq!(
                c.get_prop("HScroll").unwrap().as_bool(),
                false,
                "HScroll default off"
            );
            assert_eq!(
                c.get_prop("VScroll").unwrap().as_bool(),
                false,
                "VScroll default off"
            );
            assert!(
                c.get_prop("Transparency").is_some(),
                "missing Transparency"
            );
            let cr = c.content_rect();
            assert!(
                cr.y > c.rect.y && cr.h < c.rect.h,
                "content_rect must inset for chrome"
            );
            if is_tab {
                // TabPadding is the room inside a tab; the strip joins the
                // page with no gap, so the page starts where the tabs end.
                assert_eq!(c.get_prop("TabPadding").unwrap().as_i64(), 16);
                assert_eq!(c.get_prop("ActiveTabColor").unwrap().as_str(), "#2C6FD2FF");
                let h = c.tab_strip_height();
                assert!(h >= 26, "{h}");
                assert_eq!(c.tab_content_top_inset(), h);
                assert_eq!(cr.y, c.rect.y + h + 2);
            }
        }
        // A non-container keeps a plain content_rect and gains no container props.
        let b = Control::new("B", ControlType::Button, 10, 20);
        assert!(!b.is_container());
        assert!(b.get_prop("HScroll").is_none());
        assert!(b.get_prop("VScroll").is_none());
        assert_eq!(b.content_rect(), b.rect);
        // parent/tab default to None.
        assert!(b.parent.is_none() && b.tab.is_none());
    }

    #[test]
    fn tabcontrol_content_rect_obeys_tab_position() {
        let mut c = Control::new("Tabs", ControlType::TabControl, 10, 20);
        c.rect.w = 300;
        c.rect.h = 200;

        // The strip joins the page with no gap: the page begins right where
        // the tabs end (plus the 2 px border inset every container has).
        let h = c.tab_strip_height();
        c.set_prop("TabPosition", PropValue::String("Top".into()));
        assert_eq!(c.content_rect(), Rect::new(12, 20 + h + 2, 296, 200 - h - 4));

        c.set_prop("TabPosition", PropValue::String("Bottom".into()));
        assert_eq!(c.content_rect(), Rect::new(12, 22, 296, 200 - h - 4));

        c.set_prop("TabPosition", PropValue::String("Left".into()));
        let left = c.content_rect();
        assert!(left.x > c.rect.x + 2, "left tabs reserve horizontal chrome");
        assert_eq!(left.y, 22);
        assert_eq!(left.h, 196);

        c.set_prop("TabPosition", PropValue::String("Right".into()));
        let right = c.content_rect();
        assert_eq!(right.x, 12);
        assert_eq!(right.y, 22);
        assert!(right.w < 296, "right tabs reserve horizontal chrome");
    }

    #[test]
    fn groupbox_caption_defaults_empty_not_control_id() {
        let group = Control::new("GroupBox-1", ControlType::GroupBox, 10, 20);
        assert_eq!(group.get_prop("Caption").unwrap().as_str(), "");
    }

    #[test]
    fn renaming_groupbox_clears_legacy_generated_caption() {
        let mut form = Form::new("F", "F", 320, 200);
        let mut group = Control::new("GroupBox-1", ControlType::GroupBox, 10, 20);
        group.set_prop("Caption", PropValue::String("GroupBox-1".into()));
        form.controls.push(group);

        assert!(form.rename_control("GroupBox-1", "Menu"));

        let renamed = form.find_control("Menu").unwrap();
        assert_eq!(renamed.get_prop("Caption").unwrap().as_str(), "");
    }

    #[test]
    fn bordered_controls_expose_corner_radius_016() {
        // Every bordered visual control carries CornerRadius with a default that
        // preserves its current look (Button 3, charts 8, others 0) — the
        // progress bar excepted, rounded at 10 by operator decision.
        assert_eq!(
            Control::new("P", ControlType::ProgressBar, 0, 0)
                .get_prop("CornerRadius")
                .unwrap()
                .as_i64(),
            10
        );
        assert_eq!(
            Control::new("B", ControlType::Button, 0, 0)
                .get_prop("CornerRadius")
                .unwrap()
                .as_i64(),
            3
        );
        assert_eq!(
            Control::new("C", ControlType::BarChart, 0, 0)
                .get_prop("CornerRadius")
                .unwrap()
                .as_i64(),
            8
        );
        for t in [
            ControlType::TextBox,
            ControlType::ComboBox,
            ControlType::ListBox,
            ControlType::PictureBox,
            ControlType::DataGrid,
            ControlType::NumericUpDown,
            ControlType::DateTimePicker,
            ControlType::Slider,
            ControlType::Shape,
            ControlType::GroupBox,
            ControlType::Panel,
            ControlType::TabControl,
        ] {
            let c = Control::new("X", t, 0, 0);
            assert_eq!(
                c.get_prop("CornerRadius").unwrap().as_i64(),
                0,
                "{:?} CornerRadius should default to 0",
                c.control_type
            );
        }
        // A Label DOES carry one, since 2026-09-02. Spec 016 grouped it with
        // the non-bordered controls, on the reading that a Label paints no
        // frame — but a Label with a BackgroundColor paints a face, and that
        // face has corners the developer can see.
        //
        // The absence had a second cost that decided it: `CornerRadius` is
        // theme-owned, so a theme switch reset it to the seed, found none, and
        // removed the property — and the inspector shows the row only while the
        // property exists. The row appeared whenever a theme stamped a value
        // and vanished at the next switch, which the operator reported twice.
        assert_eq!(
            Control::new("L", ControlType::Label, 0, 0)
                .get_prop("CornerRadius")
                .unwrap()
                .as_i64(),
            0,
            "a Label's corner radius defaults to 0 — visible only when it has a face"
        );
        // A non-visual control still gets none: it paints nothing at all.
        assert!(Control::new("T", ControlType::Timer, 0, 0)
            .get_prop("CornerRadius")
            .is_none());
    }

    #[test]
    fn datagrid_alternating_row_opacity_defaults_to_subtle_highlight() {
        let grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        assert_eq!(
            grid.get_prop("AlternatingRowOpacity")
                .expect("DataGrid missing alternating row opacity")
                .as_i64(),
            20
        );
        assert!(property_names_for("DataGrid").contains(&"AlternatingRowOpacity".to_string()));
    }

    #[test]
    fn datagrid_advanced_model_defaults_023() {
        let grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        let advanced = DataGridAdvanced::from_control(&grid);

        assert_eq!(advanced.schema_version, DATAGRID_ADVANCED_SCHEMA_VERSION);
        assert!(advanced.columns.is_empty());
        assert_eq!(advanced.row_height, 22);
        assert_eq!(advanced.frozen_columns, 0);
        assert_eq!(advanced.frozen_rows, 0);
        assert_eq!(advanced.csv_export_mode, DataGridCsvExportMode::Filtered);
        assert_eq!(advanced.csv_delimiter, ",");
        assert_eq!(advanced.grid_line_style, DataGridGridLineStyle::Solid);
        assert!(advanced.selectable_text);

        let names = property_names_for("DataGrid");
        for expected in [
            DATAGRID_ADVANCED_PROP,
            "AllowColumnReorder",
            "AllowRowResize",
            "ColumnFilters",
            "CSVExportMode",
            "FrozenColumns",
            "FrozenRows",
            "GridLineStyle",
            "RowBackgroundPattern",
            "RowHeightOverrides",
            "SelectableText",
            "ShowColumnFilters",
            "ShowCSVExportButton",
        ] {
            assert!(
                names.contains(&expected.to_string()),
                "DataGrid property list missing {expected}"
            );
        }
    }

    /// `SetColumnTitle(column, title)` — a heading in the running language
    /// replaces the designed one; the column named by its id. An unknown key
    /// changes nothing.
    #[test]
    fn a_runtime_column_title_replaces_the_designed_one() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        let mut advanced = DataGridAdvanced::default();
        for id in ["Name", "Edit"] {
            advanced.columns.push(DataGridColumn {
                id: id.into(),
                title: id.into(),
                source_name: id.into(),
                ..DataGridColumn::default()
            });
        }
        grid.set_prop(DATAGRID_ADVANCED_PROP, PropValue::String(advanced.to_json().unwrap()));
        grid.set_prop("_RuntimeColumnTitles", PropValue::String("Name=Nome\nnope=X".into()));
        let read = DataGridAdvanced::from_control(&grid);
        let titles: Vec<&str> = read.columns.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Nome", "Edit"]);
    }

    /// `CollapsedWidth` keeps to its documented 24-200.
    #[test]
    fn side_menu_collapsed_width_keeps_to_its_domain() {
        let mut c = Control::new("SM", ControlType::SideMenu, 0, 0);
        c.set_prop("CollapsedWidth", PropValue::Int(500));
        assert_eq!(c.side_menu_collapsed_width(), 200.0);
        c.set_prop("CollapsedWidth", PropValue::Int(10));
        assert_eq!(c.side_menu_collapsed_width(), SIDE_MENU_MIN_COLLAPSED_WIDTH);
    }

    /// Property audit, 2026-09-25: `ColumnFilters` set in the designer
    /// filters the grid; a runtime `GridLineStyle` wins over the saved
    /// settings; and `DashDot`, documented all along, is a style of its own.
    #[test]
    fn datagrid_honours_designed_filters_and_runtime_line_style() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        grid.set_prop("Columns", PropValue::String("Name:string\nCity:string".into()));
        grid.set_prop("ColumnFilters", PropValue::String("City=rio".into()));
        let rows = vec![
            vec!["Ana".to_owned(), "Recife".to_owned()],
            vec!["Bia".to_owned(), "Rio".to_owned()],
        ];
        let names = vec!["Name".to_owned(), "City".to_owned()];
        assert_eq!(
            DataGridAdvanced::from_control(&grid).filtered_row_indices_for_sources(&rows, &names),
            vec![1],
            "the designed filter keeps only the Rio row"
        );

        let mut saved = DataGridAdvanced::from_control(&grid);
        saved.grid_line_style = DataGridGridLineStyle::Dots;
        grid.set_prop(DATAGRID_ADVANCED_PROP, PropValue::String(saved.to_json().unwrap()));
        grid.set_prop("_RuntimeGridLineStyle", PropValue::String("DashDot".into()));
        assert_eq!(DataGridAdvanced::from_control(&grid).grid_line_style, DataGridGridLineStyle::DashDot);
        assert_eq!(DataGridGridLineStyle::from_str("dash-dot").as_str(), "DashDot");
    }

    #[test]
    fn datagrid_advanced_model_preserves_legacy_columns_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        grid.set_prop(
            "Columns",
            PropValue::String("Actor Id:number\nActor Thumb:string\nActor Caption:string".into()),
        );
        grid.set_prop("RowHeight", PropValue::Int(32));
        grid.set_prop("FrozenColumns", PropValue::Int(1));
        grid.set_prop("GridLineStyle", PropValue::String("Dots".into()));

        let advanced = DataGridAdvanced::from_control(&grid);

        assert_eq!(advanced.columns.len(), 3);
        assert_eq!(advanced.columns[0].id, "ACTOR_ID");
        assert_eq!(advanced.columns[0].title, "Actor Id");
        assert_eq!(advanced.columns[0].source_name, "Actor Id");
        assert_eq!(advanced.columns[0].value_type, "number");
        assert_eq!(advanced.columns[1].title, "Actor Thumb");
        assert_eq!(advanced.row_height, 32);
        assert_eq!(advanced.frozen_columns, 1);
        assert_eq!(advanced.grid_line_style, DataGridGridLineStyle::Dots);
    }

    /// Spec 095: the static items of a Dropdown read `CODE=Label` per line.
    #[test]
    fn dropdown_items_read_code_equals_label() {
        let items = parse_dropdown_items("A = Active\n\n  I=Inactive \nPlain\n=Empty code");
        let items: Vec<(&str, &str)> = items.iter().map(|(c, l)| (c.as_str(), l.as_str())).collect();
        assert_eq!(items, [("A", "Active"), ("I", "Inactive"), ("Plain", "Plain"), ("", "Empty code")]);
        assert!(parse_dropdown_items("  \n\n").is_empty());
    }

    /// Spec 095: a column and a binding field keep their Dropdown through their
    /// JSON, and what was saved before the Dropdown existed loads with none.
    #[test]
    fn a_dropdown_round_trips_and_an_older_column_or_field_has_none() {
        let dropdown = DataGridDropdown {
            origin: DataGridDropdownOrigin::CobolTable,
            source: "WS-TIER-TABLE".into(),
            value_field: "TIER-ID".into(),
            display_field: "TIER-NAME".into(),
            limit: 50,
            items: String::new(),
        };
        let mut advanced = DataGridAdvanced::default();
        advanced.columns.push(DataGridColumn {
            id: "TIER".into(),
            control_kind: "Dropdown".into(),
            dropdown: Some(dropdown.clone()),
            ..DataGridColumn::default()
        });
        let parsed: DataGridAdvanced = serde_json::from_str(&advanced.to_json().unwrap()).unwrap();
        assert_eq!(parsed.columns[0].dropdown, Some(dropdown.clone()));

        let mut field = BindingField::new("TIER", BindingDataType::Text);
        field.dropdown = Some(dropdown.clone());
        let back: BindingField = serde_json::from_str(&serde_json::to_string(&field).unwrap()).unwrap();
        assert_eq!(back.dropdown, Some(dropdown));

        // What 1.91.23 stored: neither key.
        let mut column: serde_json::Value = serde_json::from_str(&advanced.to_json().unwrap()).unwrap();
        column["columns"][0].as_object_mut().unwrap().remove("dropdown");
        let older: DataGridAdvanced = serde_json::from_value(column).unwrap();
        assert_eq!(older.columns[0].dropdown, None);
        let mut old_field: serde_json::Value = serde_json::to_value(BindingField::new("X", BindingDataType::Text)).unwrap();
        old_field.as_object_mut().unwrap().remove("dropdown");
        let older: BindingField = serde_json::from_value(old_field).unwrap();
        assert_eq!(older.dropdown, None);
    }

    /// Spec 095: a column keeps its Checkbox pair through the JSON the `.cfrm`
    /// stores it as, and a grid saved before the pair existed loads with none.
    #[test]
    fn a_checkbox_column_pair_round_trips_and_an_older_grid_has_none() {
        let mut advanced = DataGridAdvanced::default();
        advanced.columns.push(DataGridColumn {
            id: "ACTIVE".into(),
            title: "Active".into(),
            source_name: "ACTIVE".into(),
            control_kind: "Checkbox".into(),
            checked_value: "T".into(),
            unchecked_value: "F".into(),
            ..DataGridColumn::default()
        });
        let parsed: DataGridAdvanced = serde_json::from_str(&advanced.to_json().unwrap()).unwrap();
        assert_eq!((parsed.columns[0].checked_value.as_str(), parsed.columns[0].unchecked_value.as_str()), ("T", "F"));

        // The JSON a 1.91.20 grid stored: no such keys.
        let mut older: serde_json::Value = serde_json::from_str(&advanced.to_json().unwrap()).unwrap();
        for column in older["columns"].as_array_mut().unwrap() {
            column.as_object_mut().unwrap().remove("checked_value");
            column.as_object_mut().unwrap().remove("unchecked_value");
        }
        let loaded: DataGridAdvanced = serde_json::from_value(older).unwrap();
        assert_eq!((loaded.columns[0].checked_value.as_str(), loaded.columns[0].unchecked_value.as_str()), ("", ""));
    }

    #[test]
    fn datagrid_advanced_model_reads_json_metadata_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        let mut advanced = DataGridAdvanced::default();
        advanced.columns.push(DataGridColumn {
            id: "STATUS".into(),
            title: "Status".into(),
            source_name: "STATUS".into(),
            value_type: "string".into(),
            width: 160.0,
            frame: Some(DataGridCellFrame {
                enabled: true,
                corner_radius: 14,
                ..DataGridCellFrame::default()
            }),
            value_style_rules: vec![DataGridValueStyleRule {
                value: "Active".into(),
                frame_background_color: "#10B981".into(),
                ..DataGridValueStyleRule::default()
            }],
            ..DataGridColumn::default()
        });
        advanced.frozen_rows = 1;
        advanced.grid_line_style = DataGridGridLineStyle::Dash;
        grid.set_prop(
            DATAGRID_ADVANCED_PROP,
            PropValue::String(advanced.to_json().unwrap()),
        );

        let parsed = DataGridAdvanced::from_control(&grid);

        assert_eq!(parsed.columns.len(), 1);
        assert_eq!(parsed.columns[0].id, "STATUS");
        assert_eq!(parsed.columns[0].width, 160.0);
        assert_eq!(parsed.columns[0].frame.as_ref().unwrap().corner_radius, 14);
        assert_eq!(parsed.columns[0].value_style_rules[0].value, "Active");
        assert_eq!(parsed.frozen_rows, 1);
        assert_eq!(parsed.grid_line_style, DataGridGridLineStyle::Dash);
    }

    #[test]
    fn datagrid_advanced_model_applies_runtime_overrides_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        let mut advanced = DataGridAdvanced::default();
        advanced.columns.push(DataGridColumn {
            id: "ACTOR_CAPTION".into(),
            title: "Actor Caption".into(),
            source_name: "Actor Caption".into(),
            width: 120.0,
            ..DataGridColumn::default()
        });
        advanced.filters.push(DataGridFilter {
            column_id: "ACTOR_CAPTION".into(),
            value: "old".into(),
            active: true,
        });
        grid.set_prop(
            DATAGRID_ADVANCED_PROP,
            PropValue::String(
                advanced
                    .to_json()
                    .expect("advanced metadata should serialize"),
            ),
        );
        grid.set_prop("_RuntimeRowHeight", PropValue::Int(28));
        grid.set_prop("_RuntimeFrozenColumns", PropValue::Int(1));
        grid.set_prop("_RuntimeFrozenRows", PropValue::Int(2));
        grid.set_prop(
            "_RuntimeColumnFilters",
            PropValue::String("Actor Caption=Joe".into()),
        );
        grid.set_prop(
            "_RuntimeColumnWidths",
            PropValue::String("Actor Caption=220".into()),
        );

        let parsed = DataGridAdvanced::from_control(&grid);

        assert_eq!(parsed.row_height, 28);
        assert_eq!(parsed.frozen_columns, 1);
        assert_eq!(parsed.frozen_rows, 2);
        assert_eq!(parsed.columns[0].width, 220.0);
        assert_eq!(parsed.filters.len(), 1);
        assert_eq!(parsed.filters[0].column_id, "Actor Caption");
        assert_eq!(parsed.filters[0].value, "Joe");
        assert!(parsed.filters[0].active);
    }

    #[test]
    fn datagrid_resize_updates_width_without_losing_column_identity_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        grid.set_prop(
            "Columns",
            PropValue::String("CUSTOMER-ID:number\nCUSTOMER-NAME:string".into()),
        );

        let mut advanced = DataGridAdvanced::from_control(&grid);
        advanced.set_column_width(1, 220.0);
        grid.set_prop(
            DATAGRID_ADVANCED_PROP,
            PropValue::String(advanced.to_json().unwrap()),
        );

        let parsed = DataGridAdvanced::from_control(&grid);
        assert_eq!(parsed.columns[0].id, "CUSTOMER_ID");
        assert_eq!(parsed.columns[0].source_name, "CUSTOMER-ID");
        assert_eq!(parsed.columns[0].width, 120.0);
        assert_eq!(parsed.columns[1].id, "CUSTOMER_NAME");
        assert_eq!(parsed.columns[1].source_name, "CUSTOMER-NAME");
        assert_eq!(parsed.columns[1].width, 220.0);
    }

    #[test]
    fn datagrid_filter_reorder_chains_active_filters_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        grid.set_prop(
            "Columns",
            PropValue::String("STATUS:string\nREGION:string\nNAME:string".into()),
        );
        let mut advanced = DataGridAdvanced::from_control(&grid);
        advanced.set_filter("STATUS", "Active");
        advanced.set_filter("REGION", "North");

        let rows = vec![
            vec!["Active".into(), "North".into(), "Acme".into()],
            vec!["Active".into(), "South".into(), "Beta".into()],
            vec!["Trial".into(), "North".into(), "Coda".into()],
            vec!["Active".into(), "Northwest".into(), "Delta".into()],
        ];
        let sources = vec!["STATUS".into(), "REGION".into(), "NAME".into()];

        assert_eq!(
            advanced.filtered_row_indices_for_sources(&rows, &sources),
            vec![0, 3]
        );

        advanced.set_filter("REGION", "");
        assert_eq!(
            advanced.filtered_row_indices_for_sources(&rows, &sources),
            vec![0, 1, 3]
        );
    }

    #[test]
    fn datagrid_filter_reorder_preserves_metadata_on_move_023() {
        let mut grid = Control::new("DG", ControlType::DataGrid, 0, 0);
        grid.set_prop(
            "Columns",
            PropValue::String("ID:number\nSTATUS:string\nAMOUNT:number".into()),
        );
        let mut advanced = DataGridAdvanced::from_control(&grid);
        advanced.columns[1].width = 180.0;
        advanced.columns[1].filter_enabled = true;
        advanced.columns[1].frame = Some(DataGridCellFrame {
            enabled: true,
            corner_radius: 10,
            ..DataGridCellFrame::default()
        });
        advanced.set_filter("STATUS", "Active");

        assert!(advanced.move_column_left(1));

        assert_eq!(advanced.columns[0].id, "STATUS");
        assert_eq!(advanced.columns[0].source_name, "STATUS");
        assert_eq!(advanced.columns[0].width, 180.0);
        assert!(advanced.columns[0].filter_enabled);
        assert_eq!(
            advanced.columns[0].frame.as_ref().unwrap().corner_radius,
            10
        );
        assert_eq!(advanced.filters[0].column_id, "STATUS");

        let rows = vec![
            vec!["1".into(), "Active".into(), "10".into()],
            vec!["2".into(), "Trial".into(), "20".into()],
        ];
        let sources = vec!["ID".into(), "STATUS".into(), "AMOUNT".into()];
        assert_eq!(
            advanced.filtered_row_indices_for_sources(&rows, &sources),
            vec![0]
        );
    }

    #[test]
    fn datagrid_rich_cells_resolve_value_rules_and_gauges_023() {
        let column = DataGridColumn {
            id: "STATUS".into(),
            title: "Status".into(),
            source_name: "STATUS".into(),
            frame: Some(DataGridCellFrame {
                enabled: true,
                corner_radius: 18,
                ..DataGridCellFrame::default()
            }),
            value_style_rules: vec![
                DataGridValueStyleRule {
                    value: "Active".into(),
                    frame_background_color: "#10B981".into(),
                    frame_foreground_color: "#FFFFFF".into(),
                    ..DataGridValueStyleRule::default()
                },
                DataGridValueStyleRule {
                    value: "Churned".into(),
                    frame_background_color: "#EF4444".into(),
                    frame_foreground_color: "#FFFFFF".into(),
                    ..DataGridValueStyleRule::default()
                },
            ],
            ..DataGridColumn::default()
        };

        assert_eq!(
            column
                .value_style_rule_for("active")
                .expect("active rule")
                .frame_background_color,
            "#10B981"
        );
        assert_eq!(
            column
                .value_style_rule_for("Churned")
                .expect("churned rule")
                .frame_background_color,
            "#EF4444"
        );
        assert!(column.value_style_rule_for("Trial").is_none());

        let gauge = DataGridGauge {
            enabled: true,
            min: 100.0,
            max: 300.0,
            ..DataGridGauge::default()
        };
        assert_eq!(gauge.fraction_for_value("100"), Some(0.0));
        assert_eq!(gauge.fraction_for_value("200"), Some(0.5));
        assert_eq!(gauge.fraction_for_value("500"), Some(1.0));
    }

    #[test]
    fn datagrid_rich_cells_grid_line_style_defaults_023() {
        assert_eq!(
            DataGridGridLineStyle::from_str("solid"),
            DataGridGridLineStyle::Solid
        );
        assert_eq!(
            DataGridGridLineStyle::from_str("dashed"),
            DataGridGridLineStyle::Dash
        );
        assert_eq!(
            DataGridGridLineStyle::from_str("dotted"),
            DataGridGridLineStyle::Dots
        );
        assert_eq!(
            DataGridGridLineStyle::from_str("none"),
            DataGridGridLineStyle::None
        );
        assert_eq!(
            DataGridGridLineStyle::from_str("unknown"),
            DataGridGridLineStyle::Solid
        );
    }

    #[test]
    fn deleting_a_bound_control_prunes_its_data_binding() {
        let mut form = Form::new("MAIN", "Main", 800, 600);
        form.controls
            .push(Control::new("DG", ControlType::DataGrid, 0, 0));
        form.controls
            .push(Control::new("KEEP", ControlType::DataGrid, 0, 0));

        let table = |name: &str| BindingSourceDescriptor::CobolTable {
            table_name: name.into(),
            occurs_item: "ROW".into(),
            fields: vec![BindingField::new("F", BindingDataType::Text)],
            key_fields: vec![],
            writable: false,
        };
        form.data_bindings.push(DataBindingDef::new(
            "b1",
            "Grid binding",
            table("T1"),
            BindingTargetDescriptor::DataGrid {
                control_id: "DG".into(),
            },
        ));
        form.data_bindings.push(DataBindingDef::new(
            "b2",
            "Keep binding",
            table("T2"),
            BindingTargetDescriptor::DataGrid {
                control_id: "KEEP".into(),
            },
        ));
        assert_eq!(form.data_bindings.len(), 2);

        // Deleting DG must remove b1 but leave b2 (targets a surviving control).
        form.recycle_control("DG", "test-delete");
        assert_eq!(form.data_bindings.len(), 1);
        assert_eq!(form.data_bindings[0].id, "b2");
    }

    #[test]
    fn deleting_an_array_member_prunes_its_mapping_but_keeps_binding() {
        let mut form = Form::new("MAIN", "Main", 800, 600);
        let mut group = Control::new("CARD", ControlType::GroupBox, 0, 0);
        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        form.controls.push(group);
        form.controls
            .push(Control::new("LBL-A", ControlType::Label, 0, 0));
        form.controls
            .push(Control::new("LBL-B", ControlType::Label, 0, 0));

        let mut binding = DataBindingDef::new(
            "arr",
            "Array binding",
            BindingSourceDescriptor::CobolTable {
                table_name: "T".into(),
                occurs_item: "ROW".into(),
                fields: vec![
                    BindingField::new("FA", BindingDataType::Text),
                    BindingField::new("FB", BindingDataType::Text),
                ],
                key_fields: vec![],
                writable: false,
            },
            BindingTargetDescriptor::ControlArray {
                array_id: "CARD".into(),
                member_control_ids: vec!["LBL-A".into(), "LBL-B".into()],
            },
        );
        binding.mappings = vec![
            FieldMapping::new(
                "FA",
                BindingTargetPath::ControlProperty {
                    array_id: "CARD".into(),
                    control_id: "LBL-A".into(),
                    property_name: "Caption".into(),
                },
            ),
            FieldMapping::new(
                "FB",
                BindingTargetPath::ControlProperty {
                    array_id: "CARD".into(),
                    control_id: "LBL-B".into(),
                    property_name: "Caption".into(),
                },
            ),
        ];
        form.data_bindings.push(binding);

        // Delete one member: its mapping goes, the binding (array host survives) stays.
        form.recycle_control("LBL-A", "d1");
        assert_eq!(form.data_bindings.len(), 1);
        assert_eq!(form.data_bindings[0].mappings.len(), 1);
        assert_eq!(form.data_bindings[0].mappings[0].source_field, "FB");

        // Delete the host GroupBox: the whole array binding is pruned.
        form.recycle_control("CARD", "d2");
        assert!(form.data_bindings.is_empty());
    }

    #[test]
    fn groupbox_exposes_visual_and_repeating_props_015() {
        // Phase-1 visual props + Phase-2 repeating-group metadata default safely
        // (the box looks/behaves unchanged until they are turned on).
        let g = Control::new("CustomerCard", ControlType::GroupBox, 0, 0);
        // Visual (Phase 1)
        assert_eq!(g.get_prop("HideCaption").unwrap().as_bool(), false);
        assert_eq!(g.get_prop("HideBackground").unwrap().as_bool(), false);
        assert_eq!(
            g.get_prop("BackgroundGradientEnabled").unwrap().as_bool(),
            false
        );
        assert!(g.get_prop("BackgroundGradientStartColor").is_some());
        assert!(g.get_prop("BackgroundGradientEndColor").is_some());
        assert_eq!(
            g.get_prop("BackgroundGradientDirection").unwrap().as_str(),
            "South"
        );
        // Repeating (Phase 2)
        assert_eq!(g.get_prop("UserControl").unwrap().as_str(), "");
        assert_eq!(g.get_prop("IsRepeatingGroup").unwrap().as_bool(), false);
        assert_eq!(g.get_prop("ArrayName").unwrap().as_str(), "");
        assert_eq!(g.get_prop("ItemCount").unwrap().as_i64(), 0);
        assert_eq!(g.get_prop("LayoutDirection").unwrap().as_str(), "Vertical");
        assert_eq!(g.get_prop("ItemSpacing").unwrap().as_i64(), 8);
        assert_eq!(g.get_prop("ItemsPerRow").unwrap().as_i64(), 1);
        // AutoScrollParent removed per user request; parent decides scroll via its HScroll/VScroll.
        assert_eq!(g.get_prop("CloneEvents").unwrap().as_bool(), true);
        assert_eq!(g.get_prop("PreviewItemCount").unwrap().as_i64(), 1);
        // Not leaked onto Panel/TabControl or plain controls.
        let p = Control::new("P", ControlType::Panel, 0, 0);
        assert!(p.get_prop("IsRepeatingGroup").is_none());
        assert!(p.get_prop("HideCaption").is_none());
        let b = Control::new("B", ControlType::Button, 0, 0);
        assert!(b.get_prop("PreviewItemCount").is_none());
    }

    #[test]
    fn set_prop_replaces_existing_key_case_insensitively() {
        let mut c = Control::new("Label-5", ControlType::Label, 0, 0);
        c.set_prop("CAPTION", PropValue::String("42".into()));

        assert_eq!(c.get_prop("Caption").unwrap().as_str(), "42");
        assert!(
            !c.properties.contains_key("Caption"),
            "runtime uppercase update must not leave stale designed Caption"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn opacity_of_reads_property_012() {
        // The render walk uses this to fade a container subtree (spec 012).
        // Transparency runs the other way from the Opacity it replaced: 0 is
        // opaque, 100 is invisible.
        let mut c = Control::new("C", ControlType::Panel, 0, 0);
        assert_eq!(crate::paint::opacity_of(&c), 1.0); // default 0 % transparent
        c.set_prop("Transparency", PropValue::Int(50));
        assert!((crate::paint::opacity_of(&c) - 0.5).abs() < 1e-6);
        c.set_prop("Transparency", PropValue::Int(100));
        assert_eq!(crate::paint::opacity_of(&c), 0.0);
    }

    /// A form saved before the rename still reads correctly: `Opacity` is the
    /// complement of `Transparency`, so a control faded to 40 % opacity must
    /// come back as 60 % transparent and not as fully opaque.
    #[cfg(feature = "render")]
    #[test]
    fn a_legacy_opacity_still_reads_as_its_complement() {
        let mut c = Control::new("C", ControlType::Panel, 0, 0);
        c.properties.shift_remove("Transparency");
        c.set_prop("Opacity", PropValue::Int(40));
        assert_eq!(transparency_of(&c), 60);
        assert!((crate::paint::opacity_of(&c) - 0.4).abs() < 1e-6);
    }

    /// A CheckBox is a tick and a caption, not a card: it starts with no face
    /// at all, so it sits on whatever it was dropped onto instead of punching
    /// a rectangle through it.
    #[test]
    fn a_checkbox_starts_fully_transparent() {
        let cb = Control::new("chk", ControlType::CheckBox, 0, 0);
        assert_eq!(transparency_of(&cb), 100, "a CheckBox has no background");

        // Everything else still starts opaque.
        for t in [ControlType::Panel, ControlType::Button, ControlType::TextBox] {
            let c = Control::new("c", t.clone(), 0, 0);
            assert_eq!(transparency_of(&c), 0, "{t:?} must start opaque");
        }
    }

    #[test]
    fn form_events_unique_and_include_lifecycle() {
        let all: Vec<&str> = form_supported_events().collect();
        // No duplicates across groups.
        let mut seen = std::collections::HashSet::new();
        for ev in &all {
            assert!(seen.insert(*ev), "duplicate form event: {ev}");
            assert!(ev.starts_with("on"), "form event not 'on'-prefixed: {ev}");
        }
        // Pre-stubbed lifecycle events are present.
        assert!(all.contains(&"onLoad"));
        assert!(all.contains(&"onClose"));
        // A representative sample from later groups.
        for ev in [
            "onResize",
            "onDoubleClick",
            "onPaste",
            "onUnhandledException",
            // Spec 037 lifecycle additions (wired, not just designable).
            "onCloseRejected",
            "onFullScreenChanged",
            // WASM-016 R21.
            "onBackendUnreachable",
            // WASM-014 R2, R6.
            "onBackendVersion",
            "onBackendWarning",
            // WASM-014 R14.
            "onStreamItem",
            "onStreamEnd",
            // WASM-011 R6, R10.
            "onRouteNotFound",
            "onPopupBlocked",
        ] {
            assert!(all.contains(&ev), "missing form event: {ev}");
        }
        assert_eq!(
            all.len(),
            65,
            "expected 65 form events — 68 less the ELEVEN retired on 2026-09-06, plus 056's onBreakpointChanged, WASM-016's onBackendUnreachable, WASM-014's onBackendVersion, onBackendWarning, onStreamItem and onStreamEnd and WASM-011's onRouteNotFound and onPopupBlocked"
        );
    }

    /// **The nine retired form events are not offered again.**
    ///
    /// Retired 2026-09-06 (operator). Three are per-frame — a COBOL handler on
    /// `onPaint`, `onRepaint` or `onLayout` would run about sixty times a
    /// second — and six have no platform source: egui and eframe expose nothing
    /// for fonts changing, displays being rearranged, power suspend/resume or
    /// session lock/unlock, so the only honest options were per-OS integration
    /// or withdrawal.
    ///
    /// A handler someone already wrote for one is NOT deleted: it stays in the
    /// `.cfrm`, still generates, and the inspector lists it under "Retired" so
    /// it can still be read and edited.
    #[test]
    fn the_retired_form_events_are_not_offered() {
        let all: Vec<&str> = form_supported_events().collect();
        for ev in [
            // Per-frame.
            "onPaint",
            "onRepaint",
            "onLayout",
            // No platform source.
            "onFontChanged",
            "onDisplayChanged",
            "onPowerSuspend",
            "onPowerResume",
            "onSessionLock",
            "onSessionUnlock",
            // Retired with them: a FORM never received these two. The ones the
            // host raises are SNACKBAR events carrying a control id, and the
            // Snackbar keeps them — this removes them from the FORM catalogue
            // only. A form's close path is onClose (a direct CALL after the
            // event loop) and onDestroy.
            "onClosing",
            "onClosed",
        ] {
            assert!(
                !all.contains(&ev),
                "{ev} was retired and must not be offered in the designer again \
                 without a decision — it cannot fire"
            );
        }
        // …and the neighbours that DO fire are still there.
        for ev in ["onThemeChanged", "onDpiChanged", "onSystemColorChanged"] {
            assert!(all.contains(&ev), "{ev} must survive the retirement");
        }
    }

    #[test]
    fn button_supported_events_include_expanded_visual_events() {
        let events = ControlType::Button.supported_events();
        for ev in [
            "onClick",
            "onDblClick",
            "onDoubleClick",
            "onRightClick",
            "onContextMenu",
            "onMouseMove",
            "onKeyDown",
            "onEnterPressed",
            "onHoverEnter",
            "onResize",
            "onResized",
            "onVisibleChanged",
            "onLoad",
        ] {
            assert!(events.contains(&ev), "missing Button event: {ev}");
        }
        // Phantom events (drag family, onTooltipShow, onPropertyChanged) are
        // deliberately NOT advertised — the runtime has no engine for them.
        for phantom in ["onDragStart", "onDrop", "onTooltipShow", "onPropertyChanged"] {
            assert!(!events.contains(&phantom), "phantom Button event: {phantom}");
        }
        assert!(
            events.len() >= 25,
            "Button Events panel should expose the expanded event list"
        );
    }

    #[test]
    fn textbox_supported_events_include_keyboard_and_text_events() {
        let events = ControlType::TextBox.supported_events();
        for ev in [
            "onChange",
            "onTextChanged",
            "onKeyDown",
            "onKeyUp",
            "onKeyPress",
            "onEnterPressed",
            "onEscapePressed",
            "onGotFocus",
            "onLostFocus",
            "onHoverEnter",
        ] {
            assert!(events.contains(&ev), "missing TextBox event: {ev}");
        }
    }

    #[test]
    fn non_visual_supported_events_include_async_lifecycle() {
        // Timer / AgentObject are unaffected by the async I/O work (spec 032).
        assert_eq!(ControlType::Timer.supported_events(), &["onTick"]);
        assert_eq!(
            ControlType::AgentObject.supported_events(),
            &["onResponse", "onPartialReply", "onError", "onToolCall", "onToolUse", "onModelChanged"]
        );
        // RestClient / SqlDatabase / IndexedFile gain the uniform async lifecycle
        // events onComplete/onError/onCancelled/onTimeout (skipping any the
        // control already declared).
        assert_eq!(
            ControlType::RestClient.supported_events(),
            &["onError", "onTimeout", "onComplete", "onCancelled"]
        );
        assert_eq!(
            ControlType::SqlDatabase.supported_events(),
            &[
                "onQueryComplete",
                "onConnectOk",
                "onConnectError",
                "onQueryError",
                "onRowFetched",
                "onComplete",
                "onError",
                "onCancelled",
                "onTimeout",
            ]
        );
    }

    #[test]
    fn async_controls_have_mode_busy_timeout_and_no_duplicate_events() {
        for (ct, default_mode) in [
            (ControlType::RestClient, "Async"),
            (ControlType::SqlDatabase, "Sync"),
            (ControlType::IndexedFile, "Sync"),
        ] {
            // The async lifecycle events must be present and unique.
            let evs = ct.supported_events();
            for ev in ["onComplete", "onError", "onCancelled", "onTimeout"] {
                assert!(evs.contains(&ev), "{ct:?} missing {ev}");
            }
            let mut seen = std::collections::HashSet::new();
            for ev in evs {
                assert!(seen.insert(*ev), "{ct:?} duplicate event {ev}");
            }

            // `ct` is consumed here (ControlType is not Copy), so this comes last.
            let is_indexed = ct == ControlType::IndexedFile;
            let c = Control::new("X", ct, 0, 0);
            if !is_indexed {
                assert_eq!(
                    c.properties.get("Mode"),
                    Some(&PropValue::String(default_mode.into())),
                    "default Mode for {default_mode}"
                );
                assert!(matches!(c.properties.get("Busy"), Some(PropValue::Bool(false))));
                assert!(matches!(c.properties.get("TimeoutMs"), Some(PropValue::Int(_))));
            } else {
                // IndexedFile: its facade is plain synchronous COBOL, so
                // Mode/Busy/TimeoutMs are retired there (property audit,
                // 2026-09-26). The lifecycle events above stay, so a handler
                // already bound to one still compiles. (SqlDatabase got its
                // Async mode back on 2026-09-26.)
                for retired in ["Mode", "Busy", "TimeoutMs"] {
                    assert!(c.properties.get(retired).is_none(), "{retired} is retired on this control");
                }
            }
        }
    }

    #[test]
    fn picturebox_supported_events_do_not_include_keyboard_events() {
        let events = ControlType::PictureBox.supported_events();
        assert!(events.contains(&"onImageLoaded"));
        assert!(events.contains(&"onHoverEnter"));
        assert!(!events.contains(&"onKeyDown"));
        assert!(!events.contains(&"onEnterPressed"));
    }

    #[test]
    fn form_add_and_find() {
        let mut form = Form::new("MAIN-FORM", "My App", 800, 600);
        let ctrl = Control::new("BTN-OK", ControlType::Button, 10, 10);
        form.add_control(ctrl);
        assert!(form.find_control("BTN-OK").is_some());
        assert!(form.find_control("btn-ok").is_some());
        assert!(form.find_control("NONEXISTENT").is_none());
    }

    #[test]
    fn control_default_size_button() {
        let (w, h) = ControlType::Button.default_size();
        assert_eq!(w, 80);
        assert_eq!(h, 28);
    }

    #[test]
    fn button_icon_properties_default_to_left_with_padding_and_size() {
        let b = Control::new("Button1", ControlType::Button, 0, 0);
        assert_eq!(b.get_prop("IconPath").unwrap().as_str(), "");
        assert_eq!(b.get_prop("IconAlignment").unwrap().as_str(), "Left");
        assert_eq!(b.get_prop("IconPadding").unwrap().as_i64(), 10);
        assert_eq!(b.get_prop("IconSize").unwrap().as_i64(), 32);
        assert_eq!(b.get_prop("BorderWidth").unwrap().as_i64(), 1);
    }

    #[test]
    fn prop_value_roundtrip() {
        let v = PropValue::Int(42);
        assert_eq!(v.as_i64(), 42);
        assert_eq!(v.to_xml_string(), "42");
    }

    #[test]
    fn animation_def_basic() {
        let mut ctrl = Control::new("BTN-1", ControlType::Button, 10, 10);
        let anim = AnimationDef::new("fly-in");
        ctrl.add_animation(anim);
        assert_eq!(ctrl.animations.len(), 1);
        assert_eq!(ctrl.animations[0].name, "fly-in");
    }

    #[test]
    fn easing_linear() {
        let e = EasingKind::Linear;
        assert!((e.apply(0.5) - 0.5).abs() < 0.001);
    }

    #[test]
    fn z_order_sort() {
        let mut form = Form::new("F", "T", 800, 600);
        let mut a = Control::new("A", ControlType::Label, 0, 0);
        a.z_order = 5;
        let mut b = Control::new("B", ControlType::Label, 0, 0);
        b.z_order = 1;
        form.controls.push(a);
        form.controls.push(b);
        let sorted = form.controls_by_z();
        assert_eq!(sorted[0].id, "B");
        assert_eq!(sorted[1].id, "A");
    }

    #[test]
    fn agent_object_defaults() {
        let ctrl = Control::new("AGT-1", ControlType::AgentObject, 0, 0);
        assert!(ctrl.get_prop("AgentURL").is_some());
        assert!(ctrl.get_prop("AgentModel").is_some());
        assert!(ctrl.get_prop("SystemPrompt").is_some());
    }

    // ── Spec 039 T2: Knob/Gauge/Switch/FileDropZone ────────────────────────

    #[test]
    fn knob_gauge_switch_file_drop_zone_round_trip_through_as_str_and_from_str() {
        for t in [
            ControlType::Knob,
            ControlType::Gauge,
            ControlType::Switch,
            ControlType::FileDropZone,
        ] {
            let s = t.as_str();
            assert_eq!(ControlType::from_str(s), t, "{s} did not round-trip");
        }
        assert_eq!(ControlType::Knob.as_str(), "Knob");
        assert_eq!(ControlType::Gauge.as_str(), "Gauge");
        assert_eq!(ControlType::Switch.as_str(), "Switch");
        assert_eq!(ControlType::FileDropZone.as_str(), "FileDropZone");
    }

    #[test]
    fn knob_defaults_match_egui_elegance_real_surface() {
        let c = Control::new("KNB-1", ControlType::Knob, 0, 0);
        assert_eq!(c.get_prop("Minimum").unwrap().as_i64(), 0);
        assert_eq!(c.get_prop("Maximum").unwrap().as_i64(), 100);
        assert_eq!(c.get_prop("Value").unwrap().as_i64(), 0);
        assert_eq!(c.get_prop("Step").unwrap().as_i64(), 1);
        // No Size preset: the painter draws the dial at the control's own size.
        assert!(c.get_prop("Size").is_none());
        assert_eq!(c.get_prop("Accent").unwrap().as_str(), "Blue");
        assert!(!c.get_prop("Bipolar").unwrap().as_bool());
        assert!(c.get_prop("ShowValue").unwrap().as_bool());
        assert_eq!(c.get_prop("DefaultValue").unwrap().as_i64(), 0);
        assert!(c.get_prop("Label").is_some());
        // The original ask's track-thickness/inner-track-colour/gradient
        // properties are deliberately absent — egui-elegance's Knob widget
        // has no such API (plan.md §4 Decision 4).
        assert!(c.get_prop("TrackThickness").is_none());
        assert!(c.get_prop("InnerTrackColor").is_none());
        assert!(c.get_prop("InnerTrackColorEffect").is_none());
    }

    #[test]
    fn gauge_defaults_cover_all_three_styles_and_stays_non_interactive() {
        let c = Control::new("GAU-1", ControlType::Gauge, 0, 0);
        assert_eq!(c.get_prop("GaugeStyle").unwrap().as_str(), "Radial");
        assert_eq!(c.get_prop("Minimum").unwrap().as_i64(), 0);
        assert_eq!(c.get_prop("Maximum").unwrap().as_i64(), 100);
        assert_eq!(c.get_prop("Value").unwrap().as_i64(), 0);
        assert!(c.get_prop("WarningThreshold").unwrap().as_str().is_empty());
        assert!(c.get_prop("CriticalThreshold").unwrap().as_str().is_empty());
        // Radial-only
        assert!(c.get_prop("ShowNeedle").unwrap().as_bool());
        assert!(c.get_prop("ShowScale").unwrap().as_bool());
        // Linear-only
        assert_eq!(c.get_prop("BarHeight").unwrap().as_i64(), 14);
        assert!(c.get_prop("ShowThumb").unwrap().as_bool());
        // Donut-only
        assert_eq!(c.get_prop("StrokeWidth").unwrap().as_i64(), 8);
        // R10: Gauge's primary_event is never a click-driven value change —
        // it is not in Gauge's own supported_events(), so the fallback
        // primary_event() value is functionally inert.
        assert!(
            !ControlType::Gauge
                .supported_events()
                .contains(&"onValueChanged")
        );
    }

    #[test]
    fn switch_defaults_have_checked_and_accent_only() {
        let c = Control::new("SWT-1", ControlType::Switch, 0, 0);
        assert!(!c.get_prop("Checked").unwrap().as_bool());
        assert_eq!(c.get_prop("Accent").unwrap().as_str(), "Blue");
        // No OnColor/OffColor — egui-elegance's Switch has no such API.
        assert!(c.get_prop("OnColor").is_none());
        assert!(c.get_prop("OffColor").is_none());
    }

    #[test]
    fn file_drop_zone_defaults_have_hint_and_no_design_time_dropped_files() {
        let c = Control::new("FDZ-1", ControlType::FileDropZone, 0, 0);
        assert!(c.get_prop("Hint").unwrap().as_str().is_empty());
        // DroppedFiles is runtime-only (R13/R14) — never a designer default.
        assert!(c.get_prop("DroppedFiles").is_none());
    }

    #[test]
    fn knob_switch_file_drop_zone_default_sizes_are_reasonable() {
        assert_eq!(ControlType::Knob.default_size(), (80, 96));
        assert_eq!(ControlType::Gauge.default_size(), (140, 90));
        assert_eq!(ControlType::Switch.default_size(), (52, 28));
        assert_eq!(ControlType::FileDropZone.default_size(), (220, 100));
    }

    #[test]
    /// The reported bug, and the audit of every other control for the same
    /// thing: an OBSERVER event must fire when its property changes, whoever
    /// changed it — and a PASSIVE event must never fire from a property write.
    #[test]
    fn observer_events_fire_for_a_written_property_and_passive_ones_never_do() {
        // The bug as reported: a Timer raising a Knob's Value.
        let knob = ControlType::Knob.observer_events_for("Value");
        assert!(
            knob.contains(&"onValueChanged"),
            "a Knob's Value must be observable — this is the reported bug: {knob:?}"
        );
        assert!(knob.contains(&"onChange"), "…and its historical name too");

        // Every value-bearing control, audited. A control that DECLARES a value
        // event must fire it on a write; one that declares none has nothing to
        // fire, and that is a finding in its own right — recorded here rather
        // than papered over.
        let mut silent: Vec<String> = Vec::new();
        for ct in [
            ControlType::Slider,
            ControlType::NumericUpDown,
            ControlType::ProgressBar,
            ControlType::Gauge,
            ControlType::DateTimePicker,
        ] {
            let declares = ct
                .supported_events()
                .iter()
                .any(|e| *e == "onValueChanged" || *e == "onChange");
            let got = ct.observer_events_for("Value");
            if declares {
                assert!(
                    !got.is_empty(),
                    "{ct:?} declares a value event but a Value write does not fire it"
                );
            } else {
                assert!(
                    got.is_empty(),
                    "{ct:?} declares no value event, so nothing may be fired: {got:?}"
                );
                silent.push(ct.as_str().to_owned());
            }
        }
        // The Gauge is the one that matters: it is READ-ONLY to the user, so a
        // Timer or a handler is the ONLY thing that ever moves it — and it has no
        // value event to announce that with. Giving it one adds a capability to
        // the control, which is the operator's call, not a bug fix's.
        assert_eq!(
            silent,
            vec!["Gauge"],
            "the set of value controls with no value event changed"
        );
        // The rest of the state-bearing controls, by the same rule: declared ⇒
        // must fire, not declared ⇒ recorded as a gap rather than asserted away.
        let mut gaps: Vec<String> = Vec::new();
        for (ct, prop, candidates) in [
            (ControlType::TextBox, "Text", &["onChange", "onTextChanged"][..]),
            (ControlType::CheckBox, "Checked", &["onChange", "onCheckedChanged"][..]),
            (ControlType::RadioButton, "Checked", &["onChange", "onCheckedChanged"][..]),
            (ControlType::Switch, "Checked", &["onChange", "onCheckedChanged"][..]),
            (ControlType::ComboBox, "SelectedIndex", &["onChange", "onSelectedIndexChanged"][..]),
            (ControlType::ListBox, "SelectedIndex", &["onChange", "onSelectedIndexChanged"][..]),
            (ControlType::DataGrid, "Rows", &["onDataChanged"][..]),
            (ControlType::TreeView, "Items", &["onDataChanged"][..]),
        ] {
            let declares = ct
                .supported_events()
                .iter()
                .any(|e| candidates.iter().any(|c| e.eq_ignore_ascii_case(c)));
            let got = ct.observer_events_for(prop);
            if declares {
                assert!(
                    !got.is_empty(),
                    "{ct:?} declares one of {candidates:?} but a {prop} write fires nothing"
                );
            } else {
                assert!(got.is_empty(), "{ct:?} may not fire what it does not declare");
                gaps.push(format!("{}.{prop}", ct.as_str()));
            }
        }

        // Visible/Enabled are observable on anything that declares them.
        let mut vis = 0usize;
        for ct in ControlType::ALL {
            if ct.supported_events().contains(&"onVisibleChanged") {
                assert!(
                    ct.observer_events_for("Visible")
                        .contains(&"onVisibleChanged"),
                    "{ct:?} declares onVisibleChanged but a Visible write does not fire it"
                );
                vis += 1;
            }
        }
        assert!(vis > 10, "expected most controls to observe Visible, got {vis}");

        // ── The other half of the rule ───────────────────────────────────
        // A property write is not a user act, so no passive event may EVER come
        // out of this — on any control, for any property.
        const PASSIVE: &[&str] = &[
            "onClick",
            "onDblClick",
            "onDoubleClick",
            "onRightClick",
            "onMiddleClick",
            "onMouseDown",
            "onMouseUp",
            "onMouseMove",
            "onMouseEnter",
            "onMouseLeave",
            "onMouseWheel",
            "onContextMenu",
            "onGotFocus",
            "onLostFocus",
            "onKeyPress",
            "onEnterPressed",
            "onEscapePressed",
            "onHoverEnter",
            "onHoverLeave",
            "onLoad",
            "onDestroy",
            "onFilesDropped",
            "onFilesRejected",
        ];
        let probed = [
            "Value", "Text", "Checked", "Visible", "Enabled", "Caption", "Items",
            "SelectedIndex", "Rows", "Columns", "Data", "Width", "Height", "X", "Y",
            "BackgroundColor", "FontSize", "Interval",
        ];
        let mut checks = 0usize;
        for ct in ControlType::ALL {
            for prop in probed {
                for got in ct.observer_events_for(prop) {
                    assert!(
                        !PASSIVE.contains(&got),
                        "{ct:?} would fire the PASSIVE event {got} for a write to \
                         {prop} — a property write is not a user action"
                    );
                    // And it must be an event the control actually declares.
                    assert!(
                        ct.supported_events().iter().any(|d| d.eq_ignore_ascii_case(got)),
                        "{ct:?} would fire {got}, which it does not declare"
                    );
                    checks += 1;
                }
            }
        }

        // Geometry and styling are not observable: nothing declares an event for
        // them, so a resize from COBOL must stay silent here.
        for prop in ["Width", "BackgroundColor", "FontSize"] {
            assert!(
                ControlType::Knob.observer_events_for(prop).is_empty(),
                "{prop} is not an observable value"
            );
        }
        // An unknown property is silent, not a panic.
        assert!(ControlType::Knob.observer_events_for("NoSuchProp").is_empty());
        assert!(ControlType::Knob.observer_events_for("").is_empty());

        println!(
            "\n  Observer/passive audit — {checks} (control, property) ⇒ event pairs across \
             {} control types: every one is an observer the control declares, none is \
             passive. Knob Value ⇒ {knob:?}; {vis} controls observe Visible; geometry and \
             colour observe nothing.\n  FINDINGS — no event declared to announce a \
             change, so a write to these can tell the form nothing: value controls \
             {silent:?}, others {gaps:?}\n",
            ControlType::ALL.len()
        );
    }

    #[test]
    fn knob_primary_event_is_on_change_switch_and_file_drop_zone_have_their_own() {
        assert_eq!(ControlType::Knob.primary_event(), "onChange");
        assert_eq!(ControlType::Switch.primary_event(), "onClick");
        assert_eq!(ControlType::FileDropZone.primary_event(), "onFilesDropped");
    }

    // ── Spec 039 T8: Maps scaffolding ───────────────────────────────────────

    #[test]
    fn maps_round_trips_through_as_str_and_from_str() {
        assert_eq!(ControlType::Maps.as_str(), "Maps");
        assert_eq!(ControlType::from_str("Maps"), ControlType::Maps);
    }

    #[test]
    fn maps_default_properties_need_no_api_key_for_the_basemap() {
        let c = Control::new("MAP-1", ControlType::Maps, 0, 0);
        assert_eq!(c.get_prop("CenterLat").unwrap().as_str(), "0");
        assert_eq!(c.get_prop("CenterLng").unwrap().as_str(), "0");
        assert_eq!(c.get_prop("Zoom").unwrap().as_i64(), 2);
        assert!(c.get_prop("Markers").unwrap().as_str().is_empty());
        // R33: ApiKeySource is present but starts empty — the OSM basemap
        // renders with no key at all; only Directions/Geocoding/Places
        // calls need one, resolved from the project secret store, not this
        // property carrying a literal (R17/R31).
        assert!(c.get_prop("ApiKeySource").unwrap().as_str().is_empty());
    }

    #[test]
    fn maps_default_size_and_events() {
        assert_eq!(ControlType::Maps.default_size(), (320, 240));
        assert_eq!(ControlType::Maps.primary_event(), "onMapClick");
        let events = ControlType::Maps.supported_events();
        for want in ["onMapClick", "onMarkerClick", "onBoundsChanged"] {
            assert!(events.contains(&want), "Maps missing {want}: {events:?}");
        }
    }

    /// A Maps control's five data methods are always async, so it MUST offer
    /// the same four uniform async lifecycle events (spec 032) that every
    /// other async control offers. Without them the Designer cannot bind a
    /// handler, and the interpreter's `onComplete` — carrying the geocode
    /// result in `ResponseBody` — is dropped for want of a binding.
    #[test]
    fn maps_offers_the_async_lifecycle_events_like_every_other_async_control() {
        let maps = ControlType::Maps.supported_events();
        for want in ["onComplete", "onError", "onTimeout", "onCancelled"] {
            assert!(
                maps.contains(&want),
                "Maps runs async ops but does not offer {want}: {maps:?}"
            );
        }
        // The same contract RestClient states, held side by side so the two
        // cannot drift apart again.
        let rest = ControlType::RestClient.supported_events();
        for want in ["onComplete", "onError", "onTimeout", "onCancelled"] {
            assert!(
                rest.contains(&want) && maps.contains(&want),
                "async event {want} must be offered by BOTH RestClient and Maps"
            );
        }
    }

    // ── Spec 039 T14: WebSearch scaffolding ─────────────────────────────────

    #[test]
    fn web_search_round_trips_through_as_str_and_from_str() {
        assert_eq!(ControlType::WebSearch.as_str(), "WebSearch");
        assert_eq!(ControlType::from_str("WebSearch"), ControlType::WebSearch);
    }

    #[test]
    fn web_search_is_non_visual_like_rest_client() {
        assert!(ControlType::WebSearch.is_non_visual());
    }

    #[test]
    fn web_search_default_properties_carry_no_api_key() {
        let c = Control::new("SEARCH-1", ControlType::WebSearch, 0, 0);
        assert!(c.get_prop("SearchEngineId").unwrap().as_str().is_empty());
        assert!(c.get_prop("Query").unwrap().as_str().is_empty());
        assert_eq!(c.get_prop("NumResults").unwrap().as_i64(), 10);
        assert_eq!(c.get_prop("SafeSearch").unwrap().as_str(), "Off");
        assert_eq!(c.get_prop("Mode").unwrap().as_str(), "Async");
        assert!(!c.get_prop("Busy").unwrap().as_bool());
        assert_eq!(c.get_prop("TimeoutMs").unwrap().as_i64(), 30000);
        // R30/R31: no key property here at all — resolved runtime-only,
        // same discipline as Maps's ApiKeySource.
        assert!(c.get_prop("ApiKeySource").is_none());
    }

    #[test]
    fn web_search_default_size_primary_and_supported_events() {
        assert_eq!(ControlType::WebSearch.default_size(), (56, 56));
        assert_eq!(ControlType::WebSearch.primary_event(), "onResultsReceived");
        let events = ControlType::WebSearch.supported_events();
        for want in [
            "onResultsReceived",
            "onError",
            "onTimeout",
            "onComplete",
            "onCancelled",
        ] {
            assert!(events.contains(&want), "WebSearch missing {want}: {events:?}");
        }
    }
}

#[cfg(test)]
mod default_legibility_tests {
    use super::*;

    /// A brand-new form and a brand-new label must be legible TOGETHER.
    ///
    /// They were not: the form defaulted to `00000000` (fully transparent) and
    /// every control to white text, so a new form's readability was decided by
    /// the user's desktop. The same binary read fine launched over a dark
    /// wallpaper and blank launched over the IDE, flipping between "works" and
    /// "broken" with no code change — and looking for all the world like the
    /// COBOL failing to set the value.
    #[cfg(feature = "render")]
    #[test]
    fn a_new_form_and_a_new_label_are_legible_together() {
        let bg = crate::paint::parse_color(DEFAULT_FORM_BACKGROUND_COLOR);
        assert_eq!(bg.a(), 255, "a new form must be opaque, not see-through");

        let fg = crate::paint::parse_color(DEFAULT_FOREGROUND_COLOR);
        let ratio = crate::paint::contrast_ratio(fg, bg);
        assert!(
            ratio >= 4.5,
            "default text on a default form must clear AA, got {ratio:.2}:1"
        );
    }

    /// The default reaches a form actually created through `Form::new`.
    #[test]
    fn form_new_uses_the_opaque_default() {
        let f = Form::new("MAIN-FORM", "Demo", 640, 480);
        assert_eq!(f.background_color, DEFAULT_FORM_BACKGROUND_COLOR);
        assert_ne!(
            f.background_color, "00000000",
            "the transparent default is what made legibility depend on the desktop"
        );
    }
}

#[cfg(test)]
mod derived_name_tests {
    use super::derive_paragraph_name;

    /// The overwhelmingly common case is unchanged, which is what makes the
    /// sanitizer safe to add: every `.cfrm` on disk keeps its stored
    /// `EventBinding.paragraph` exactly.
    #[test]
    fn an_ordinary_name_is_untouched() {
        assert_eq!(derive_paragraph_name("BTN-OK", "onClick"), "BTN-OK--ONCLICK");
        assert_eq!(
            derive_paragraph_name("MAIN-FORM", "onLoad"),
            "MAIN-FORM--ONLOAD"
        );
        assert_eq!(derive_paragraph_name("GRID1", "onChange"), "GRID1--ONCHANGE");
    }

    /// A form name that is not a COBOL word is folded into one. It reaches a
    /// nested `PROGRAM-ID` and the `CALL "…"` that targets it, and neither can
    /// hold an apostrophe or a space.
    #[test]
    fn a_name_that_is_not_a_cobol_word_is_folded_into_one() {
        for (input, expect) in [
            ("MAIN'FORM", "MAIN-FORM--ONLOAD"),
            ("MAIN FORM", "MAIN-FORM--ONLOAD"),
            ("MAIN.FORM", "MAIN-FORM--ONLOAD"),
            ("Main Form 2", "MAIN-FORM-2--ONLOAD"),
        ] {
            assert_eq!(derive_paragraph_name(input, "onLoad"), expect, "{input}");
        }
    }

    /// A COBOL word may not begin or end with a hyphen, and runs collapse.
    #[test]
    fn hyphen_runs_collapse_and_the_ends_are_trimmed() {
        assert_eq!(derive_paragraph_name("  FORM  ", "onLoad"), "FORM--ONLOAD");
        assert_eq!(derive_paragraph_name("A___B", "onLoad"), "A-B--ONLOAD");
    }

    /// Whatever the input, the two halves are joined by exactly the `--`
    /// separator the generator and the event dispatcher both look for.
    #[test]
    fn the_double_hyphen_separator_survives_sanitizing() {
        let n = derive_paragraph_name("MAIN FORM", "on Load");
        assert!(n.contains("--"), "{n}");
        assert_eq!(n.matches("--").count(), 1, "{n}");
    }
}

#[cfg(test)]
mod instances_tests_017 {
    use super::Form;

    /// WASM-017 R2 (Q-17a working reading): unset gives 1 for the main form
    /// and 4 for the others; a set value wins; the range is 1–64, refused
    /// naming the form.
    #[test]
    fn effective_instances_and_the_range_017() {
        let mut f = Form::new("ORDERS", "Orders", 400, 300);
        assert_eq!(f.effective_instances(true), 1);
        assert_eq!(f.effective_instances(false), 4);
        assert_eq!(f.instances_problem(), None);
        f.instances = Some(7);
        assert_eq!(f.effective_instances(true), 7);
        assert_eq!(f.effective_instances(false), 7);
        let mut refused = 0;
        for (n, ok) in [(0, false), (1, true), (64, true), (65, false)] {
            f.instances = Some(n);
            match f.instances_problem() {
                None => assert!(ok, "{n} must be refused"),
                Some(msg) => {
                    assert!(!ok, "{n} must be accepted");
                    assert!(msg.contains("ORDERS") && msg.contains(&n.to_string()), "{msg}");
                    refused += 1;
                }
            }
        }
        println!("instances: defaults 1/4, set 7 wins; 4 values checked, {refused} refused naming the form");
    }
}

/// WASM-004 T15: whether a layer is opaque is decided from its description (Q7), in the model.
#[cfg(test)]
pub(crate) mod layer_is_opaque_tests {
    use super::*;

    /// One layer per case: (what it is, the layer, the expected answer).
    pub(crate) fn cases() -> Vec<(&'static str, Layer, bool)> {
        let with = |f: &dyn Fn(&mut MenuPaneBackground)| {
            let mut l = Layer::new("POPUP");
            f(&mut l.backdrop);
            l
        };
        vec![
            ("opaque colour", with(&|b| b.color = "#203040".into()), true),
            ("opaque colour, alpha FF", with(&|b| b.color = "#203040FF".into()), true),
            ("colour with alpha 80", with(&|b| b.color = "#20304080".into()), false),
            ("a new layer (transparent)", Layer::new("POPUP"), false),
            ("Transparency 10 over an opaque colour", with(&|b| { b.color = "#203040".into(); b.transparency = 10; }), false),
            ("both gradient stops opaque", with(&|b| { b.color = "#00000000".into(); b.gradient_enabled = true; b.gradient_start_color = "#FF0000".into(); b.gradient_end_color = "#0000FFFF".into(); }), true),
            ("one gradient stop translucent", with(&|b| { b.color = "#203040".into(); b.gradient_enabled = true; b.gradient_start_color = "#FF0000".into(); b.gradient_end_color = "#0000FF7F".into(); }), false),
            ("an image over a transparent colour", with(&|b| { b.color = "#00000000".into(); b.image = "Assets/photo.png".into(); }), false),
            ("an image over an opaque colour (the colour decides)", with(&|b| { b.color = "#203040".into(); b.image = "Assets/photo.png".into(); }), true),
            ("not a colour", with(&|b| b.color = "red".into()), false),
            ("non-ASCII text", with(&|b| b.color = "#é0é0é0".into()), false),
        ]
    }

    #[test]
    fn layer_is_opaque_from_its_description() {
        for (what, layer, expected) in cases() {
            println!("{what:<52} {}", layer.is_opaque());
            assert_eq!(layer.is_opaque(), expected, "{what}");
        }
        assert_eq!(hex_alpha("#11223344"), Some(0x44));
        assert_eq!(hex_alpha("112233"), Some(255));
        assert_eq!(hex_alpha("#112233ZZ"), Some(255), "an unreadable alpha pair is full alpha, as the painter reads it");
        assert_eq!(hex_alpha("#1122"), None);
    }
}
