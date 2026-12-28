// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Add Data Source…** (spec 117 §6, R1, A1, A2; T29, T51): the window a project's *Visual Insights*
//! category opens.
//!
//! It asks what a data tool asks (operator, 2026-12-13: "get inspired by Amazon QuickSight"): a source on the
//! left (one of the project's SQL Connections, `.cidx` files, CSV files, JSON, Excel and Parquet files, the web services of its
//! REST connections or the Backend's data programs), then the source's tables, ticked. The
//! highlighted table shows its columns, with the type and key the source declares, and its first rows. **Add**
//! makes one data source of each ticked table, with every column, its declared types and keys, and a free name:
//! nothing more is asked. *Edit fields…* still lets a developer rename, type, key, hide or leave out a column
//! before adding; otherwise that is the dataset's work (T52).
//!
//! Reading happens on a worker thread, so a slow database never stops the IDE. The window decides nothing
//! about files: finding, previewing and writing are `cobolt_project_tools::insight_source`, which the agent tools
//! share. *Add* answers a [`WizardRequest::Add`] that the app writes through its UI-thread host. No credential is
//! typed here or written anywhere: a SQL or REST source names a connection, whose user, password or key stays in the
//! IDE's key store.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

use cobolt_insight::files::FileKind;
use cobolt_insight::model::{ColumnType, DataSource, Sensitivity};
use cobolt_project_tools::insight_source::{self as src, Detail, Pick, Ticked};
pub use cobolt_project_tools::insight_source::Place;
use cobolt_project_tools::ProjectRoot;

use crate::i18n::Tr;
use crate::ui_text::{ide, idef};

/// The window's first size; then it keeps the size the grip gives it, inside the IDE's window.
pub const WIZARD_SEED: [f32; 2] = [920.0, 600.0];

/// What the window asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WizardRequest {
    None,
    Close,
    /// Open the IDE's dialog for a new SQL connection; the window stays and lists it when it is saved.
    NewConnection,
    /// Write these sources, one per ticked table.
    Add(Vec<DataSource>),
}

/// One table of the chosen source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRow {
    pub name: String,
    pub ticked: bool,
    /// The project's data source that already reads it.
    pub read_by: Option<String>,
}

/// A worker's answer.
enum Job {
    Tables(Result<Vec<String>, String>),
    Detail(String, Result<Detail, String>),
    Sources(Result<Vec<DataSource>, Vec<String>>),
}

/// The credentials the IDE holds for the project's SQL and REST connections, by environment variable name
/// (`<APP>_<CONN>_USER`…): what a built application would read from its environment. They stay in memory and reach only
/// the database driver and the connection's own service.
pub type Credentials = HashMap<String, String>;

pub struct DataSourceWizard {
    root: ProjectRoot,
    credentials: Credentials,
    /// The project's data sources: their names are taken, and a table one of them reads says so.
    existing: Vec<DataSource>,
    pub connections: Vec<String>,
    pub cidx_files: Vec<String>,
    pub csv_files: Vec<String>,
    /// The JSON files and Excel workbooks (M9).
    pub documents: Vec<String>,
    /// The project's REST connections and AWS connections (M9), and what is typed for the chosen one: what follows the
    /// service's address, or the file on S3.
    pub services: Vec<String>,
    pub stores: Vec<String>,
    pub path: String,
    /// The Backend's data programs (M9), and what kept one from being read.
    pub programs: Vec<String>,
    pub unread: Vec<String>,
    pub place: Option<Place>,
    pub find_place: String,
    pub tables: Vec<TableRow>,
    pub find_table: String,
    pub highlighted: Option<String>,
    pub detail: Option<Detail>,
    /// Columns edited with *Edit fields…*, by table: added as they are here.
    pub edited: HashMap<String, Vec<Pick>>,
    /// The logical table's name given with *Edit fields…*, by table.
    pub logical: HashMap<String, String>,
    pub editing: bool,
    /// A CSV file's separator, and whether its first line, or a sheet's first row, names the columns.
    pub delimiter: char,
    pub header: bool,
    pub error: Option<String>,
    pub problems: Vec<String>,
    /// What the worker made of the ticked tables, for the next frame to ask the app to add.
    ready: Option<Vec<DataSource>>,
    pending: Option<Receiver<Job>>,
}

impl DataSourceWizard {
    /// A window for the project at `root`, offering its SQL Connections `connections`; `existing` are the project's
    /// data sources.
    pub fn new(root: ProjectRoot, connections: Vec<String>, credentials: Credentials, existing: Vec<DataSource>) -> Self {
        let (cidx_files, csv_files) = src::local_files(root.dir());
        let documents = src::document_files(root.dir());
        let (programs, unread) = src::program_names(root.dir());
        let (services, stores) = (src::rest_connections(&root), src::aws_connections(&root));
        DataSourceWizard {
            root,
            credentials,
            existing,
            connections,
            cidx_files,
            csv_files,
            documents,
            services,
            stores,
            path: String::new(),
            programs,
            unread,
            place: None,
            find_place: String::new(),
            tables: Vec::new(),
            find_table: String::new(),
            highlighted: None,
            detail: None,
            edited: HashMap::new(),
            logical: HashMap::new(),
            editing: false,
            delimiter: ',',
            header: true,
            error: None,
            problems: Vec::new(),
            ready: None,
            pending: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// The project's SQL Connections changed (one was added from here): list them, with the credentials the IDE
    /// now holds.
    pub fn set_connections(&mut self, connections: Vec<String>, credentials: Credentials) {
        self.connections = connections;
        self.credentials = credentials;
    }

    /// A source was written: its table now says so, and its name is taken.
    pub fn added(&mut self, ds: DataSource) {
        for row in self.tables.iter_mut().filter(|r| r.ticked) {
            if self.place.as_ref().is_some_and(|p| p.read_by(&ds, &row.name)) {
                row.ticked = false;
                row.read_by = Some(ds.name.clone());
            }
        }
        self.existing.push(ds);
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

    /// The project's source that reads `table` at `place`.
    fn read_by(&self, place: &Place, table: &str) -> Option<String> {
        self.existing.iter().find(|ds| place.read_by(ds, table)).map(|ds| ds.name.clone())
    }

    /// Choose where the tables come from. A SQL connection's tables, a program's records, or the lists or sheets of a JSON
    /// or Excel file, are read; an indexed or CSV file is its one table,
    /// highlighted, and ticked unless a source reads it already. A service or a file on S3 is asked for by
    /// [`DataSourceWizard::read_path`], once its path is typed.
    pub fn choose(&mut self, place: Place) {
        self.tables.clear();
        self.find_table.clear();
        self.highlighted = None;
        self.detail = None;
        self.edited.clear();
        self.logical.clear();
        self.editing = false;
        self.problems.clear();
        self.error = None;
        self.path.clear();
        self.place = Some(place.clone());
        match place {
            Place::Rest { .. } | Place::S3 { .. } => {}
            Place::Sql(connection) => {
                let (root, env) = (self.root.clone(), self.env());
                self.run(move || Job::Tables(src::sql_target(&root, &connection, &env).and_then(|t| src::sql_tables(&t))));
            }
            Place::Program(_) | Place::File(_) => {
                let (root, env) = (self.root.clone(), self.env());
                self.run(move || Job::Tables(place.tables(&root, &env)));
            }
            Place::Indexed(ref file) | Place::Csv(ref file) => {
                let read_by = self.read_by(&place, file);
                self.tables = vec![TableRow { name: file.clone(), ticked: read_by.is_none(), read_by }];
                self.highlight(file.clone());
            }
        }
    }

    /// *Read*: ask for the tables of the chosen service, or of the file on S3, at the path typed.
    pub fn read_path(&mut self) {
        let Some(place) = self.place.as_ref().filter(|p| p.asks_path()).map(|p| p.at(&self.path)) else { return };
        self.tables.clear();
        self.highlighted = None;
        self.detail = None;
        self.edited.clear();
        self.logical.clear();
        self.editing = false;
        self.problems.clear();
        self.place = Some(place.clone());
        let (root, env) = (self.root.clone(), self.env());
        self.run(move || Job::Tables(place.tables(&root, &env)));
    }

    /// Whether `place`, one of the list, is the one chosen, whatever the path typed.
    fn is_chosen(&self, place: &Place) -> bool {
        self.place.as_ref().is_some_and(|chosen| chosen.at("") == *place)
    }

    /// Show `table`'s columns and first rows.
    pub fn highlight(&mut self, table: String) {
        self.highlighted = Some(table.clone());
        self.detail = None;
        self.editing = false;
        let Some(place) = self.place.clone() else { return };
        let (root, env, csv) = (self.root.clone(), self.env(), (self.delimiter, self.header));
        self.run(move || Job::Detail(table.clone(), src::read_table(&root, &place, &table, csv, &env)));
    }

    /// The ticked tables, in the order they are listed.
    pub fn ticked(&self) -> Vec<String> {
        self.tables.iter().filter(|r| r.ticked).map(|r| r.name.clone()).collect()
    }

    /// *Add*: read every ticked table and make its source, on the worker. The next frame asks the app to write them,
    /// or shows what stops them.
    pub fn add(&mut self) {
        let Some(place) = self.place.clone() else { return };
        let tables = self.ticked();
        if tables.is_empty() {
            return;
        }
        self.problems.clear();
        let (root, env, csv) = (self.root.clone(), self.env(), (self.delimiter, self.header));
        let tables = tables
            .into_iter()
            .map(|table| Ticked { picks: self.edited.get(&table).cloned(), logical: self.logical.get(&table).cloned(), table })
            .collect();
        let existing = self.existing.clone();
        self.run(move || Job::Sources(src::sources_of(&root, &place, tables, csv, &env, &existing)));
    }

    /// Take a worker's answer, if one came. Answers whether one did.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else { return false };
        let Ok(job) = rx.try_recv() else { return false };
        self.pending = None;
        match job {
            Job::Tables(Ok(tables)) => {
                let place = self.place.clone();
                // A program's one record is ticked, as a file is.
                let only = tables.len() == 1 && matches!(place, Some(Place::Program(_) | Place::File(_) | Place::Rest { .. } | Place::S3 { .. }));
                self.tables = tables
                    .into_iter()
                    .map(|name| {
                        let read_by = place.as_ref().and_then(|p| self.read_by(p, &name));
                        TableRow { name, ticked: only && read_by.is_none(), read_by }
                    })
                    .collect();
                // The first table no source reads yet is shown, as a data tool shows one.
                if let Some(first) = self.tables.iter().find(|r| r.read_by.is_none()).or(self.tables.first()).map(|r| r.name.clone()) {
                    self.highlight(first);
                }
            }
            Job::Detail(table, Ok(detail)) => {
                if self.highlighted.as_deref() == Some(table.as_str()) {
                    self.detail = Some(detail);
                }
            }
            Job::Sources(Ok(sources)) => self.ready = Some(sources),
            Job::Sources(Err(problems)) => self.problems = problems,
            Job::Tables(Err(e)) => self.error = Some(e),
            Job::Detail(table, Err(e)) => {
                if self.highlighted.as_deref() == Some(table.as_str()) {
                    self.error = Some(e);
                }
            }
        }
        true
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
    /// given and never asks for more: the buttons, the sources and the tables are panels of their own, and every
    /// list scrolls (a resize box keeps the largest content it has seen, so a body that asked for more grew the
    /// window past the screen).
    pub fn body(&mut self, ui: &mut egui::Ui, tr: &Tr) -> WizardRequest {
        if let Some(sources) = self.ready.take() {
            return WizardRequest::Add(sources);
        }
        let mut asked = WizardRequest::None;
        let dim = crate::theme::active().text_dim;
        let warn = crate::theme::active().warn;
        let busy = self.busy();

        // The buttons, and what stops Add, at the foot.
        egui::Panel::bottom(ui.id().with("dsw_footer")).resizable(false).show_separator_line(true).frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(6.0);
            for p in &self.problems {
                ui.label(egui::RichText::new(format!("• {p}")).color(warn).small());
            }
            ui.horizontal(|ui| {
                let n = self.tables.iter().filter(|r| r.ticked).count();
                let label = match n {
                    0 => ide("Add tables").to_string(),
                    1 => ide("Add 1 table").to_string(),
                    n => idef("Add {} tables", &[&n]),
                };
                if btn(ui, n > 0 && !busy, &label).clicked() {
                    self.add();
                }
                if btn(ui, true, tr.ins_btn_cancel).clicked() {
                    asked = WizardRequest::Close;
                }
                if busy {
                    ui.spinner();
                    ui.label(egui::RichText::new(tr.dsw_reading).color(dim));
                }
            });
        });

        // The sources, on the left.
        egui::Panel::left(ui.id().with("dsw_sources")).resizable(false).exact_size(240.0).show_separator_line(true).frame(egui::Frame::NONE).show(ui, |ui| {
            ui.label(egui::RichText::new(ide("Sources")).strong());
            ui.add(egui::TextEdit::singleline(&mut self.find_place).hint_text(ide("Search")).desired_width(f32::INFINITY));
            ui.add_space(4.0);
            let find = self.find_place.trim().to_lowercase();
            let mut chosen = None;
            egui::ScrollArea::vertical().id_salt("dsw_sources_list").auto_shrink([false, false]).show(ui, |ui| {
                let groups: [(&str, &str, Vec<Place>, &str); 7] = [
                    ("🗄", ide("SQL Connections"), self.connections.iter().cloned().map(Place::Sql).collect(), tr.dsw_no_connections),
                    ("🗂", ide("Indexed files"), self.cidx_files.iter().cloned().map(Place::Indexed).collect(), tr.dsw_no_cidx),
                    ("📄", ide("CSV files"), self.csv_files.iter().cloned().map(Place::Csv).collect(), tr.dsw_no_csv),
                    ("📋", ide("JSON, Excel and Parquet files"), self.documents.iter().cloned().map(Place::File).collect(), tr.dsw_no_document),
                    ("🌐", ide("REST services"), self.services.iter().cloned().map(|connection| Place::Rest { connection, path: String::new() }).collect(), tr.dsw_no_service),
                    ("☁", ide("Files on Amazon S3"), self.stores.iter().cloned().map(|connection| Place::S3 { connection, path: String::new() }).collect(), tr.dsw_no_store),
                    ("⚙", ide("COBOL programs"), self.programs.iter().cloned().map(Place::Program).collect(), tr.dsw_no_program),
                ];
                for (i, (icon, title, places, none)) in groups.into_iter().enumerate() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(title).small().color(dim));
                    let shown: Vec<&Place> = places.iter().filter(|p| find.is_empty() || p.name().to_lowercase().contains(&find)).collect();
                    if places.is_empty() {
                        ui.label(egui::RichText::new(none).small().color(dim));
                    }
                    for place in shown {
                        let on = self.is_chosen(place);
                        let r = ui.add_enabled(!busy || on, egui::Button::selectable(on, format!("{icon}  {}", place.name())).truncate());
                        #[cfg(test)]
                        ui.data_mut(|d| d.insert_temp(egui::Id::new(("dsw_btn", place.name().to_string())), r.rect));
                        if r.clicked() && !on {
                            chosen = Some(place.clone());
                        }
                    }
                    if i == 0 && btn(ui, true, ide("New SQL connection…")).clicked() {
                        asked = WizardRequest::NewConnection;
                    }
                }
                for e in &self.unread {
                    ui.label(egui::RichText::new(e.as_str()).small().color(warn));
                }
            });
            if let Some(place) = chosen {
                self.choose(place);
            }
        });

        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 10, ..Default::default() })).show(ui, |ui| {
            let Some(place) = self.place.clone() else {
                ui.add_space(24.0);
                ui.label(egui::RichText::new(ide("Choose a source on the left: one of the project's SQL Connections, indexed files, CSV files, JSON, Excel and Parquet files, REST services, files on Amazon S3 or data programs.")).color(dim));
                if let Some(e) = &self.error {
                    ui.label(egui::RichText::new(e.as_str()).color(warn));
                }
                return;
            };
            // The source's tables: a search, Select all, and a tick per table.
            let list_h = (ui.available_height() * 0.42).clamp(130.0, 300.0);
            egui::Panel::top(ui.id().with("dsw_tables")).resizable(false).exact_size(list_h).show_separator_line(true).frame(egui::Frame::NONE).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(idef("Tables in {}", &[&place.name()])).strong());
                    if !place.is_file() {
                        ui.add(egui::TextEdit::singleline(&mut self.find_table).hint_text(ide("Search")).desired_width(180.0));
                        let find = self.find_table.trim().to_lowercase();
                        if btn(ui, !self.tables.is_empty(), ide("Select all")).clicked() {
                            for r in self.tables.iter_mut().filter(|r| r.read_by.is_none() && (find.is_empty() || r.name.to_lowercase().contains(&find))) {
                                r.ticked = true;
                            }
                        }
                    }
                });
                if place.asks_path() {
                    let (hint, note) = match place {
                        Place::S3 { .. } => ("s3://bucket/folder/file.csv", ide("One file of a bucket, CSV, JSON, Excel or Parquet, such as s3://sales/2026/orders.csv. It is asked for with the connection's AWS profile and region.")),
                        _ => ("/", ide("What follows the connection's address, such as /orders?status=open. The service is asked with GET and answers with JSON.")),
                    };
                    ui.horizontal(|ui| {
                        ui.label(ide("Path"));
                        let field = ui.add(egui::TextEdit::singleline(&mut self.path).hint_text(hint).desired_width(ui.available_width() - 90.0));
                        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (btn(ui, !busy, ide("Read")).clicked() || entered) && !busy {
                            self.read_path();
                        }
                    });
                    ui.label(egui::RichText::new(note).small().color(dim));
                }
                ui.label(egui::RichText::new(ide("Tick the tables to add. Each becomes a data source with every column, typed and keyed as the source declares; its fields are renamed, hidden and typed later, in the dataset.")).small().color(dim));
                if let Some(e) = &self.error {
                    ui.label(egui::RichText::new(e.as_str()).color(warn));
                }
                let find = self.find_table.trim().to_lowercase();
                let mut highlight = None;
                egui::ScrollArea::vertical().id_salt("dsw_tables_list").auto_shrink([false, false]).show(ui, |ui| {
                    for row in self.tables.iter_mut().filter(|r| find.is_empty() || r.name.to_lowercase().contains(&find)) {
                        ui.horizontal(|ui| {
                            ui.add_enabled(row.read_by.is_none(), egui::Checkbox::without_text(&mut row.ticked));
                            let on = self.highlighted.as_deref() == Some(row.name.as_str());
                            if ui.add(egui::Button::selectable(on, &row.name)).clicked() && !on {
                                highlight = Some(row.name.clone());
                            }
                            if let Some(by) = &row.read_by {
                                ui.label(egui::RichText::new(idef("already read by {}", &[by])).small().color(dim));
                            }
                        });
                    }
                });
                if let Some(t) = highlight {
                    self.highlight(t);
                }
            });

            // The highlighted table: its columns and first rows, or its fields to edit.
            egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { top: 6, ..Default::default() })).show(ui, |ui| {
                let Some(table) = self.highlighted.clone() else { return };
                let Some(detail) = self.detail.clone() else {
                    if busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new(tr.dsw_reading).color(dim));
                        });
                    }
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&table).strong());
                    ui.label(egui::RichText::new(idef("{} columns", &[&detail.picks.len()])).small().color(dim));
                    let csv = place.is_csv();
                    if place.has_header() {
                        let before = (self.delimiter, self.header);
                        if csv {
                            ui.label(tr.dsw_delimiter);
                            egui::ComboBox::from_id_salt("dsw_delimiter").width(60.0).selected_text(delimiter_text(self.delimiter)).show_ui(ui, |ui| {
                                for d in [',', ';', '\t', '|'] {
                                    ui.selectable_value(&mut self.delimiter, d, delimiter_text(d));
                                }
                            });
                        }
                        ui.checkbox(&mut self.header, tr.dsw_header);
                        if before != (self.delimiter, self.header) && !busy {
                            self.edited.remove(&table);
                            self.highlight(table.clone());
                        }
                    }
                    let label = if self.editing { ide("Done") } else { ide("Edit fields…") };
                    if btn(ui, !busy, label).clicked() {
                        self.editing = !self.editing;
                    }
                });
                if self.editing {
                    let hint = src::source_name(place.hint(&table));
                    let logical = self.logical.entry(table.clone()).or_insert_with(|| src::logical_name(&hint.to_ascii_lowercase(), ""));
                    ui.horizontal(|ui| {
                        ui.label(tr.dsw_logical);
                        ui.add(egui::TextEdit::singleline(logical).desired_width(180.0));
                    });
                    let picks = self.edited.entry(table.clone()).or_insert_with(|| detail.picks.clone());
                    egui::ScrollArea::both().id_salt("dsw_fields").auto_shrink([false, false]).show(ui, |ui| fields_grid(ui, tr, picks));
                    return;
                }
                // The columns as they will be added, beside the first rows.
                let picks = self.edited.get(&table).cloned().unwrap_or(detail.picks);
                egui::Panel::left(ui.id().with("dsw_columns")).resizable(false).exact_size(230.0).show_separator_line(true).frame(egui::Frame::NONE).show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("dsw_columns_list").auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("dsw_columns_grid").num_columns(3).spacing([8.0, 2.0]).show(ui, |ui| {
                            for p in picks.iter().filter(|p| p.include) {
                                ui.label(egui::RichText::new(&p.found.name).small());
                                ui.label(egui::RichText::new(type_text(tr, p.found.kind)).small().color(dim));
                                ui.label(if p.key { egui::RichText::new(format!("🔑 {}", tr.dsw_col_key)).small() } else { egui::RichText::new("") });
                                ui.end_row();
                            }
                        });
                    });
                });
                egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..Default::default() })).show(ui, |ui| {
                    let pv = &detail.preview;
                    ui.label(egui::RichText::new(tr.dsw_preview.replacen("{}", &pv.rows.len().to_string(), 1)).small().color(dim));
                    egui::ScrollArea::both().id_salt("dsw_preview").auto_shrink([false, false]).show(ui, |ui| {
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
                });
            });
        });
        asked
    }
}

/// *Edit fields…*: each column's use, name, type, key, whether it is kept out of the field list, and its sensitivity
/// (the classifier's proposal, its reason on hover, until the person picks one).
fn fields_grid(ui: &mut egui::Ui, tr: &Tr, picks: &mut [Pick]) {
    let dim = crate::theme::active().text_dim;
    egui::Grid::new("dsw_fields_grid").num_columns(7).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
        for h in [tr.dsw_col_use, tr.dsw_col_name, tr.dsw_col_from, tr.dsw_col_type, tr.dsw_col_key, tr.dsw_col_hidden, tr.dsw_col_sensitivity] {
            ui.label(egui::RichText::new(h).small().color(dim));
        }
        ui.end_row();
        for (i, p) in picks.iter_mut().enumerate() {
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
            let mut level = p.sensitivity.unwrap_or_default();
            let combo = ui.add_enabled_ui(p.include, |ui| {
                egui::ComboBox::from_id_salt(("dsw_sens", i)).width(100.0).selected_text(sensitivity_text(tr, level)).show_ui(ui, |ui| {
                    for s in [Sensitivity::Unrestricted, Sensitivity::Internal, Sensitivity::Personal, Sensitivity::Special] {
                        ui.selectable_value(&mut level, s, sensitivity_text(tr, s));
                    }
                })
            });
            if let Some(why) = &p.why {
                combo.response.on_hover_text(why);
            }
            if Some(level) != p.sensitivity && (p.sensitivity.is_some() || level != Sensitivity::Unrestricted) {
                p.choose(level);
            }
            ui.end_row();
        }
    });
}

/// A button. Test builds note where it was drawn, under its text.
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

pub(crate) fn sensitivity_text(tr: &Tr, s: Sensitivity) -> &'static str {
    match s {
        Sensitivity::Unrestricted => tr.dsw_sens_none,
        Sensitivity::Internal => tr.dsw_sens_internal,
        Sensitivity::Personal => tr.dsw_sens_personal,
        Sensitivity::Special => tr.dsw_sens_special,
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

    /// The project's data sources, as the app hands them to the window.
    fn existing(dir: &Path) -> Vec<DataSource> {
        std::fs::read_dir(dir.join(src::FOLDER))
            .unwrap()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter_map(|t| DataSource::from_toml(&t).ok())
            .collect()
    }

    /// One frame of the body; answers what it asked.
    fn draw(w: &mut DataSourceWizard) -> WizardRequest {
        let tr = crate::i18n::Language::English.tr();
        let ctx = egui::Context::default();
        let mut asked = WizardRequest::None;
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), ..Default::default() };
        ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| asked = w.body(ui, &tr));
        })
        .textures_delta
        .clear();
        asked
    }

    /// A copy of PowerInsights whose LEDGER database also has an `orders` table with a two-column key and a
    /// `regions` table with none.
    fn project(tag: &str) -> (std::path::PathBuf, DataSourceWizard) {
        let dir = std::env::temp_dir().join(format!("prc-117-t51-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(Path::new(EXAMPLE), &dir);
        let target = cobolt_runtime::esql::catalog::Target::Sqlite { path: dir.join("data/ledger.db"), create: false };
        let mut db = cobolt_runtime::esql::backend::open_target(&target).unwrap();
        for sql in [
            "CREATE TABLE orders (line INTEGER, order_id INTEGER, amount NUMERIC, PRIMARY KEY (order_id, line))",
            "INSERT INTO orders VALUES (1, 10, 99.5)",
            "CREATE TABLE regions (region TEXT, manager TEXT)",
            "INSERT INTO regions VALUES ('East', 'Ana')",
        ] {
            db.execute(sql, &[]).unwrap();
        }
        drop(db);
        let root = ProjectRoot::open(&dir).unwrap();
        let w = DataSourceWizard::new(root, vec!["LEDGER".into()], Credentials::new(), existing(&dir));
        (dir, w)
    }

    /// T51, as QuickSight asks: a source, then its tables ticked; *Add* makes one source of each, with every column,
    /// the key the database declares, and free names. Nothing about a field is asked.
    #[test]
    fn a_source_then_its_tables_ticked_and_add_makes_one_source_each() {
        let (dir, mut w) = project("tables");
        assert_eq!(click(&mut w, "LEDGER"), WizardRequest::None, "the connection is a source on the left");
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["ledger", "orders", "regions"]);
        assert_eq!(w.tables[0].read_by.as_deref(), Some("LEDGER"), "the table a source reads says so");
        assert_eq!(w.highlighted.as_deref(), Some("orders"), "the first table no source reads is shown");
        wait(&mut w);
        let d = w.detail.clone().expect("its columns and rows");
        assert_eq!(d.picks.iter().filter(|p| p.key).map(|p| p.found.name.as_str()).collect::<Vec<_>>(), ["line", "order_id"]);
        assert_eq!(d.preview.rows.len(), 1);

        // Select all ticks the tables no source reads; Add makes two sources.
        assert_eq!(click(&mut w, "Select all"), WizardRequest::None);
        assert_eq!(w.ticked(), ["orders", "regions"], "a table already read is not ticked");
        assert_eq!(click(&mut w, "Add 2 tables"), WizardRequest::None);
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?} {:?}", w.problems, w.error) };
        let got: Vec<_> = sources.iter().map(|s| (s.name.as_str(), s.table.name.as_str(), s.table.from.as_deref(), s.connection.as_deref())).collect();
        assert_eq!(got, [("ORDERS", "orders", Some("orders"), Some("LEDGER")), ("REGIONS", "regions", Some("regions"), Some("LEDGER"))]);
        assert_eq!(sources[0].table.keys, ["line", "order_id"], "the keys the database declares");
        assert_eq!(sources[0].table.columns.len(), 3, "every column");
        assert!(sources[1].table.keys.is_empty(), "a table with no declared key has none");
        assert!(sources.iter().all(|s| !s.to_toml().to_ascii_lowercase().contains("password")));

        // Once written, the tables say so and their names are taken.
        for s in sources {
            w.added(s);
        }
        assert!(w.ticked().is_empty());
        assert_eq!(w.tables[1].read_by.as_deref(), Some("ORDERS"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 117 M9: a data program of the Backend is a source on the left, and its records are its tables; one that does not
    /// parse says why.
    #[test]
    fn a_data_program_is_a_source_and_its_records_are_its_tables() {
        let (dir, w) = project("programs");
        assert!(w.programs.is_empty() && w.unread.is_empty());
        let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
        let from = &guide[guide.find("**A COBOL program as a data source.**").unwrap()..];
        let program = from.split("```cobol\n").nth(1).unwrap().split("```").next().unwrap();
        std::fs::write(dir.join("backend/src/receivables.cbl"), program).unwrap();
        std::fs::write(dir.join("backend/src/broken.cbl"), program.replace("PROGRAM-ID. RECEIVABLES.", "PROGRAM-ID. OTHER.")).unwrap();
        std::fs::write(dir.join("data/invoices.txt"), "ACME      000012550 000\n").unwrap();
        let mut w = DataSourceWizard::new(ProjectRoot::open(&dir).unwrap(), vec!["LEDGER".into()], Credentials::new(), existing(&dir));
        assert_eq!(w.programs, ["RECEIVABLES"]);
        assert!(w.unread[0].contains("broken.cbl"), "{:?}", w.unread);
        assert_eq!(click(&mut w, "RECEIVABLES"), WizardRequest::None);
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| (r.name.as_str(), r.ticked)).collect::<Vec<_>>(), [("INVOICE-LINE", false), ("RECEIVABLE", false)]);
        wait(&mut w);
        w.highlight("RECEIVABLE".into());
        wait(&mut w);
        assert_eq!(w.detail.as_ref().unwrap().preview.rows, [["ACME", "Not due", "125.50"]], "{:?}", w.error);
        w.tables[1].ticked = true;
        assert_eq!(click(&mut w, "Add 1 table"), WizardRequest::None);
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?} {:?}", w.problems, w.error) };
        assert_eq!((sources[0].name.as_str(), sources[0].program.as_deref(), sources[0].table.from.as_deref()), ("RECEIVABLES", Some("RECEIVABLES"), Some("RECEIVABLE")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file is its one table. One a source reads is not ticked; *Edit fields…* renames, leaves out and names the table
    /// before adding, and the names stay free of the project's.
    #[test]
    fn a_file_is_one_table_and_edit_fields_changes_what_is_added() {
        let (dir, mut w) = project("files");
        assert_eq!(w.cidx_files, ["indexed/custmast.cidx"]);
        w.choose(Place::Indexed("indexed/custmast.cidx".into()));
        wait(&mut w);
        assert_eq!(w.tables[0].read_by.as_deref(), Some("CUSTMAST"));
        assert!(w.ticked().is_empty(), "a file a source reads is not ticked");
        assert!(w.detail.as_ref().unwrap().picks[0].key, "the .cidx primary key is a key");

        w.choose(Place::Csv("data/targets-2026.csv".into()));
        wait(&mut w);
        assert_eq!(w.tables[0].read_by.as_deref(), Some("TARGETS"));
        w.tables[0].ticked = true; // a second source over the same file, as a developer may want
        assert_eq!(click(&mut w, "Edit fields…"), WizardRequest::None);
        assert!(w.editing);
        draw(&mut w);
        let picks = w.edited.get_mut("data/targets-2026.csv").expect("the fields to edit");
        picks[1].found.name = "period".into();
        picks[2].include = false;
        w.logical.insert("data/targets-2026.csv".into(), "targets".into());
        assert_eq!(click(&mut w, "Add 1 table"), WizardRequest::None);
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?}", w.problems) };
        let s = &sources[0];
        assert_eq!((s.name.as_str(), s.table.name.as_str(), s.path.as_deref()), ("TARGETS-2026", "targets_2", Some("data/targets-2026.csv")));
        assert_eq!(s.table.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["region", "period"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 117 M9: a workbook is a source on the left, its sheets are its tables, and a sheet may lack a header.
    #[test]
    fn a_workbook_is_a_source_and_its_sheets_are_its_tables() {
        let (dir, w) = project("workbook");
        assert!(w.documents.is_empty());
        std::fs::write(dir.join("data/orders.xlsx"), include_bytes!("../../../cobolt-insight-files/tests/fixtures/orders.xlsx")).unwrap();
        std::fs::write(dir.join("data/rates.json"), r#"[{"code": "USD", "rate": 5.4}]"#).unwrap();
        let mut w = DataSourceWizard::new(ProjectRoot::open(&dir).unwrap(), vec![], Credentials::new(), existing(&dir));
        assert_eq!(w.documents, ["data/orders.xlsx", "data/rates.json"]);
        assert_eq!(click(&mut w, "data/orders.xlsx"), WizardRequest::None);
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| (r.name.as_str(), r.ticked)).collect::<Vec<_>>(), [("Orders", false), ("Sheet2", false)]);
        wait(&mut w);
        w.header = false;
        w.highlight("Sheet2".into());
        wait(&mut w);
        draw(&mut w);
        assert_eq!(w.detail.as_ref().unwrap().preview.rows, [["Code", "Name"], ["S", "South"]], "{:?}", w.error);
        // A file with one table: it is ticked, as a file that is its own table.
        w.choose(Place::File("data/rates.json".into()));
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| (r.name.as_str(), r.ticked)).collect::<Vec<_>>(), [("$", true)]);
        wait(&mut w);
        assert_eq!(click(&mut w, "Add 1 table"), WizardRequest::None);
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?} {:?}", w.problems, w.error) };
        assert_eq!((sources[0].name.as_str(), sources[0].path.as_deref(), sources[0].table.from.as_deref()), ("RATES", Some("data/rates.json"), Some("$")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spec 117 T70: a service is asked once its path is typed and *Read* pressed, with the key the IDE keeps; its answer's
    /// one list is ticked and added.
    #[test]
    fn a_rest_connection_is_a_source_once_its_path_is_read() {
        use std::io::{BufRead, BufReader, Write};
        let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = service.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in service.incoming() {
                let mut stream = stream.unwrap();
                let mut text = String::new();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                while lines.read_line(&mut text).unwrap_or(0) > 2 {}
                let good = text.starts_with("GET /rates ") && text.contains("X-API-Key: k-1");
                let (code, body) = if good { (200, r#"[{"code": "USD", "rate": 5.4}]"#) } else { (403, "") };
                let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let (dir, w) = project("service");
        assert!(w.services.is_empty());
        let manifest = ProjectRoot::open(&dir).unwrap().manifest().to_path_buf();
        let text = std::fs::read_to_string(&manifest).unwrap().replace("rest_connections = []\n", "");
        std::fs::write(&manifest, format!("{text}\n[[integrations.rest_connections]]\nid = \"rates\"\nname = \"Rates\"\nbase_url = \"http://{at}\"\nauth_type = \"APIKey\"\n")).unwrap();
        let keys = Credentials::from([("COBOLT_CONNECTION_KEY_RATES".to_string(), "k-1".to_string())]);
        let mut w = DataSourceWizard::new(ProjectRoot::open(&dir).unwrap(), vec![], keys, existing(&dir));
        assert_eq!(click(&mut w, "Rates"), WizardRequest::None);
        assert!(!w.busy() && w.tables.is_empty(), "nothing is asked yet");
        w.path = "/nope".into();
        click(&mut w, "Read");
        wait(&mut w);
        assert!(w.error.as_deref().is_some_and(|e| e.contains("HTTP 403") && !e.contains("k-1")), "{:?}", w.error);
        w.path = "/rates".into();
        click(&mut w, "Read");
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| (r.name.as_str(), r.ticked)).collect::<Vec<_>>(), [("$", true)], "{:?}", w.error);
        wait(&mut w);
        assert_eq!(w.detail.as_ref().unwrap().preview.rows, [["USD", "5.4"]]);
        click(&mut w, "Add 1 table");
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?} {:?}", w.problems, w.error) };
        assert_eq!((sources[0].name.as_str(), sources[0].connection.as_deref(), sources[0].path.as_deref()), ("RATES", Some("Rates"), Some("/rates")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T71: an AWS connection is listed; the file is asked for once its `s3://` path is typed and *Read* pressed, and a CSV
    /// file's separator is asked for as one in the project's is.
    #[test]
    fn a_file_on_s3_is_a_source_once_its_path_is_read() {
        use std::io::{BufRead, BufReader, Write};
        let store = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = store.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in store.incoming() {
                let mut stream = stream.unwrap();
                let mut text = String::new();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                while lines.read_line(&mut text).unwrap_or(0) > 2 {}
                let good = text.starts_with("GET /sales-2026/rates.csv ") && text.contains("Credential=KEYID/") && text.contains("/sa-east-1/s3/");
                let (code, body) = if good { (200, "code;rate\nUSD;5.4\n") } else { (404, "<Error><Code>NoSuchKey</Code></Error>") };
                let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let (dir, w) = project("store");
        assert!(w.stores.is_empty());
        let manifest = ProjectRoot::open(&dir).unwrap().manifest().to_path_buf();
        let text = std::fs::read_to_string(&manifest).unwrap().replace("aws_connections = []\n", "");
        std::fs::write(&manifest, format!("{text}\n[[integrations.aws_connections]]\nid = \"bucket\"\nname = \"Bucket\"\nregion = \"sa-east-1\"\n")).unwrap();
        let keys = Credentials::from([("COBOLT_CONNECTION_KEY_BUCKET".to_string(), "KEYID:s3cret".to_string()), ("AWS_ENDPOINT_URL_S3".to_string(), format!("http://{at}"))]);
        let mut w = DataSourceWizard::new(ProjectRoot::open(&dir).unwrap(), vec![], keys, existing(&dir));
        assert_eq!(click(&mut w, "Bucket"), WizardRequest::None);
        assert!(!w.busy() && w.tables.is_empty(), "nothing is asked yet");
        w.path = "s3://sales-2026/none.csv".into();
        click(&mut w, "Read");
        wait(&mut w);
        assert!(w.error.as_deref().is_some_and(|e| e.contains("no such file") && !e.contains("s3cret")), "{:?}", w.error);
        w.path = " s3://sales-2026/rates.csv ".into();
        click(&mut w, "Read");
        wait(&mut w);
        assert_eq!(w.tables.iter().map(|r| (r.name.as_str(), r.ticked)).collect::<Vec<_>>(), [("s3://sales-2026/rates.csv", true)], "{:?}", w.error);
        wait(&mut w);
        assert_eq!(w.detail.as_ref().unwrap().picks.len(), 1, "one column until the separator is right");
        w.delimiter = ';';
        w.highlight("s3://sales-2026/rates.csv".into());
        wait(&mut w);
        assert_eq!(w.detail.as_ref().unwrap().preview.rows, [["USD", "5.4"]], "{:?}", w.error);
        click(&mut w, "Add 1 table");
        wait(&mut w);
        let WizardRequest::Add(sources) = draw(&mut w) else { panic!("{:?} {:?}", w.problems, w.error) };
        let ds = &sources[0];
        assert_eq!((ds.name.as_str(), ds.connection.as_deref(), ds.path.as_deref(), ds.delimiter.as_deref()), ("RATES", Some("Bucket"), Some("s3://sales-2026/rates.csv"), Some(";")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The report: a table of many columns grew the window past the screen, frame after frame. However many columns a
    /// table has, the window keeps its size, inside the IDE's window, and the lists scroll.
    #[test]
    fn many_columns_scroll_and_the_window_keeps_its_size_inside_the_screen() {
        let (dir, mut w) = project("wide");
        let tr = crate::i18n::Language::English.tr();
        w.choose(Place::Sql("LEDGER".into()));
        wait(&mut w);
        wait(&mut w);
        let mut d = w.detail.clone().expect("the table's columns");
        let one = d.picks[0].clone();
        d.picks = (0..80)
            .map(|i| {
                let mut p = one.clone();
                p.found.name = format!("column_{i}");
                p
            })
            .collect();
        d.preview.columns = d.picks.iter().map(|p| p.found.name.clone()).collect();
        d.preview.rows = (0..20).map(|r| (0..80).map(|c| format!("{r}-{c}")).collect()).collect();
        w.detail = Some(d);
        let ctx = egui::Context::default();
        let screen = egui::vec2(1000.0, 700.0);
        let id = egui::Id::new("insight_datasource_wizard");
        let mut heights = Vec::new();
        for frame in 0..60 {
            if frame == 30 {
                w.editing = true; // the field grid too
            }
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
        println!("80 columns: the window stays {last:.0} px high on a {:.0} px screen over 60 frames", screen.y);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
