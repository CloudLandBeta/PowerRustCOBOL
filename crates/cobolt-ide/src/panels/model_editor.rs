// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The model editor (spec 117 T50): a semantic model, `insights/models/<name>.csem`, edited as what it holds —
//! its dimensions, measures, joins, row policies and column policies — instead of as TOML.
//!
//! - Tables and columns are picked from the project's data sources, so a field names what exists.
//! - What the model's own check and the check across files ([`insight_model::refusals`]) say of the draft shows
//!   as it is typed, and Save waits until there is nothing to say: the same rule `model_apply_patch` keeps.
//! - Save writes through [`insight_model::save`], the one way a model file is changed: the file's leading
//!   comment stays, and nothing is written when the draft is what the file holds.
//! - The file is watched: a change on disk (a text tab, an agent, git) reloads a clean editor and is reported
//!   to one with unsaved changes.
//!
//! [`insight_model::refusals`]: cobolt_project_tools::insight_model::refusals
//! [`insight_model::save`]: cobolt_project_tools::insight_model::save

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use cobolt_insight::model::{
    Aggregation, Better, ColumnAction, ColumnPolicy, ColumnType, DataSource, Dimension, JoinType, Measure, ModelJoin, RowPolicy, SemanticModel,
    ValueFormat,
};
use cobolt_project_tools::insight_model;
use cobolt_project_tools::root::ProjectRoot;
use egui::{RichText, Ui};

use crate::ui_text::{ide, idef};

/// How often the file and the data sources are looked at again.
const WATCH_EVERY: Duration = Duration::from_secs(2);

/// What the editor asks of the IDE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelEditorAction {
    None,
    /// Write the draft ([`ModelEditor::save`]).
    Save,
    /// Open the file in a text tab instead.
    EditAsText,
    /// Close the editor (unsaved changes are dropped: Close is offered only when there are none, or confirmed).
    Close,
}

/// A row's move or removal, done after the rows are drawn.
#[derive(Clone, Copy)]
enum RowOp {
    Up(usize),
    Down(usize),
    Remove(usize),
}

/// The sections, as the file holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Dimensions,
    Measures,
    Joins,
    RowPolicies,
    ColumnPolicies,
}

pub struct ModelEditor {
    /// The file, as the IDE spells it.
    pub path: PathBuf,
    /// The file under the project (`insights/models/sales.csem`).
    pub rel: String,
    root: ProjectRoot,
    /// What the file holds.
    saved: SemanticModel,
    /// What is being edited.
    pub draft: SemanticModel,
    sources: Vec<DataSource>,
    /// Data sources that cannot be read.
    source_problems: Vec<String>,
    /// The insights that read this model.
    readers: Vec<String>,
    /// Why the draft may not be saved, for [`Self::checked`].
    problems: Vec<String>,
    checked: Option<SemanticModel>,
    /// The file's time when it was read.
    modified: Option<SystemTime>,
    watched_at: Instant,
    /// The file changed on disk while there were unsaved changes.
    pub changed_on_disk: bool,
    /// The last thing done, or why it could not be.
    pub status: Option<(String, bool)>,
    /// What a list's box holds while it is typed in (`area, terr`), by row.
    lists: HashMap<String, String>,
    /// Close was asked with unsaved changes: the confirmation is showing.
    confirm_close: bool,
}

/// The file's modification time.
fn mtime(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl ModelEditor {
    /// The editor for the model file `path` of the project at `root`; `Err` when the file does not read as a
    /// model (the IDE opens it as text then, so it can be mended).
    pub fn open(root: ProjectRoot, path: PathBuf, rel: String) -> Result<Self, String> {
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{rel}: {e}"))?;
        let model = SemanticModel::from_toml(&text).map_err(|e| format!("{rel}: {e}"))?;
        let mut ed = ModelEditor {
            modified: mtime(&path),
            path,
            rel,
            root,
            saved: model.clone(),
            draft: model,
            sources: Vec::new(),
            source_problems: Vec::new(),
            readers: Vec::new(),
            problems: Vec::new(),
            checked: None,
            watched_at: Instant::now(),
            changed_on_disk: false,
            status: None,
            lists: HashMap::new(),
            confirm_close: false,
        };
        ed.read_project();
        Ok(ed)
    }

    /// The draft differs from the file.
    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    /// Why the draft may not be saved now; empty when it may.
    pub fn problems(&mut self) -> &[String] {
        if self.checked.as_ref() != Some(&self.draft) {
            self.problems = insight_model::refusals(&self.draft, &self.sources);
            self.checked = Some(self.draft.clone());
        }
        &self.problems
    }

    fn read_project(&mut self) {
        match insight_model::project_sources(&self.root) {
            Ok((sources, problems)) => {
                if sources != self.sources {
                    self.checked = None;
                }
                self.sources = sources;
                self.source_problems = problems;
            }
            Err(e) => self.source_problems = vec![e],
        }
        self.readers = insight_model::readers(&self.root, &self.rel).unwrap_or_default();
    }

    /// Reads the file again, dropping the draft.
    pub fn reload(&mut self) {
        match std::fs::read_to_string(&self.path).map_err(|e| e.to_string()).and_then(|t| SemanticModel::from_toml(&t).map_err(|e| e.to_string())) {
            Ok(m) => {
                self.saved = m.clone();
                self.draft = m;
                self.lists.clear();
                self.changed_on_disk = false;
                self.modified = mtime(&self.path);
            }
            Err(e) => self.status = Some((idef("The file no longer reads as a model: {}", &[&e]), true)),
        }
    }

    /// Looks at the file and the data sources again, at most every [`WATCH_EVERY`].
    fn watch(&mut self) {
        if self.watched_at.elapsed() < WATCH_EVERY {
            return;
        }
        self.watched_at = Instant::now();
        self.read_project();
        let now = mtime(&self.path);
        if now != self.modified {
            if self.dirty() {
                self.changed_on_disk = true;
                self.modified = now;
            } else {
                self.reload();
            }
        }
    }

    /// Writes the draft. Answers what to say in Output.
    pub fn save(&mut self) -> Result<String, String> {
        let saved = insight_model::save(&self.root, &self.rel, &self.draft)?;
        self.saved = saved.model.clone();
        self.draft = saved.model;
        self.modified = mtime(&self.path);
        self.changed_on_disk = false;
        self.lists.clear();
        Ok(if saved.changed { idef("Saved model {}", &[&self.rel]) } else { idef("{} already holds this model", &[&self.rel]) })
    }

    fn tables(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.table.name.clone()).collect()
    }

    fn columns_of(&self, table: &str) -> Vec<String> {
        self.sources
            .iter()
            .find(|s| s.table.name.eq_ignore_ascii_case(table))
            .map(|s| s.table.columns.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default()
    }

    fn field_names(&self) -> Vec<String> {
        self.draft.dimensions.iter().map(|d| d.name.clone()).chain(self.draft.measures.iter().map(|m| m.name.clone())).collect()
    }

    /// A field over `table`.`column`, named after the column — after the table and the column when that is
    /// taken, as *New Model* names them.
    fn add_field(&mut self, table: &str, column: &str, kind: ColumnType, measure: bool) {
        let taken = self.field_names();
        let mut name = column.to_string();
        if taken.contains(&name) {
            let base = format!("{table}_{column}");
            name = base.clone();
            let mut n = 2;
            while taken.contains(&name) {
                name = format!("{base}_{n}");
                n += 1;
            }
        }
        let col = (name != column).then(|| column.to_string());
        let label = insight_model::label_for(column);
        if measure {
            let number = matches!(kind, ColumnType::Integer | ColumnType::Decimal);
            self.draft.measures.push(Measure {
                name,
                label,
                table: table.to_string(),
                column: col,
                agg: if number { Aggregation::Sum } else { Aggregation::Count },
                format: if kind == ColumnType::Decimal { ValueFormat::Dec } else { ValueFormat::Int },
                better: Better::Up,
                synonyms: Vec::new(),
            });
        } else {
            self.draft.dimensions.push(Dimension { name, label, table: table.to_string(), column: col, synonyms: Vec::new() });
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> ModelEditorAction {
        self.watch();
        let mut action = ModelEditorAction::None;
        let theme = crate::theme::active();
        let dirty = self.dirty();
        let problems = self.problems().to_vec();

        // ── Header ──────────────────────────────────────────────────────────
        ui.horizontal(|ui| {
            let mark = if dirty { "● " } else { "" };
            ui.heading(format!("{mark}{}", idef("Model — {}", &[&self.draft.name])));
            ui.label(RichText::new(&self.rel).color(theme.text_dim).small());
        });
        ui.horizontal_wrapped(|ui| {
            let save = ui.add_enabled(dirty && problems.is_empty(), egui::Button::new(ide("💾 Save")));
            let save = if problems.is_empty() { save.on_disabled_hover_text(ide("Nothing to save.")) } else { save.on_disabled_hover_text(ide("Mend what is listed below first.")) };
            if save.clicked() {
                action = ModelEditorAction::Save;
            }
            if ui.add_enabled(dirty, egui::Button::new(ide("↶ Revert"))).on_hover_text(ide("Drop the unsaved changes and read the file again.")).clicked() {
                self.reload();
                self.status = None;
            }
            let text = ui.add_enabled(!dirty, egui::Button::new(ide("📝 Edit as text")));
            if text.on_hover_text(ide("Open the .csem file in a text tab.")).on_disabled_hover_text(ide("Save or revert the changes first.")).clicked() {
                action = ModelEditorAction::EditAsText;
            }
            if ui.button(ide("✕ Close")).clicked() {
                if dirty {
                    self.confirm_close = true;
                } else {
                    action = ModelEditorAction::Close;
                }
            }
        });
        if self.confirm_close {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(theme.warn, ide("Close and drop the unsaved changes?"));
                if ui.button(ide("Drop them")).clicked() {
                    action = ModelEditorAction::Close;
                    self.confirm_close = false;
                }
                if ui.button(ide("Keep editing")).clicked() {
                    self.confirm_close = false;
                }
            });
        }
        if self.changed_on_disk {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(theme.warn, ide("⚠ The file changed on disk. Saving writes over that change."));
                if ui.button(ide("Reload from disk")).clicked() {
                    self.reload();
                }
            });
        }
        if let Some((text, error)) = &self.status {
            ui.colored_label(if *error { theme.error } else { theme.text_dim }, text);
        }
        let readers = if self.readers.is_empty() { ide("No insight reads this model yet.").to_string() } else { idef("Read by: {}", &[&self.readers.join(", ")]) };
        ui.label(RichText::new(readers).color(theme.text_dim).small())
            .on_hover_text(ide("Insights name the fields by their names: renaming or removing a field breaks the queries that use it."));
        for p in problems.iter().chain(&self.source_problems) {
            ui.colored_label(theme.warn, format!("⚠ {p}"));
        }
        ui.add_space(6.0);

        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            self.dimensions(ui);
            self.measures(ui);
            self.joins(ui);
            self.row_policies(ui);
            self.column_policies(ui);
        });
        action
    }

    /// A section's header, and its body when open.
    fn section(ui: &mut Ui, which: Section, title: &str, count: usize, body: impl FnOnce(&mut Ui)) {
        egui::CollapsingHeader::new(RichText::new(format!("{title} ({count})")).strong())
            .id_salt(("model_editor_section", which))
            .default_open(true)
            .show(ui, body);
    }

    /// The ↑ ↓ 🗑 of row `i` of `n`.
    fn row_buttons(ui: &mut Ui, i: usize, n: usize, op: &mut Option<RowOp>) {
        if ui.add_enabled(i > 0, egui::Button::new("↑").small()).on_hover_text(ide("Move up")).clicked() {
            *op = Some(RowOp::Up(i));
        }
        if ui.add_enabled(i + 1 < n, egui::Button::new("↓").small()).on_hover_text(ide("Move down")).clicked() {
            *op = Some(RowOp::Down(i));
        }
        if ui.small_button("🗑").on_hover_text(ide("Remove")).clicked() {
            *op = Some(RowOp::Remove(i));
        }
    }

    fn apply<T>(rows: &mut Vec<T>, op: Option<RowOp>) -> bool {
        match op {
            Some(RowOp::Up(i)) if i > 0 => rows.swap(i, i - 1),
            Some(RowOp::Down(i)) if i + 1 < rows.len() => rows.swap(i, i + 1),
            Some(RowOp::Remove(i)) if i < rows.len() => {
                rows.remove(i);
            }
            _ => return false,
        }
        true
    }

    /// The menu that adds a field over a data source's column.
    fn add_field_menu(&mut self, ui: &mut Ui, label: &str, measure: bool) {
        let used: Vec<(String, String)> = self
            .draft
            .dimensions
            .iter()
            .map(|d| (d.table.clone(), d.column.clone().unwrap_or(d.name.clone())))
            .chain(self.draft.measures.iter().map(|m| (m.table.clone(), m.column.clone().unwrap_or(m.name.clone()))))
            .collect();
        let mut pick: Option<(String, String, ColumnType)> = None;
        ui.menu_button(label, |ui| {
            if self.sources.is_empty() {
                ui.label(ide("The project has no data source yet."));
            }
            for s in &self.sources {
                let t = &s.table;
                ui.menu_button(format!("{}  ·  {}", t.name, s.name), |ui| {
                    for c in &t.columns {
                        let already = used.iter().any(|(ut, uc)| ut.eq_ignore_ascii_case(&t.name) && uc.eq_ignore_ascii_case(&c.name));
                        let text = if already { format!("{} ✓", c.name) } else { c.name.clone() };
                        if ui.button(text).on_hover_text(ide("Add a field over this column.")).clicked() {
                            pick = Some((t.name.clone(), c.name.clone(), c.kind));
                            ui.close();
                        }
                    }
                });
            }
        });
        if let Some((t, c, k)) = pick {
            self.add_field(&t, &c, k, measure);
        }
    }

    fn dimensions(&mut self, ui: &mut Ui) {
        let tables = self.tables();
        let n = self.draft.dimensions.len();
        let mut op = None;
        Self::section(ui, Section::Dimensions, ide("Dimensions"), n, |ui| {
            ui.label(RichText::new(ide("What rows are grouped by: a month, a region, a channel.")).small());
            egui::Grid::new("model_dimensions").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                for (h, tip) in [(ide("Name"), ide("The field's name in queries and visuals. Each name is used once in the model.")), (ide("Label"), ide("What people see: the field's title on visuals.")), (ide("Table"), ide("The table that holds the field, from the project's data sources.")), (ide("Column"), ide("The table's column the field reads. (same as name): the column is named like the field.")), (ide("Synonyms"), ide("Other words people use for this field, separated by commas. They are kept for asking questions in plain words; nothing uses them yet."))] {
                    header(ui, h, tip);
                }
                ui.end_row();
                for i in 0..n {
                    let columns = self.columns_of(&self.draft.dimensions[i].table);
                    let d = &mut self.draft.dimensions[i];
                    text_box(ui, 110.0, egui::TextEdit::singleline(&mut d.name));
                    text_box(ui, 130.0, egui::TextEdit::singleline(&mut d.label));
                    pick(ui, ("dim_table", i), 110.0, &tables, &mut d.table);
                    column_pick(ui, ("dim_column", i), &columns, &mut d.column);
                    list_edit(ui, &mut self.lists, format!("dim{i}.synonyms"), &mut d.synonyms, 180.0, ide("period, monthly"));
                    Self::row_buttons(ui, i, n, &mut op);
                    ui.end_row();
                }
            });
        });
        if Self::apply(&mut self.draft.dimensions, op) {
            self.lists.clear();
        }
        self.add_field_menu(ui, ide("+ Dimension"), false);
        ui.add_space(8.0);
    }

    fn measures(&mut self, ui: &mut Ui) {
        let tables = self.tables();
        let n = self.draft.measures.len();
        let mut op = None;
        Self::section(ui, Section::Measures, ide("Measures"), n, |ui| {
            ui.label(RichText::new(ide("What is added up: revenue, orders, satisfaction.")).small());
            egui::Grid::new("model_measures").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                for (h, tip) in [
                    (ide("Name"), ide("The field's name in queries and visuals. Each name is used once in the model.")),
                    (ide("Label"), ide("What people see: the field's title on visuals.")),
                    (ide("Table"), ide("The table that holds the field, from the project's data sources.")),
                    (ide("Column"), ide("The table's column the field reads. (same as name): the column is named like the field.")),
                    (ide("Aggregation"), ide("How the measure is added up: Sum, Average, Minimum, Maximum or Count. A visual uses it unless the visual picks another.")),
                    (ide("Format"), ide("How values are shown: Money in the viewer's currency, a whole number, a decimal, or a ratio shown as a percentage.")),
                    (ide("Better when"), ide("Which way is good for this measure: ↑ Higher for revenue, ↓ Lower for cost, so a rise in cost counts as bad news.")),
                    (ide("Synonyms"), ide("Other words people use for this field, separated by commas. They are kept for asking questions in plain words; nothing uses them yet.")),
                ] {
                    header(ui, h, tip);
                }
                ui.end_row();
                for i in 0..n {
                    let columns = self.columns_of(&self.draft.measures[i].table);
                    let m = &mut self.draft.measures[i];
                    text_box(ui, 100.0, egui::TextEdit::singleline(&mut m.name));
                    text_box(ui, 120.0, egui::TextEdit::singleline(&mut m.label));
                    pick(ui, ("measure_table", i), 100.0, &tables, &mut m.table);
                    column_pick(ui, ("measure_column", i), &columns, &mut m.column);
                    choice(
                        ui,
                        ("measure_agg", i),
                        &mut m.agg,
                        &[(Aggregation::Sum, ide("Sum")), (Aggregation::Avg, ide("Average")), (Aggregation::Min, ide("Minimum")), (Aggregation::Max, ide("Maximum")), (Aggregation::Count, ide("Count"))],
                    );
                    choice(
                        ui,
                        ("measure_format", i),
                        &mut m.format,
                        &[(ValueFormat::Money, ide("Money")), (ValueFormat::Int, ide("Whole number")), (ValueFormat::Dec, ide("Decimal")), (ValueFormat::Percent, ide("Percentage"))],
                    );
                    choice(ui, ("measure_better", i), &mut m.better, &[(Better::Up, ide("↑ Higher")), (Better::Down, ide("↓ Lower"))]);
                    list_edit(ui, &mut self.lists, format!("measure{i}.synonyms"), &mut m.synonyms, 160.0, ide("sales, turnover"));
                    Self::row_buttons(ui, i, n, &mut op);
                    ui.end_row();
                }
            });
        });
        if Self::apply(&mut self.draft.measures, op) {
            self.lists.clear();
        }
        self.add_field_menu(ui, ide("+ Measure"), true);
        ui.add_space(8.0);
    }

    fn joins(&mut self, ui: &mut Ui) {
        let tables = self.tables();
        let n = self.draft.joins.len();
        let mut op = None;
        Self::section(ui, Section::Joins, ide("Joins"), n, |ui| {
            ui.label(RichText::new(ide("How two tables match, so a visual can show fields of both.")).small());
            egui::Grid::new("model_joins").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                for (h, tip) in [
                    (ide("Left table"), ide("The table whose rows the join starts from.")),
                    (ide("Right table"), ide("The table matched to the left one.")),
                    (ide("Kind"), ide("Inner keeps only the rows that match in both tables. Left keeps every row of the left table, with blanks where nothing matches.")),
                    (ide("Matching columns"), ide("Pairs of columns that must hold the same value: the left table's column = the right table's column.")),
                ] {
                    header(ui, h, tip);
                }
                ui.end_row();
                for i in 0..n {
                    let left_cols = self.columns_of(&self.draft.joins[i].left);
                    let right_cols = self.columns_of(&self.draft.joins[i].right);
                    let j = &mut self.draft.joins[i];
                    pick(ui, ("join_left", i), 110.0, &tables, &mut j.left);
                    pick(ui, ("join_right", i), 110.0, &tables, &mut j.right);
                    choice(ui, ("join_kind", i), &mut j.kind, &[(JoinType::Inner, ide("Inner")), (JoinType::Left, ide("Left (keeps unmatched rows)"))]);
                    ui.vertical(|ui| {
                        let mut gone = None;
                        for (k, (l, r)) in j.on.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                pick(ui, ("join_on_left", i, k), 110.0, &left_cols, l);
                                ui.label("=");
                                pick(ui, ("join_on_right", i, k), 110.0, &right_cols, r);
                                if ui.small_button("✕").on_hover_text(ide("Remove this pair")).clicked() {
                                    gone = Some(k);
                                }
                            });
                        }
                        if let Some(k) = gone {
                            j.on.remove(k);
                        }
                        if ui.small_button(ide("+ Pair")).on_hover_text(ide("Match one more column of each table.")).clicked() {
                            let common = left_cols.iter().find(|c| right_cols.contains(c)).cloned();
                            let l = common.clone().or_else(|| left_cols.first().cloned()).unwrap_or_default();
                            let r = common.or_else(|| right_cols.first().cloned()).unwrap_or_default();
                            j.on.push((l, r));
                        }
                    });
                    Self::row_buttons(ui, i, n, &mut op);
                    ui.end_row();
                }
            });
        });
        Self::apply(&mut self.draft.joins, op);
        if ui.button(ide("+ Join")).clicked() {
            let left = tables.first().cloned().unwrap_or_default();
            let right = tables.iter().find(|t| **t != left).cloned().unwrap_or_default();
            let (lc, rc) = (self.columns_of(&left), self.columns_of(&right));
            let on: Vec<(String, String)> = lc.iter().find(|c| rc.contains(c)).map(|c| vec![(c.clone(), c.clone())]).unwrap_or_default();
            self.draft.joins.push(ModelJoin { left, right, on, kind: JoinType::Inner });
        }
        ui.add_space(8.0);
    }

    fn row_policies(&mut self, ui: &mut Ui) {
        let tables = self.tables();
        let n = self.draft.row_policies.len();
        let mut op = None;
        Self::section(ui, Section::RowPolicies, ide("Row policies"), n, |ui| {
            ui.label(RichText::new(ide("Each person sees only the rows whose column holds a value of their claim.")).small());
            egui::Grid::new("model_row_policies").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                for (h, tip) in [
                    (ide("Table"), ide("The table whose rows this policy limits.")),
                    (ide("Column"), ide("The column compared with the person's claim: a row shows only when its value is one the claim lists.")),
                    (ide("Claim"), ide("The claim of the person's sign-in identity that lists the values they may see, such as regions. A person without it sees no rows.")),
                    (ide("Value for every row"), ide("A claim value that means every row, such as * for leadership. Empty: none.")),
                ] {
                    header(ui, h, tip);
                }
                ui.end_row();
                for i in 0..n {
                    let columns = self.columns_of(&self.draft.row_policies[i].table);
                    let p = &mut self.draft.row_policies[i];
                    pick(ui, ("row_table", i), 110.0, &tables, &mut p.table);
                    pick(ui, ("row_column", i), 120.0, &columns, &mut p.column);
                    text_box(ui, 110.0, egui::TextEdit::singleline(&mut p.claim).hint_text("regions"));
                    let mut all = p.all_rows.clone().unwrap_or_default();
                    let r = text_box(ui, 60.0, egui::TextEdit::singleline(&mut all).hint_text("*"));
                    if r.on_hover_text(ide("A claim value that means every row, such as * for leadership. Empty: none.")).changed() {
                        p.all_rows = (!all.is_empty()).then_some(all);
                    }
                    Self::row_buttons(ui, i, n, &mut op);
                    ui.end_row();
                }
            });
        });
        Self::apply(&mut self.draft.row_policies, op);
        if ui.button(ide("+ Row policy")).clicked() {
            let table = tables.first().cloned().unwrap_or_default();
            let column = self.columns_of(&table).first().cloned().unwrap_or_default();
            self.draft.row_policies.push(RowPolicy { table, column, claim: String::new(), all_rows: None });
        }
        ui.add_space(8.0);
    }

    fn column_policies(&mut self, ui: &mut Ui) {
        let fields = self.field_names();
        let n = self.draft.column_policies.len();
        let mut op = None;
        Self::section(ui, Section::ColumnPolicies, ide("Column policies"), n, |ui| {
            ui.label(RichText::new(ide("Fields hidden or blanked for some groups of people.")).small());
            egui::Grid::new("model_column_policies").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                for (h, tip) in [
                    (ide("Fields"), ide("The dimensions and measures this policy hides or blanks.")),
                    (ide("Groups denied"), ide("The sign-in groups that may not see these fields, separated by commas.")),
                    (ide("Action"), ide("Hide removes the fields: visuals show Restricted and the agent is not told they exist. Mask keeps them with blank values.")),
                ] {
                    header(ui, h, tip);
                }
                ui.end_row();
                for i in 0..n {
                    let p = &mut self.draft.column_policies[i];
                    let shown = if p.fields.is_empty() { ide("(none)").to_string() } else { p.fields.join(", ") };
                    ui.menu_button(shown, |ui| {
                        for f in &fields {
                            let mut on = p.fields.contains(f);
                            if ui.checkbox(&mut on, f.as_str()).changed() {
                                if on {
                                    p.fields.push(f.clone());
                                } else {
                                    p.fields.retain(|x| x != f);
                                }
                            }
                        }
                    });
                    list_edit(ui, &mut self.lists, format!("colpol{i}.groups"), &mut p.deny_groups, 180.0, "analysts-ne");
                    choice(ui, ("colpol_action", i), &mut p.action, &[(ColumnAction::Hide, ide("Hide")), (ColumnAction::Mask, ide("Mask (blank values)"))]);
                    Self::row_buttons(ui, i, n, &mut op);
                    ui.end_row();
                }
            });
        });
        if Self::apply(&mut self.draft.column_policies, op) {
            self.lists.clear();
        }
        if ui.button(ide("+ Column policy")).clicked() {
            self.draft.column_policies.push(ColumnPolicy { fields: Vec::new(), deny_groups: Vec::new(), action: ColumnAction::Hide });
        }
    }
}

/// A combo of `options` for `value`; a value that is not one of them shows with ⚠.
fn pick(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, options: &[String], value: &mut String) {
    let known = options.iter().any(|o| o == value);
    let shown = if known || value.is_empty() { value.clone() } else { format!("{value} ⚠") };
    egui::ComboBox::from_id_salt(("model_editor", id)).width(width).selected_text(shown).show_ui(ui, |ui| {
        for o in options {
            ui.selectable_value(value, o.clone(), o.as_str());
        }
    });
}

/// A field's column: unset is the field's own name.
fn column_pick(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, columns: &[String], value: &mut Option<String>) {
    let same = ide("(same as name)");
    let shown = match value {
        None => same.to_string(),
        Some(c) if columns.contains(c) => c.clone(),
        Some(c) => format!("{c} ⚠"),
    };
    egui::ComboBox::from_id_salt(("model_editor", id)).width(120.0).selected_text(shown).show_ui(ui, |ui| {
        ui.selectable_value(value, None, same);
        for c in columns {
            ui.selectable_value(value, Some(c.clone()), c.as_str());
        }
    });
}

/// A combo of the named choices of an enum.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, options: &[(T, &str)]) {
    let shown = options.iter().find(|(v, _)| v == value).map(|(_, t)| *t).unwrap_or_default();
    egui::ComboBox::from_id_salt(("model_editor", id)).selected_text(shown).show_ui(ui, |ui| {
        for (v, t) in options {
            ui.selectable_value(value, *v, *t);
        }
    });
}

/// A column's header, with what the column means when the pointer rests on it.
fn header(ui: &mut Ui, text: &str, tip: &str) {
    ui.label(RichText::new(text).strong()).on_hover_cursor(egui::CursorIcon::Help).on_hover_text(tip);
}

/// A one-line box exactly `width` wide. A box added with only a desired width is cut to what the grid
/// measured for its column the frame before, so the first frame's narrow column would stick.
fn text_box(ui: &mut Ui, width: f32, edit: egui::TextEdit<'_>) -> egui::Response {
    ui.add_sized([width, ui.spacing().interact_size.y], edit)
}

/// The words of a comma-separated list.
fn split(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// A list typed as words separated by commas. What the box holds is kept while it still says the list, so a
/// comma being typed is not taken away.
fn list_edit(ui: &mut Ui, boxes: &mut HashMap<String, String>, key: String, list: &mut Vec<String>, width: f32, hint: &str) {
    let text = boxes.entry(key).or_insert_with(|| list.join(", "));
    if split(text) != *list {
        *text = list.join(", ");
    }
    if text_box(ui, width, egui::TextEdit::singleline(text).hint_text(hint)).changed() {
        *list = split(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the PowerInsights example, so the tests may save.
    fn project() -> (tempfile::TempDir, ProjectRoot, PathBuf) {
        let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights");
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("PowerInsights");
        copy_dir(&from, &to);
        let manifest = to.join("PowerInsights.project.toml");
        let root = ProjectRoot::open(&manifest).unwrap();
        let path = to.join("insights/models/sales.csem");
        (dir, root, path)
    }

    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            let name = e.file_name();
            if name == "target" || name == "dist" || name == "generated" {
                continue;
            }
            if p.is_dir() {
                copy_dir(&p, &to.join(&name));
            } else {
                std::fs::copy(&p, to.join(&name)).unwrap();
            }
        }
    }

    #[test]
    fn a_draft_saves_only_when_it_checks_and_keeps_the_files_comment() {
        let (_dir, root, path) = project();
        let mut ed = ModelEditor::open(root, path.clone(), "insights/models/sales.csem".into()).unwrap();
        assert!(!ed.dirty());
        assert!(ed.problems().is_empty(), "the example model checks: {:?}", ed.problems);
        assert!(ed.readers.iter().any(|r| r == "sales-performance-2026"), "{:?}", ed.readers);

        // A table no data source has: listed, and Save refused.
        ed.draft.dimensions[0].table = "payroll".into();
        assert!(ed.dirty());
        assert!(ed.problems().iter().any(|p| p.contains("payroll")), "{:?}", ed.problems);
        assert!(ed.save().is_err());
        // A name used twice: the model's own check.
        ed.reload();
        let first = ed.draft.dimensions[0].name.clone();
        ed.draft.dimensions[1].name = first;
        assert!(ed.problems().iter().any(|p| p.contains("already the name")), "{:?}", ed.problems);

        // A field over a column, named after table and column when the column's name is taken.
        ed.reload();
        ed.add_field("customers", "region", ColumnType::Text, false);
        let added = ed.draft.dimensions.last().unwrap().clone();
        assert_eq!((added.name.as_str(), added.column.as_deref(), added.label.as_str()), ("customers_region", Some("region"), "Region"));
        ed.draft.measures[0].synonyms.push("income".into());
        assert!(ed.problems().is_empty(), "{:?}", ed.problems);
        let said = ed.save().unwrap();
        assert!(said.contains("sales.csem"), "{said}");
        assert!(!ed.dirty());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# SPDX-License-Identifier: Apache-2.0\n"), "the leading comment stays: {text}");
        let back = SemanticModel::from_toml(&text).unwrap();
        assert!(back.dimensions.iter().any(|d| d.name == "customers_region"));
        assert!(back.measures[0].synonyms.contains(&"income".to_string()));

        // Saving what the file holds writes nothing.
        let before = mtime(&path);
        std::thread::sleep(Duration::from_millis(20));
        assert!(ed.save().unwrap().contains("already holds"));
        assert_eq!(mtime(&path), before);
    }

    #[test]
    fn a_change_on_disk_reloads_a_clean_editor_and_is_reported_to_a_dirty_one() {
        let (_dir, root, path) = project();
        let mut ed = ModelEditor::open(root, path.clone(), "insights/models/sales.csem".into()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&path, text.replacen("\"Month\"", "\"Period\"", 1)).unwrap();
        ed.watched_at = Instant::now() - WATCH_EVERY;
        ed.watch();
        assert_eq!(ed.draft.dimensions[0].label, "Period", "a clean editor follows the file");
        ed.draft.dimensions[0].label = "Mine".into();
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&path, &text).unwrap();
        ed.watched_at = Instant::now() - WATCH_EVERY;
        ed.watch();
        assert!(ed.changed_on_disk && ed.draft.dimensions[0].label == "Mine", "unsaved changes are kept and the change is said");
    }

    #[test]
    fn a_list_box_keeps_a_comma_being_typed() {
        assert_eq!(split(" area, territory ,, "), ["area", "territory"]);
        assert_eq!(split("area, "), ["area"]);
    }

    #[test]
    fn the_editor_draws_its_sections_in_every_language() {
        let (_dir, root, path) = project();
        use crate::i18n::Language::{English, Japanese};
        let draw = |lang| {
            crate::ui_text::probe::texts(lang, &|| ModelEditor::open(root.clone(), path.clone(), "insights/models/sales.csem".into()).unwrap(), &|ed, ui, _tr| {
                let _ = ed.show(ui);
            })
        };
        let t = draw(English);
        for want in ["Dimensions (5)", "Measures (5)", "Joins (2)", "Row policies (1)", "Column policies (1)", "Month", "customers", "cost, margin", "↓ Lower"] {
            assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
        }
        let j = draw(Japanese);
        assert!(!j.iter().any(|x| x == "Dimensions (5)"), "the headings are translated: {j:?}");
        let english: Vec<&String> = j.iter().filter(|x| crate::ui_text::probe::is_word(x) && t.contains(x) && !x.starts_with("Model — ")).collect();
        let allowed = |x: &str| ["Month", "Quarter", "Channel", "Region", "Segment", "Revenue", "Cost", "Margin", "Orders", "CSAT"].contains(&x) || x.contains(',') || x.contains('/') || x == "sales channel";
        let left: Vec<_> = english.into_iter().filter(|x| !allowed(x)).collect();
        assert!(left.is_empty(), "words left in English: {left:?}");
    }
}
