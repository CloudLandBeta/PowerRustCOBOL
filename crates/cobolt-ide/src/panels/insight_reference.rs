// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Add Reference Table…** (spec 118 R11, T18): the dialog the *Reference Tables* group of the project's *Visual
//! Insights* opens.
//!
//! A reference table is a CSV an Enrich step looks rows up in (postal codes to regions, supplier ratings, IP ranges
//! to countries). The dialog lists the project's CSV files; the one chosen shows its columns, each with a tick for the
//! key a lookup reads and the sensitivity its name and first rows propose (spec 118 T12), which the developer may
//! change, the reason on hover. *Add* answers a [`ReferenceRequest::Add`], which the app writes with
//! `cobolt_project_tools::insight_reference::add`, the agents' `reference_add`: the dialog decides nothing about files.
//!
//! Instead of a CSV, the dialog offers the official sanctions lists (spec 118 T13): the file the person downloaded, or
//! the download itself, which only their click starts. Reading one takes a moment, so a worker does it, and the table
//! comes back as a [`ReferenceRequest::Install`], the agents' `reference_install`.

use cobolt_insight::enrich::table::Match;
use cobolt_insight::model::Sensitivity;
use cobolt_project_tools::insight_reference::NewTable;
use cobolt_project_tools::sanctions::List;

use crate::i18n::Tr;
use crate::ui_text::{ide, idef};

/// The rows of a CSV the proposals read.
const SAMPLE: usize = 1000;

/// What the dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceRequest {
    None,
    Close,
    /// Write this table.
    Add(Box<NewTable>),
    /// Write this list's table, over the one of an earlier date if the project has it.
    Install(Box<NewTable>),
}

/// What a worker reads a list to.
type Reading = std::sync::mpsc::Receiver<Result<NewTable, String>>;

/// The key of the dialog that chooses a downloaded list.
const LIST_FILE_KEY: &str = "insight_sanctions_file";

/// One column of the chosen CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefColumnPick {
    pub name: String,
    pub key: bool,
    /// What its name and first rows propose; `None` until the developer chooses, for a column nothing was found in.
    pub sensitivity: Sensitivity,
    /// Why, when something was proposed.
    pub why: Option<String>,
    /// The developer chose the level: it is declared as chosen, even *none*.
    pub chosen: bool,
}

/// The dialog's state.
#[derive(Debug)]
pub struct ReferenceDialog {
    /// The official list to install, instead of a CSV of the project.
    pub list: Option<List>,
    /// The list being read or downloaded.
    reading: Option<Reading>,
    /// The project's CSV files outside `insights/reference/`, as project paths.
    pub files: Vec<String>,
    pub file: Option<String>,
    /// The chosen file's bytes, as read when it was chosen.
    csv: Vec<u8>,
    pub columns: Vec<RefColumnPick>,
    pub name: String,
    pub label: String,
    pub matching: Match,
    pub source: String,
    pub licence: String,
    /// Why the file cannot be read, or why the last Add failed.
    pub error: Option<String>,
}

impl ReferenceDialog {
    /// The dialog on the project in `project_dir`, its CSV files listed.
    pub fn new(project_dir: &std::path::Path) -> Self {
        let (_, csv) = cobolt_project_tools::insight_source::local_files(project_dir);
        let files = csv.into_iter().filter(|f| !cobolt_project_tools::host::is_reference_data(f)).collect();
        ReferenceDialog {
            list: None,
            reading: None,
            files,
            file: None,
            csv: Vec::new(),
            columns: Vec::new(),
            name: String::new(),
            label: String::new(),
            matching: Match::Exact,
            source: String::new(),
            licence: String::new(),
            error: None,
        }
    }

    /// Choose `rel`: its columns, the key proposed (the first column) and each column's proposed sensitivity, and a
    /// name from the file's.
    pub fn choose(&mut self, project_dir: &std::path::Path, rel: &str) {
        self.file = Some(rel.to_string());
        self.columns.clear();
        self.error = None;
        let read = std::fs::read(project_dir.join(rel)).map_err(|e| format!("{rel}: {e}")).and_then(|bytes| {
            let text = std::str::from_utf8(&bytes).map_err(|_| format!("{rel} is not UTF-8 text."))?.to_string();
            let (header, rows) = cobolt_insight::enrich::read_csv(&text).map_err(|e| format!("{rel}: {e}"))?;
            Ok((bytes, header, rows))
        });
        let (bytes, header, rows) = match read {
            Ok(r) => r,
            Err(e) => {
                self.csv.clear();
                self.error = Some(e);
                return;
            }
        };
        self.csv = bytes;
        self.columns = header
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let h = h.trim().to_string();
                let found = cobolt_insight::classify::column(&h, rows.iter().take(SAMPLE).filter_map(|r| r.get(i)).map(String::as_str));
                RefColumnPick {
                    key: i == 0,
                    sensitivity: found.as_ref().map(|f| f.sensitivity).unwrap_or_default(),
                    why: found.map(|f| f.reason()),
                    chosen: false,
                    name: h,
                }
            })
            .collect();
        if self.name.is_empty() || self.files.iter().any(|f| table_name(f) == self.name) {
            self.name = table_name(rel);
        }
    }

    /// What Add would write, or why it cannot yet.
    pub fn table(&self) -> Result<NewTable, String> {
        if self.file.is_none() || self.columns.is_empty() {
            return Err(ide("Choose a CSV file of the project.").to_string());
        }
        let name = self.name.trim();
        if !cobolt_insight::model::is_logical_name(name) {
            return Err(ide("The name is letters, digits and _, starting with a letter.").to_string());
        }
        let key: Vec<String> = self.columns.iter().filter(|c| c.key).map(|c| c.name.clone()).collect();
        if key.is_empty() {
            return Err(ide("Tick the column or columns a lookup reads.").to_string());
        }
        if self.matching == Match::IpRange && key.len() != 2 {
            return Err(ide("An IP range's key is two columns: the first address and the last.").to_string());
        }
        if self.matching == Match::Screening && key.len() != 1 {
            return Err(ide("Tick one column as the key: the names of the list.").to_string());
        }
        let opt = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        Ok(NewTable {
            name: name.to_string(),
            label: opt(&self.label),
            csv: self.csv.clone(),
            key,
            matching: Some(self.matching),
            source: opt(&self.source),
            licence: opt(&self.licence),
            // A proposal or a choice is declared; a column nothing was found in is left for `add` to classify.
            columns: self
                .columns
                .iter()
                .filter(|c| !c.key && (c.chosen || c.why.is_some()))
                .map(|c| (c.name.clone(), None, Some(c.sensitivity.word().to_string())))
                .collect(),
            ..NewTable::default()
        })
    }

    /// Draws the dialog; answers what the person asked for.
    pub fn show(&mut self, ctx: &egui::Context, project_dir: &std::path::Path, tr: &Tr) -> ReferenceRequest {
        let mut open = true;
        let mut asked = ReferenceRequest::None;
        crate::panels::fixed_dialog::show(ctx, ide("Add Reference Table"), 640.0, &mut open, |ui| asked = self.body(ui, project_dir, tr));
        if !open {
            return ReferenceRequest::Close;
        }
        asked
    }

    /// Reads a list on a worker, `get` giving its file; the table comes back to [`Self::list_body`].
    fn read_list(&mut self, ctx: &egui::Context, list: List, get: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(get().and_then(|file| cobolt_project_tools::sanctions::table(list, &file)));
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        self.error = None;
        self.reading = Some(rx);
    }

    /// The dialog when an official list is chosen: what it is, the downloaded file or the download, and Cancel.
    fn list_body(&mut self, ui: &mut egui::Ui, list: List, tr: &Tr) -> ReferenceRequest {
        use std::sync::mpsc::TryRecvError;
        let mut asked = ReferenceRequest::None;
        let (dim, warn) = (crate::theme::active().text_dim, crate::theme::active().warn);
        if let Some(Some(path)) = crate::file_dialog::take(LIST_FILE_KEY) {
            self.read_list(ui.ctx(), list, move || std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display())));
        }
        match self.reading.as_ref().map(|r| r.try_recv()) {
            Some(Ok(Ok(table))) => {
                self.reading = None;
                asked = ReferenceRequest::Install(Box::new(table));
            }
            Some(Ok(Err(e))) => {
                self.reading = None;
                self.error = Some(e);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.reading = None;
                self.error = Some(ide("The list could not be read.").to_string());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        ui.label(ide("Flags the names of a column that are on the list, with the list's date. Screening runs in your Backend: no name is sent anywhere."));
        ui.label(ide("A match is a reason to look, not a finding: different people and companies share names."));
        ui.label(egui::RichText::new(ide("The list changes every few days. Install it again to update it.")).color(dim).small());
        ui.add_space(6.0);
        ui.hyperlink_to(ide("The publisher's page"), list.page());
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(e.as_str()).color(warn));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let idle = self.reading.is_none();
            if ui.add_enabled(idle, egui::Button::new(ide("Choose the downloaded file…"))).clicked() {
                let exts: &[&str] = match list {
                    List::Ofac => &["zip", "xml", "ZIP", "XML"],
                    List::Eu => &["csv", "CSV"],
                };
                crate::file_dialog::open_file(ui.ctx(), LIST_FILE_KEY, list.title(), exts);
            }
            if ui.add_enabled(idle, egui::Button::new(ide("Download it now"))).on_hover_text(list.url()).clicked() {
                self.read_list(ui.ctx(), list, move || cobolt_project_tools::sanctions::download(list));
            }
            if ui.button(tr.ins_btn_cancel).clicked() {
                asked = ReferenceRequest::Close;
            }
            if !idle {
                ui.spinner();
                ui.label(egui::RichText::new(ide("Reading the list. A download can take some minutes.")).color(dim).small());
            }
        });
        asked
    }

    /// The dialog's body, which the tests draw in a plain panel.
    pub fn body(&mut self, ui: &mut egui::Ui, project_dir: &std::path::Path, tr: &Tr) -> ReferenceRequest {
        let mut asked = ReferenceRequest::None;
        let dim = crate::theme::active().text_dim;
        let warn = crate::theme::active().warn;
        ui.label(egui::RichText::new(ide("A reference table is a CSV an Enrich step of a query looks rows up in. Its lookups run in the Backend.")).color(dim).small());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(ide("Data"));
            ui.add_enabled_ui(self.reading.is_none(), |ui| {
                egui::ComboBox::from_id_salt("ref_add_data").width(420.0).selected_text(list_text(self.list)).show_ui(ui, |ui| {
                    for l in std::iter::once(None).chain(List::ALL.map(Some)) {
                        if ui.selectable_value(&mut self.list, l, list_text(l)).clicked() {
                            self.error = None;
                        }
                    }
                });
            });
        });
        ui.add_space(6.0);
        if let Some(list) = self.list {
            return self.list_body(ui, list, tr);
        }
        let mut picked = None;
        egui::Grid::new("ref_add_head").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label(ide("CSV file"));
            let shown = self.file.clone().unwrap_or_else(|| ide("Choose a CSV file of the project.").to_string());
            egui::ComboBox::from_id_salt("ref_add_file").width(420.0).selected_text(shown).show_ui(ui, |ui| {
                if self.files.is_empty() {
                    ui.label(ide("The project has no CSV file outside insights/reference/."));
                }
                for f in &self.files {
                    if ui.selectable_label(self.file.as_deref() == Some(f), f).clicked() {
                        picked = Some(f.clone());
                    }
                }
            });
            ui.end_row();
            ui.label(tr.ins_name);
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(420.0));
            ui.end_row();
            ui.label(ide("Label"));
            ui.add(egui::TextEdit::singleline(&mut self.label).desired_width(420.0).hint_text(ide("What it adds from what, in one line")));
            ui.end_row();
            ui.label(ide("Match"));
            egui::ComboBox::from_id_salt("ref_add_match").width(420.0).selected_text(match_text(self.matching)).show_ui(ui, |ui| {
                for m in [Match::Exact, Match::Folded, Match::IpRange, Match::Screening] {
                    ui.selectable_value(&mut self.matching, m, match_text(m));
                }
            });
            ui.end_row();
            ui.label(ide("Source"));
            ui.add(egui::TextEdit::singleline(&mut self.source).desired_width(420.0).hint_text(ide("Where the data comes from")));
            ui.end_row();
            ui.label(ide("Licence"));
            ui.add(egui::TextEdit::singleline(&mut self.licence).desired_width(420.0).hint_text(ide("An SPDX identifier, such as CC0-1.0")));
            ui.end_row();
        });
        if let Some(f) = picked {
            self.choose(project_dir, &f);
        }
        if !self.columns.is_empty() {
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                egui::Grid::new("ref_add_columns").num_columns(3).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for h in [ide("Column"), ide("Key"), tr.dsw_col_sensitivity] {
                        ui.label(egui::RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (i, c) in self.columns.iter_mut().enumerate() {
                        ui.label(&c.name);
                        ui.checkbox(&mut c.key, "");
                        if c.key {
                            ui.label(egui::RichText::new(ide("read by the lookup")).color(dim).small());
                        } else {
                            let mut level = c.sensitivity;
                            let r = egui::ComboBox::from_id_salt(("ref_add_sens", i))
                                .width(110.0)
                                .selected_text(crate::panels::insight_datasource::sensitivity_text(tr, level))
                                .show_ui(ui, |ui| {
                                    for s in [Sensitivity::Unrestricted, Sensitivity::Internal, Sensitivity::Personal, Sensitivity::Special] {
                                        ui.selectable_value(&mut level, s, crate::panels::insight_datasource::sensitivity_text(tr, s));
                                    }
                                })
                                .response;
                            if let Some(why) = &c.why {
                                r.on_hover_text(why);
                            }
                            if level != c.sensitivity {
                                c.sensitivity = level;
                                c.chosen = true;
                            }
                        }
                        ui.end_row();
                    }
                });
            });
        }
        let ready = self.table();
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(e.as_str()).color(warn));
        } else if let (Err(why), Some(_)) = (&ready, &self.file) {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(why.as_str()).color(dim).small());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let add = ui.add_enabled(ready.is_ok(), egui::Button::new(ide("Add")));
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(egui::Id::new("ref_add_button"), add.rect));
            if add.clicked() {
                if let Ok(t) = &ready {
                    asked = ReferenceRequest::Add(Box::new(t.clone()));
                }
            }
            if ui.button(tr.ins_btn_cancel).clicked() {
                asked = ReferenceRequest::Close;
            }
        });
        asked
    }
}

/// The table name a file proposes: its stem, lower case, every other character an `_`, starting with a letter.
pub fn table_name(rel: &str) -> String {
    let stem = std::path::Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let mut out: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    let out = out.trim_matches('_').to_string();
    if out.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        out
    } else {
        format!("t_{out}")
    }
}

fn match_text(m: Match) -> &'static str {
    match m {
        Match::Exact => ide("Exact"),
        Match::Folded => ide("Folded: ignores case, accents, spaces and punctuation"),
        Match::IpRange => ide("IP range: finds the range an address is in"),
        Match::Screening => ide("Screening: finds the closest name on a list"),
    }
}

fn list_text(list: Option<List>) -> &'static str {
    match list {
        None => ide("A CSV file of the project"),
        Some(List::Ofac) => ide("Sanctions list: OFAC SDN (United States)"),
        Some(List::Eu) => ide("Sanctions list: European Union, financial sanctions"),
    }
}

/// The status line after a list is installed: its provider, its names and its date.
pub fn installed_text(answer: &serde_json::Value) -> String {
    idef(
        "Sanctions list {} installed: {} names, dated {}.",
        &[&answer["provider"].as_str().unwrap_or_default(), &answer["rows"].as_u64().unwrap_or_default(), &answer["listDate"].as_str().unwrap_or_default()],
    )
}

/// The status line after a table is added: its provider and rows, and each sensitivity `add` proposed.
pub fn added_text(answer: &serde_json::Value) -> String {
    let mut line = idef("Reference table {} added: {} rows.", &[&answer["provider"].as_str().unwrap_or_default(), &answer["rows"].as_u64().unwrap_or_default()]);
    if let Some(p) = answer["proposed"].as_object() {
        for (col, v) in p {
            line.push_str(&format!(" {col}: {}.", v["why"].as_str().unwrap_or_default()));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_proposes_a_tables_name() {
        assert_eq!(table_name("data/Postal Regions-2026.csv"), "postal_regions_2026");
        assert_eq!(table_name("data/2026 rates.csv"), "t_2026_rates");
    }

    /// Spec 118 T18: choosing a CSV lists its columns, the first ticked as the key, each other column with the
    /// sensitivity its name and rows propose; the table Add writes declares what was proposed or chosen, and an IP
    /// range needs a key of two columns.
    #[test]
    fn a_csv_is_chosen_and_its_columns_proposed() {
        let dir = std::env::temp_dir().join(format!("prc-refdlg-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/suppliers.csv"), "code,rating,contact_email,notes\nA1,5,a@x.com,ok\nB2,3,b@y.org,\nC3,4,c@z.net,late\n").unwrap();
        let mut d = ReferenceDialog::new(&dir);
        assert_eq!(d.files, vec!["data/suppliers.csv".to_string()]);
        assert!(d.table().is_err(), "nothing chosen yet");
        d.choose(&dir, "data/suppliers.csv");
        assert_eq!(d.name, "suppliers");
        let keys: Vec<bool> = d.columns.iter().map(|c| c.key).collect();
        assert_eq!(keys, vec![true, false, false, false]);
        let email = &d.columns[2];
        assert_eq!(email.sensitivity, Sensitivity::Personal);
        assert!(email.why.as_deref().is_some_and(|w| w.contains("email")), "{:?}", email.why);
        d.columns[3].sensitivity = Sensitivity::Internal;
        d.columns[3].chosen = true;
        let t = d.table().unwrap();
        assert_eq!(t.key, vec!["code".to_string()]);
        assert_eq!(t.columns, vec![("contact_email".into(), None, Some("personal".into())), ("notes".into(), None, Some("internal".into()))]);
        d.matching = Match::IpRange;
        assert!(d.table().unwrap_err().contains("two columns"));
        d.matching = Match::Screening;
        assert!(d.table().is_ok(), "one key column: the names");
        d.columns[1].key = true;
        assert!(d.table().unwrap_err().contains("one column"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Spec 118 T13: an official list is read on a worker and comes back as the table to install; a file that is not
    /// the list says so in the dialog, which stays open. Drawing it starts no download.
    #[test]
    fn an_official_list_is_read_on_a_worker_and_asked_to_be_installed() {
        crate::ui_text::begin(crate::i18n::Language::English);
        let dir = tempfile::tempdir().unwrap();
        let tr = crate::i18n::Language::English.tr();
        let ctx = egui::Context::default();
        let mut d = ReferenceDialog::new(dir.path());
        d.list = Some(List::Eu);
        let mut frame = |d: &mut ReferenceDialog| {
            let mut asked = ReferenceRequest::None;
            ctx.run_ui(egui::RawInput::default(), |ui| asked = d.body(ui, dir.path(), &tr)).textures_delta.clear();
            asked
        };
        assert_eq!(frame(&mut d), ReferenceRequest::None);
        assert!(d.reading.is_none(), "only a click downloads");
        // Its longest texts wrap inside the window, in every language.
        for lang in crate::i18n::Language::ALL {
            crate::ui_text::begin(*lang);
            let mut width = 0.0;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_max_width(640.0);
                let left = ui.min_rect().left();
                d.body(ui, dir.path(), &lang.tr());
                width = ui.min_rect().right() - left;
            })
            .textures_delta
            .clear();
            assert!(width <= 641.0, "{lang:?}: {width}");
        }
        crate::ui_text::begin(crate::i18n::Language::English);
        let mut wait = |d: &mut ReferenceDialog| {
            for _ in 0..500 {
                let asked = frame(d);
                if d.reading.is_none() {
                    return asked;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the list was never read");
        };
        d.read_list(&egui::Context::default(), List::Eu, || Ok(b"a;b\n1;2\n".to_vec()));
        assert_eq!(wait(&mut d), ReferenceRequest::None);
        assert!(d.error.as_deref().is_some_and(|e| e.contains("not the EU's")), "{:?}", d.error);
        let csv = "fileGenerationDate;Entity_EU_ReferenceNumber;Entity_SubjectType;Entity_Regulation_Programme;NameAlias_WholeName;NameAlias_Remark\n16/12/2026;EU.1.1;E;ALPHA;Zorvane Maritime;\n";
        d.read_list(&egui::Context::default(), List::Eu, move || Ok(csv.as_bytes().to_vec()));
        let ReferenceRequest::Install(t) = wait(&mut d) else { panic!("{:?}", d.error) };
        assert_eq!((t.name.as_str(), t.release.as_deref()), ("sanctions_eu", Some("2026-12-16")));
        assert!(d.error.is_none());
    }
}
