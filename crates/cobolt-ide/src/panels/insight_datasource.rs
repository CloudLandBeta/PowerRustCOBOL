// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Add Data Source…** (spec 117 §6, R1, A1, A2; T29): the wizard a project's *Visual Insights*
//! category opens.
//!
//! Pick the kind (SQL, indexed file, CSV file), then where the rows come from: one of the
//! project's SQL Connections and one of its tables, a `.cidx`, or a CSV file. The wizard reads what
//! the source offers and its first rows; choose the columns, their names, types and keys, and
//! *Add*. Reading happens on a worker thread, so a slow database never stops the IDE.
//!
//! The wizard decides nothing about files: finding, previewing and writing are
//! `cobolt_project_tools::insight_source`, which the agent tools share. *Add* answers a
//! [`WizardRequest::Add`] that the app writes through its UI-thread host. No credential is typed
//! here or written anywhere: a SQL source names a connection, whose user and password stay in the
//! IDE's key store.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

use cobolt_insight::model::{ColumnType, DataSource, SourceKind};
use cobolt_project_tools::insight_source::{self as src, Choice, Found, Origin, Pick, Preview};
use cobolt_project_tools::ProjectRoot;

use crate::i18n::Tr;

/// The window's first size; then it keeps the size the grip gives it.
pub const WIZARD_SEED: [f32; 2] = [760.0, 560.0];

/// What the wizard asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WizardRequest {
    None,
    Close,
    Add(Box<DataSource>),
}

/// A worker's answer.
enum Job {
    Tables(Result<Vec<String>, String>),
    Columns(Result<(Vec<Found>, Preview), String>),
    Preview(Result<Preview, String>),
}

/// The SQL credentials the IDE holds, by environment variable name (`<APP>_<CONN>_USER`…): what a
/// built application would read from its environment. They stay in memory and reach only the
/// database driver.
pub type Credentials = HashMap<String, String>;

pub struct DataSourceWizard {
    root: ProjectRoot,
    credentials: Credentials,
    /// The project's source names, for a free default name.
    taken: Vec<String>,
    pub kind: SourceKind,
    pub connections: Vec<String>,
    pub connection: String,
    pub tables: Vec<String>,
    pub table: String,
    pub cidx_files: Vec<String>,
    pub cidx: String,
    pub csv_files: Vec<String>,
    pub csv: String,
    pub delimiter: char,
    pub header: bool,
    /// The columns found, with what was chosen for each.
    pub picks: Vec<Pick>,
    pub name: String,
    pub logical: String,
    pub preview: Option<Preview>,
    pub error: Option<String>,
    pub problems: Vec<String>,
    pending: Option<Receiver<Job>>,
}

impl DataSourceWizard {
    /// A wizard for the project at `root`, offering its SQL Connections `connections`.
    pub fn new(root: ProjectRoot, connections: Vec<String>, credentials: Credentials, taken: Vec<String>) -> Self {
        let (cidx_files, csv_files) = src::local_files(root.dir());
        let kind = if connections.is_empty() && !cidx_files.is_empty() { SourceKind::Indexed } else { SourceKind::Sql };
        DataSourceWizard {
            root,
            credentials,
            taken,
            kind,
            connection: connections.first().cloned().unwrap_or_default(),
            connections,
            tables: Vec::new(),
            table: String::new(),
            cidx_files,
            cidx: String::new(),
            csv_files,
            csv: String::new(),
            delimiter: ',',
            header: true,
            picks: Vec::new(),
            name: String::new(),
            logical: String::new(),
            preview: None,
            error: None,
            problems: Vec::new(),
            pending: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    fn origin(&self) -> Option<Origin> {
        match self.kind {
            SourceKind::Sql if !self.table.is_empty() => Some(Origin::Sql { connection: self.connection.clone(), table: self.table.clone() }),
            SourceKind::Indexed if !self.cidx.is_empty() => Some(Origin::Indexed { cidx: self.cidx.clone() }),
            SourceKind::Csv if !self.csv.is_empty() => Some(Origin::Csv { path: self.csv.clone(), delimiter: self.delimiter, header: self.header }),
            _ => None,
        }
    }

    /// What *Add* would write.
    pub fn choice(&self) -> Option<Choice> {
        Some(Choice { name: self.name.trim().to_string(), table: self.logical.trim().to_string(), origin: self.origin()?, picks: self.picks.clone() })
    }

    fn clear_found(&mut self) {
        self.picks.clear();
        self.preview = None;
        self.error = None;
        self.problems.clear();
    }

    fn env(&self) -> impl Fn(&str) -> Option<String> + Send + 'static {
        let creds = self.credentials.clone();
        move |k: &str| creds.get(k).cloned().or_else(|| cobolt_runtime::esql::catalog::process_env(k))
    }

    fn run(&mut self, work: impl FnOnce() -> Job + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.pending = Some(rx);
        self.error = None;
    }

    /// Read the connection's tables.
    pub fn connect(&mut self) {
        self.tables.clear();
        self.table.clear();
        self.clear_found();
        let (root, connection, env) = (self.root.clone(), self.connection.clone(), self.env());
        self.run(move || Job::Tables(src::sql_target(&root, &connection, &env).and_then(|t| src::sql_tables(&t))));
    }

    /// Read what the chosen table or file offers, and its first rows.
    pub fn read_columns(&mut self) {
        self.clear_found();
        let root = self.root.clone();
        match self.origin() {
            Some(Origin::Sql { connection, table }) => {
                let env = self.env();
                self.run(move || {
                    Job::Columns(src::sql_target(&root, &connection, &env).and_then(|t| {
                        let found = src::sql_columns(&t, &table)?;
                        let preview = src::sql_preview(&t, &table, &found)?;
                        Ok((found, preview))
                    }))
                });
            }
            Some(Origin::Indexed { cidx }) => self.run(move || {
                Job::Columns(src::indexed_columns(root.dir(), &cidx).and_then(|found| {
                    let preview = src::indexed_preview(root.dir(), &cidx, &found)?;
                    Ok((found, preview))
                }))
            }),
            Some(Origin::Csv { path, delimiter, header }) => self.run(move || Job::Columns(src::csv_columns(root.dir(), &path, delimiter, header))),
            None => {}
        }
    }

    /// *Test*: read the chosen columns' first rows again.
    pub fn test(&mut self) {
        let chosen: Vec<Found> = self.picks.iter().filter(|p| p.include).map(|p| p.found.clone()).collect();
        let root = self.root.clone();
        match self.origin() {
            Some(Origin::Sql { connection, table }) => {
                let env = self.env();
                self.run(move || Job::Preview(src::sql_target(&root, &connection, &env).and_then(|t| src::sql_preview(&t, &table, &chosen))));
            }
            Some(Origin::Indexed { cidx }) => self.run(move || Job::Preview(src::indexed_preview(root.dir(), &cidx, &chosen))),
            Some(Origin::Csv { path, delimiter, header }) => self.run(move || {
                Job::Preview(src::csv_columns(root.dir(), &path, delimiter, header).map(|(found, all)| {
                    let at: Vec<usize> = chosen.iter().filter_map(|c| found.iter().position(|f| f.from == c.from && f.name == c.name).or_else(|| found.iter().position(|f| f.from == c.from))).collect();
                    Preview { columns: chosen.iter().map(|c| c.name.clone()).collect(), rows: all.rows.iter().map(|r| at.iter().map(|&i| r.get(i).cloned().unwrap_or_default()).collect()).collect() }
                }))
            }),
            None => {}
        }
    }

    /// Take a worker's answer, if one came. Answers whether one did.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else { return false };
        let Ok(job) = rx.try_recv() else { return false };
        self.pending = None;
        match job {
            Job::Tables(Ok(tables)) => {
                self.table = tables.first().cloned().unwrap_or_default();
                self.tables = tables;
                if !self.table.is_empty() {
                    self.read_columns();
                }
            }
            Job::Columns(Ok((found, preview))) => {
                let hint = match self.origin() {
                    Some(Origin::Sql { table, .. }) => table,
                    Some(Origin::Indexed { cidx }) => cidx,
                    Some(Origin::Csv { path, .. }) => path,
                    None => String::new(),
                };
                self.name = self.free_name(&src::source_name(&hint));
                self.logical = src::logical_name(&src::source_name(&hint).to_ascii_lowercase(), "");
                self.picks = found.into_iter().map(Pick::new).collect();
                self.preview = Some(preview);
            }
            Job::Preview(Ok(preview)) => self.preview = Some(preview),
            Job::Tables(Err(e)) | Job::Columns(Err(e)) | Job::Preview(Err(e)) => self.error = Some(e),
        }
        true
    }

    /// `base`, or `base-2`, `base-3`… when the project has a source of that name.
    fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.taken.iter().any(|t| t.eq_ignore_ascii_case(n));
        if !taken(base) {
            return base.to_string();
        }
        (2..1000).map(|n| format!("{}-{n}", base.chars().take(26).collect::<String>().trim_end_matches('-'))).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
    }

    /// *Add*: the data source, or the problems that stop it.
    pub fn add(&mut self) -> Option<DataSource> {
        let choice = self.choice()?;
        match choice.source() {
            Ok(ds) => {
                self.problems.clear();
                Some(ds)
            }
            Err(p) => {
                self.problems = p;
                None
            }
        }
    }

    /// Draw the window; answers what the person asked for.
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> WizardRequest {
        if self.poll() {
            ctx.request_repaint();
        }
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut open = true;
        let mut asked = WizardRequest::None;
        egui::Window::new(tr.dsw_title)
            .id(egui::Id::new("insight_datasource_wizard"))
            .collapsible(false)
            .resizable(false) // the inner Resize box is the single size authority
            .open(&mut open)
            .show(ctx, |ui| {
                crate::app::resizable_tool_box(ui, "insight_datasource_resize", egui::Vec2::from(WIZARD_SEED), |ui| {
                    asked = self.body(ui, tr);
                });
            });
        if !open {
            return WizardRequest::Close;
        }
        asked
    }

    /// The window's body: what [`DataSourceWizard::show`] draws, and what the tests draw. It fills the box it is
    /// given and never asks for more: the header, the first rows and the buttons are panels of their own, and the
    /// columns take what is left, scrolling. An estimated height for them grew the window past the screen (the
    /// resize box keeps the largest content it has seen, and an estimate a few pixels short grows it every frame).
    pub fn body(&mut self, ui: &mut egui::Ui, tr: &Tr) -> WizardRequest {
        let mut asked = WizardRequest::None;
        let dim = crate::theme::active().text_dim;
        let warn = crate::theme::active().warn;
        let busy = self.busy();

        // The buttons, and what stops Add, at the foot.
        egui::Panel::bottom(ui.id().with("dsw_footer")).resizable(false).show_separator_line(false).frame(egui::Frame::NONE).show(ui, |ui| {
            for p in &self.problems {
                ui.label(egui::RichText::new(format!("• {p}")).color(warn).small());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = !self.picks.is_empty() && !busy;
                if btn(ui, ready, tr.dsw_test).clicked() {
                    self.test();
                }
                if btn(ui, ready, tr.dsw_add).clicked() {
                    if let Some(ds) = self.add() {
                        asked = WizardRequest::Add(Box::new(ds));
                    }
                }
                if btn(ui, true, tr.ins_btn_cancel).clicked() {
                    asked = WizardRequest::Close;
                }
            });
        });

        // Where the rows come from, and the source's names.
        egui::Panel::top(ui.id().with("dsw_header")).resizable(false).show_separator_line(false).frame(egui::Frame::NONE).show(ui, |ui| {
            // 1. The kind.
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr.dsw_kind).strong());
                for (kind, label) in [(SourceKind::Sql, tr.ins_kind_sql), (SourceKind::Indexed, tr.ins_kind_indexed), (SourceKind::Csv, tr.ins_kind_csv)] {
                    if ui.add_enabled(!busy, egui::RadioButton::new(self.kind == kind, label)).clicked() && self.kind != kind {
                        self.kind = kind;
                        self.clear_found();
                    }
                }
            });
            ui.add_space(4.0);

            // 2. Where the rows come from.
            match self.kind {
                SourceKind::Sql => {
                    if self.connections.is_empty() {
                        ui.label(egui::RichText::new(tr.dsw_no_connections).color(dim));
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(tr.dsw_connection);
                            let before = self.connection.clone();
                            egui::ComboBox::from_id_salt("dsw_connection").selected_text(&self.connection).show_ui(ui, |ui| {
                                for c in self.connections.clone() {
                                    ui.selectable_value(&mut self.connection, c.clone(), c);
                                }
                            });
                            if before != self.connection {
                                self.tables.clear();
                                self.table.clear();
                                self.clear_found();
                            }
                            if btn(ui, !busy, tr.dsw_connect).clicked() {
                                self.connect();
                            }
                        });
                        if !self.tables.is_empty() {
                            ui.horizontal(|ui| {
                                ui.label(tr.dsw_table);
                                let before = self.table.clone();
                                egui::ComboBox::from_id_salt("dsw_table").selected_text(&self.table).show_ui(ui, |ui| {
                                    for t in self.tables.clone() {
                                        ui.selectable_value(&mut self.table, t.clone(), t);
                                    }
                                });
                                if before != self.table && !busy {
                                    self.read_columns();
                                }
                            });
                        }
                    }
                }
                SourceKind::Indexed => {
                    if self.cidx_files.is_empty() {
                        ui.label(egui::RichText::new(tr.dsw_no_cidx).color(dim));
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(tr.dsw_cidx);
                            let before = self.cidx.clone();
                            egui::ComboBox::from_id_salt("dsw_cidx").selected_text(&self.cidx).show_ui(ui, |ui| {
                                for f in self.cidx_files.clone() {
                                    ui.selectable_value(&mut self.cidx, f.clone(), f);
                                }
                            });
                            if before != self.cidx && !busy {
                                self.read_columns();
                            }
                        });
                    }
                }
                SourceKind::Csv => {
                    if self.csv_files.is_empty() {
                        ui.label(egui::RichText::new(tr.dsw_no_csv).color(dim));
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(tr.dsw_csv);
                            let before = (self.csv.clone(), self.delimiter, self.header);
                            egui::ComboBox::from_id_salt("dsw_csv").selected_text(&self.csv).show_ui(ui, |ui| {
                                for f in self.csv_files.clone() {
                                    ui.selectable_value(&mut self.csv, f.clone(), f);
                                }
                            });
                            ui.label(tr.dsw_delimiter);
                            egui::ComboBox::from_id_salt("dsw_delimiter").width(60.0).selected_text(delimiter_text(self.delimiter)).show_ui(ui, |ui| {
                                for d in [',', ';', '\t', '|'] {
                                    ui.selectable_value(&mut self.delimiter, d, delimiter_text(d));
                                }
                            });
                            ui.checkbox(&mut self.header, tr.dsw_header);
                            if before != (self.csv.clone(), self.delimiter, self.header) && !self.csv.is_empty() && !busy {
                                self.read_columns();
                            }
                        });
                    }
                }
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new(tr.dsw_reading).color(dim));
                });
            }
            if let Some(e) = &self.error {
                ui.label(egui::RichText::new(e.as_str()).color(warn));
            }

            if !self.picks.is_empty() {
                ui.separator();
                egui::Grid::new("dsw_names").num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label(tr.dsw_name);
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(200.0));
                    ui.label(tr.dsw_logical);
                    ui.add(egui::TextEdit::singleline(&mut self.logical).desired_width(160.0));
                    ui.end_row();
                });
                ui.add_space(4.0);
            }
        });

        // The first rows, above the buttons.
        egui::Panel::bottom(ui.id().with("dsw_preview_panel")).resizable(false).show_separator_line(false).frame(egui::Frame::NONE).show(ui, |ui| {
            if let Some(pv) = &self.preview {
                ui.separator();
                ui.label(egui::RichText::new(tr.dsw_preview.replacen("{}", &pv.rows.len().to_string(), 1)).small().color(dim));
                egui::ScrollArea::both().id_salt("dsw_preview").max_height(150.0).show(ui, |ui| {
                    egui::Grid::new("dsw_preview_grid").striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
                        for c in &pv.columns {
                            ui.label(egui::RichText::new(c).small().strong());
                        }
                        ui.end_row();
                        for r in &pv.rows {
                            for v in r {
                                ui.label(egui::RichText::new(v).small().monospace());
                            }
                            ui.end_row();
                        }
                    });
                });
            }
        });

        // The columns: the rest of the window, scrolling however many there are.
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if !self.picks.is_empty() {
                egui::ScrollArea::both().id_salt("dsw_columns").auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("dsw_columns_grid").num_columns(6).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                        for h in [tr.dsw_col_use, tr.dsw_col_name, tr.dsw_col_from, tr.dsw_col_type, tr.dsw_col_key, tr.dsw_col_hidden] {
                            ui.label(egui::RichText::new(h).small().color(dim));
                        }
                        ui.end_row();
                        for (i, p) in self.picks.iter_mut().enumerate() {
                            ui.checkbox(&mut p.include, "");
                            ui.add_enabled(p.include, egui::TextEdit::singleline(&mut p.found.name).desired_width(140.0));
                            ui.label(egui::RichText::new(if p.found.from.is_empty() { format!("#{}", i + 1) } else { p.found.from.clone() }).small().color(dim));
                            egui::ComboBox::from_id_salt(("dsw_type", i)).width(90.0).selected_text(type_text(tr, p.found.kind)).show_ui(ui, |ui| {
                                for t in [ColumnType::Text, ColumnType::Integer, ColumnType::Decimal, ColumnType::Date, ColumnType::Boolean] {
                                    ui.selectable_value(&mut p.found.kind, t, type_text(tr, t));
                                }
                            });
                            ui.add_enabled(p.include, egui::Checkbox::without_text(&mut p.key));
                            ui.add_enabled(p.include, egui::Checkbox::without_text(&mut p.hidden));
                            ui.end_row();
                        }
                    });
                });
            }
        });
        asked
    }
}

/// A wizard button. Test builds note where it was drawn, under its text.
fn btn(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let r = ui.add_enabled(enabled, egui::Button::new(text));
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(egui::Id::new(("dsw_btn", text.to_string())), r.rect));
    r
}

fn delimiter_text(d: char) -> String {
    match d {
        '\t' => "Tab".to_string(),
        c => c.to_string(),
    }
}

fn type_text(tr: &Tr, t: ColumnType) -> &'static str {
    match t {
        ColumnType::Text => tr.dsw_type_text,
        ColumnType::Integer => tr.dsw_type_integer,
        ColumnType::Decimal => tr.dsw_type_decimal,
        ColumnType::Date => tr.dsw_type_date,
        ColumnType::Boolean => tr.dsw_type_boolean,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");

    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) || n.ends_with(".lck") {
                continue;
            }
            let to = dst.join(&n);
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }

    fn wait(w: &mut DataSourceWizard) {
        let t = std::time::Instant::now();
        while w.busy() {
            assert!(t.elapsed().as_secs() < 20, "the worker did not answer");
            w.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Click the button drawn with `text`, over three frames; answers what the body asked.
    fn click(w: &mut DataSourceWizard, text: &str) -> WizardRequest {
        let tr = crate::i18n::Language::English.tr();
        let ctx = egui::Context::default();
        let mut asked = WizardRequest::None;
        let mut frame = |w: &mut DataSourceWizard, events: Vec<egui::Event>, asked: &mut WizardRequest| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let r = w.body(ui, &tr);
                    if r != WizardRequest::None {
                        *asked = r;
                    }
                });
            })
            .textures_delta
            .clear();
        };
        // Two frames first: the window's panels take their sizes from the frame before, so a button settles on the
        // second.
        frame(w, vec![], &mut asked);
        frame(w, vec![], &mut asked);
        let rect: egui::Rect = ctx.data(|m| m.get_temp(egui::Id::new(("dsw_btn", text.to_string())))).unwrap_or_else(|| panic!("no button {text}"));
        let p = rect.center();
        let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(w, vec![egui::Event::PointerMoved(p), b(true)], &mut asked);
        frame(w, vec![b(false)], &mut asked);
        asked
    }

    /// The report: a table of many columns grew the window past the screen, frame after frame. However many columns a
    /// source has, the window keeps its size, inside the IDE's window, and the columns scroll.
    #[test]
    fn many_columns_scroll_and_the_window_keeps_its_size_inside_the_screen() {
        let dir = std::env::temp_dir().join(format!("prc-117-wide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(Path::new(EXAMPLE), &dir);
        let root = ProjectRoot::open(&dir).unwrap();
        let mut w = DataSourceWizard::new(root, vec!["LEDGER".into()], Credentials::new(), Vec::new());
        let tr = crate::i18n::Language::English.tr();
        assert_eq!(click(&mut w, tr.dsw_connect), WizardRequest::None);
        wait(&mut w);
        wait(&mut w);
        let one = w.picks.first().cloned().expect("the table's columns");
        w.picks = (0..80)
            .map(|i| {
                let mut p = one.clone();
                p.found.name = format!("COLUMN-{i}");
                p
            })
            .collect();
        let ctx = egui::Context::default();
        let screen = egui::vec2(1000.0, 700.0);
        let id = egui::Id::new("insight_datasource_wizard");
        let mut heights = Vec::new();
        for _ in 0..40 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)), ..Default::default() };
            ctx.run_ui(input, |ui| {
                let _ = w.show(ui.ctx(), &tr);
            })
            .textures_delta
            .clear();
            heights.push(ctx.memory(|m| m.area_rect(id)).expect("the window was drawn").height());
        }
        let last = *heights.last().unwrap();
        assert!(last <= screen.y, "the window is {last} high on a screen {} high: {heights:?}", screen.y);
        assert!(heights[10..].iter().all(|h| (h - last).abs() < 0.5), "the window keeps its size: {heights:?}");
        println!("80 columns: the window stays {last:.0} px high on a {:.0} px screen over 40 frames", screen.y);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T29: each kind through the wizard, as a person would: connect and pick, read, rename, Add.
    /// What *Add* answers is a source with no credential, and a name the project has not used.
    #[test]
    fn the_wizard_reads_each_kind_and_asks_to_add_it() {
        let dir = std::env::temp_dir().join(format!("prc-117-t29-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(Path::new(EXAMPLE), &dir);
        let root = ProjectRoot::open(&dir).unwrap();
        let taken = vec!["LEDGER".to_string(), "CUSTMAST".to_string(), "TARGETS".to_string(), "TICKETS".to_string()];
        let mut w = DataSourceWizard::new(root, vec!["LEDGER".into()], Credentials::new(), taken);
        assert_eq!(w.kind, SourceKind::Sql);
        assert_eq!(w.cidx_files, ["indexed/custmast.cidx"]);
        assert!(w.csv_files.contains(&"data/targets-2026.csv".to_string()));

        // SQL: Connect reads the tables, the first table's columns and rows follow.
        let tr = crate::i18n::Language::English.tr();
        assert_eq!(click(&mut w, tr.dsw_connect), WizardRequest::None);
        wait(&mut w);
        wait(&mut w);
        assert_eq!(w.table, "ledger", "{:?}", w.error);
        assert_eq!(w.name, "LEDGER-2", "a free name");
        assert!(!w.picks.is_empty() && w.preview.as_ref().is_some_and(|p| !p.rows.is_empty()));
        match click(&mut w, tr.dsw_add) {
            WizardRequest::Add(ds) => {
                assert_eq!((ds.name.as_str(), ds.kind, ds.connection.as_deref(), ds.table.from.as_deref()), ("LEDGER-2", SourceKind::Sql, Some("LEDGER"), Some("ledger")));
                assert!(!ds.to_toml().to_ascii_lowercase().contains("password"));
            }
            other => panic!("{other:?} {:?}", w.problems),
        }

        // Indexed: the .cidx's fields, a column left out, Test reads only the chosen ones.
        w.kind = SourceKind::Indexed;
        w.cidx = "indexed/custmast.cidx".into();
        w.read_columns();
        wait(&mut w);
        assert_eq!(w.picks.iter().map(|p| p.found.name.as_str()).collect::<Vec<_>>()[..3], ["cust_id", "region", "segment"]);
        assert!(w.picks[0].key, "the primary key is a join key");
        w.picks.iter_mut().skip(3).for_each(|p| p.include = false);
        assert_eq!(click(&mut w, tr.dsw_test), WizardRequest::None);
        wait(&mut w);
        assert_eq!(w.preview.as_ref().unwrap().columns, ["cust_id", "region", "segment"]);
        // A bad name stops Add, saying why.
        w.name = "custmast 2".into();
        assert_eq!(click(&mut w, tr.dsw_add), WizardRequest::None);
        assert!(w.problems.iter().any(|p| p.contains("not a data source's name")));
        w.name = "CUSTOMERS".into();
        assert!(matches!(click(&mut w, tr.dsw_add), WizardRequest::Add(ds) if ds.cidx.as_deref() == Some("indexed/custmast.cidx")));

        // CSV: the header's columns and their types.
        w.kind = SourceKind::Csv;
        w.csv = "data/targets-2026.csv".into();
        w.read_columns();
        wait(&mut w);
        assert_eq!(w.name, "TARGETS-2026");
        assert_eq!(w.picks.iter().map(|p| (p.found.name.as_str(), p.found.kind)).collect::<Vec<_>>(), [("region", ColumnType::Text), ("month", ColumnType::Text), ("target", ColumnType::Decimal)]);
        assert_eq!(click(&mut w, tr.ins_btn_cancel), WizardRequest::Close);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
