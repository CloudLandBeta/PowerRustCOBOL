// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M14 (§12.7, R11): **a page printed in a batch**, a paper report page or a dashboard as its sheets, by the operator's `insight print` (T82) and by a
//! Backend program that calls the generated INSIGHT-PRINT (T83). Both are one [`Job`]: what is asked, the rows read part
//! by part, or visual by visual, from INSIGHT-SERVICE by whoever holds the job, and the files the rows make. Nothing here reads a data source or
//! applies a policy: a job has only the rows the service answered to the identity it was asked as (A13).
//!
//! The PDF writer is given by the host ([`WritePages`]), as the reader of a data program's files is, so an application that
//! has no Backend links none.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::cross::{Slicer, SlicerValues};
use crate::export::{self, Format, Table};
use crate::fields::PageField;
use crate::model::{ColumnType, Page, RowSource};
use crate::paper::data::{BoardData, Kept};
use crate::paper::Data;
use crate::player::{Answered, Next, PageParts, PlayerDoc, PlayerInsight};
use crate::service::{plain_name, printable, refusal, About, Drafts, QUERY_LAYOUT};

/// What a batch run is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    pub insight: String,
    /// The page's id, or the name on its tab.
    pub page: String,
    /// `live`, a version's number, or `draft` (a development run's only).
    pub version: String,
    /// Now, on the clock of the computer that prints (`YYYY-MM-DD…`): what a filter that follows the calendar starts with.
    pub now: String,
    /// A field and its values separated by commas, or on a number or a date `FROM..TO`.
    pub filters: Vec<(String, String)>,
    /// A parameter of the insight and its values separated by commas ([`crate::parameters`]).
    pub params: Vec<(String, String)>,
    /// A file for each value of this field, of a paper report page.
    pub split_by: Option<String>,
    /// The folder, or without a split a `.pdf` file.
    pub out: PathBuf,
}

/// What the host writes: the files of one run, all of one page.
pub struct Pages<'a> {
    pub doc: &'a PlayerDoc,
    pub page: &'a Page,
    /// What the visuals of a dashboard page show: its one file.
    pub board: Option<&'a BoardData>,
    /// Whom the rows were read for, and the policies they have.
    pub user: &'a str,
    pub access: &'a str,
    /// A locale tag, such as `pt-BR`.
    pub language: &'a str,
    pub folder: &'a Path,
    /// Each file's name, and its rows of a paper report page.
    pub files: &'a [(String, Data)],
}

/// One file written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    pub sheets: usize,
    /// What did not print as asked, a line for each.
    pub problems: Vec<String>,
}

/// Writes the files of a run: every one is laid out before the first is written, and none is ever found half written. Each
/// is added to the list as it is written, so the list is right when a later one fails.
pub type WritePages = fn(&Pages, &mut Vec<Written>) -> Result<(), String>;

/// A batch run: opened, then given the answer to each [`Job::ask`] until there is none, then written.
#[derive(Debug)]
pub struct Job {
    doc: PlayerDoc,
    page: usize,
    version: String,
    slicers: Vec<Slicer>,
    parts: PageParts,
    /// The row the next part starts from; `None` once every row is here.
    next: Option<usize>,
    /// A dashboard page's data, in place of the rows.
    board: Option<BoardData>,
    split_by: Option<String>,
    out: PathBuf,
}

impl Job {
    /// Finds the page `asked` names in the version this Backend serves under `root`.
    pub fn open(root: &Path, asked: &Asked, drafts: Drafts) -> Result<Job, String> {
        let (mut doc, version) = printable(root, &asked.insight, &asked.version, drafts).map_err(|e| e.message)?;
        give(&mut doc, &asked.params)?;
        let page = page_of(&doc, &asked.page)?;
        let slicers = slicers(&doc, &doc.insight.pages[page], &asked.filters, &asked.now)?;
        let shown = &doc.insight.pages[page];
        if shown.paper.is_none() && asked.split_by.is_some() {
            return Err(format!("The page {} is a dashboard. It prints whole, so it cannot be split.", shown.name));
        }
        let board = shown.paper.is_none().then(|| BoardData::start(&doc, shown, Kept { cross: Vec::new(), slicers: slicers.clone() }));
        let mut parts = PageParts::default();
        let kept = doc.inline_rows(shown);
        let next = (board.is_none() && kept.is_none()).then_some(0);
        parts.data = kept.unwrap_or_default();
        Ok(Job { page, version, slicers, parts, next, board, split_by: asked.split_by.clone(), out: asked.out.clone(), doc })
    }

    pub fn page(&self) -> &Page {
        &self.doc.insight.pages[self.page]
    }

    pub fn insight(&self) -> &PlayerInsight {
        &self.doc.insight
    }

    /// The version printed: a number, or `draft`.
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn rows(&self) -> usize {
        self.board.as_ref().map_or(self.parts.data.rows.len(), BoardData::rows)
    }

    /// What the page shows, once every row is here: as an export has it.
    pub fn tables(&self) -> Vec<Table> {
        match &self.board {
            Some(board) => export::of_board(&self.doc, self.page(), board),
            None => vec![export::of_rows(self.page(), &self.fields(), &self.parts.data)],
        }
    }

    /// What of the page has no data, a line for each.
    pub fn left_out(&self) -> Vec<String> {
        self.board.as_ref().map(|b| export::left_out(self.page(), b)).unwrap_or_default()
    }

    /// Writes [`Job::tables`] in the run's folder, named after the page, and answers the files.
    pub fn write_data(&self, format: Format) -> Result<Vec<PathBuf>, String> {
        let texts = export::files(format, &self.doc, &self.version, self.page(), &self.tables());
        let files: Vec<_> = texts.into_iter().map(|(part, text)| (part, text.into_bytes())).collect();
        export::save(&self.out.join(format!("{}.{}", self.page().id, format.extension())), &files)
    }

    /// The fields of a paper report page's query.
    fn fields(&self) -> Vec<PageField> {
        match self.page().paper.as_ref().map(|p| &p.rows) {
            Some(RowSource::Query(q)) => self.doc.fields.get(q).cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The `INSIGHT-QUERY` to call INSIGHT-SERVICE with next; `None` once every row is here.
    pub fn ask(&self) -> Option<Value> {
        if let Some(board) = &self.board {
            return board.ask(&self.doc, self.page(), &self.version);
        }
        self.doc.rows_record(self.page(), &self.version, &self.slicers, self.next?)
    }

    /// Takes the `INSIGHT-ANSWER` to the last [`Job::ask`].
    pub fn answered(&mut self, answer: &Value) -> Result<(), String> {
        if let Some(board) = &mut self.board {
            return board.answered(answer);
        }
        let fields = self.fields();
        let answer = Answered::read(answer).map_err(|e| e.message)?;
        self.next = match self.parts.add(answer, &fields).map_err(|e| e.message)? {
            Next::Ask(from) => Some(from),
            Next::Done => None,
        };
        Ok(())
    }

    /// Writes the files with `by` and lists them in `written`: none for a split that has no rows. `user` is whom the run is
    /// for, when no answer said.
    pub fn write(&self, by: WritePages, user: &str, language: &str, written: &mut Vec<Written>) -> Result<(), String> {
        let (folder, files) = self.files(user)?;
        let user = if self.parts.user.is_empty() { user } else { &self.parts.user };
        by(&Pages { doc: &self.doc, page: self.page(), board: self.board.as_ref(), user, access: &self.parts.access, language, folder: &folder, files: &files }, written)
    }

    /// The folder and the files the rows make.
    fn files(&self, user: &str) -> Result<(PathBuf, Vec<(String, Data)>), String> {
        let (page, data) = (self.page(), &self.parts.data);
        let Some(field) = &self.split_by else {
            let named = is_pdf(&self.out) && !self.out.is_dir();
            let (folder, name) = match (named, self.out.file_name()) {
                (true, Some(name)) => (self.out.parent().map(Path::to_path_buf).unwrap_or_default(), name.to_string_lossy().into_owned()),
                _ => (self.out.clone(), format!("{}.pdf", page.id)),
            };
            return Ok((folder, vec![(name, data.clone())]));
        };
        if data.rows.is_empty() {
            return Ok((self.out.clone(), Vec::new()));
        }
        let split = data.split(field).ok_or_else(|| format!("The page {} does not print the field {field}, so it cannot be split by it.", page.name))?;
        if split.len() == 1 && split[0].0.is_empty() {
            return Err(format!("No row of the page {} has a value in {field}, or {user} may not see it, so it cannot be split by it.", page.name));
        }
        let mut taken = HashSet::new();
        Ok((self.out.clone(), split.into_iter().map(|(value, data)| (file_name(&page.id, &value, &mut taken), data)).collect()))
    }
}

fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// The page asked for, by its id or by the name on its tab.
fn page_of(doc: &PlayerDoc, asked: &str) -> Result<usize, String> {
    let pages = &doc.insight.pages;
    let found = pages.iter().position(|p| p.id == asked.trim()).or_else(|| pages.iter().position(|p| p.name.eq_ignore_ascii_case(asked.trim())));
    found.ok_or_else(|| {
        let names: Vec<&str> = pages.iter().map(|p| p.name.as_str()).collect();
        format!("{} has no page {asked}. It has {}.", doc.insight.id, names.join(", "))
    })
}

/// Gives `doc` its parameters. Whoever prints names them on purpose, so one it does not have is refused here.
fn give(doc: &mut PlayerDoc, params: &[(String, String)]) -> Result<(), String> {
    let mut given = crate::parameters::Given::new();
    for (name, text) in params {
        let name = name.trim().to_ascii_lowercase();
        if !doc.insight.parameters.iter().any(|p| p.name == name) {
            return Err(format!("The insight {} has no parameter {}.", doc.insight.name, plain_name(&name)));
        }
        given.entry(name).or_default().extend(listed(text));
    }
    doc.give(&given).into_iter().next().map_or(Ok(()), Err)
}

/// The filters the page is printed with: the insight's own defaults, but on a field `filters` names, what they say. On a
/// number or a date, `FROM..TO` is a range, either end of which may be left out.
fn slicers(doc: &PlayerDoc, page: &Page, filters: &[(String, String)], now: &str) -> Result<Vec<Slicer>, String> {
    let fields: Vec<&PageField> = match page.paper.as_ref().map(|p| &p.rows) {
        Some(RowSource::Query(q)) => doc.fields.get(q).into_iter().flatten().collect(),
        Some(RowSource::Inline(_)) => Vec::new(),
        // A filter reaches the visuals whose query has its field, as on the page.
        None => page.visuals.iter().flat_map(|v| doc.fields_of(v)).collect(),
    };
    let mut asked: Vec<SlicerValues> = Vec::new();
    for (name, text) in filters {
        let field = fields.iter().find(|f| f.name == *name).ok_or_else(|| format!("A filter names {name}, which is not a field the page {} reads.", page.name))?;
        let twice = || format!("The filters give {name} twice, once as a range.");
        let range = matches!(field.ty, ColumnType::Integer | ColumnType::Decimal | ColumnType::Date).then(|| text.split_once("..")).flatten();
        if let Some((from, to)) = range {
            if asked.iter().any(|s| s.field == *name) {
                return Err(twice());
            }
            let end = |t: &str| Some(t.trim().to_string()).filter(|t| !t.is_empty());
            asked.push(SlicerValues { field: name.clone(), values: Vec::new(), from: end(from), to: end(to) });
            continue;
        }
        let values = listed(text).into_iter();
        match asked.iter_mut().find(|s| s.field == *name) {
            Some(s) if s.from.is_some() || s.to.is_some() => return Err(twice()),
            Some(s) => s.values.extend(values),
            None => asked.push(SlicerValues { field: name.clone(), values: values.collect(), from: None, to: None }),
        }
    }
    // An empty filter would be no filter, and print every row.
    if let Some(s) = asked.iter().find(|s| s.values.is_empty() && s.from.is_none() && s.to.is_none()) {
        return Err(format!("The filter on {} has no value.", s.field));
    }
    let mut all = doc.starting_slicers(now);
    all.retain(|s| !asked.iter().any(|a| a.field == s.field));
    let typed = doc.slicers_of(&asked);
    if typed.len() < asked.len() {
        return Err("A filter has a value that is not one of its field's.".into());
    }
    all.extend(typed);
    Ok(all)
}

/// The values of a list separated by commas, without the empty ones. One that begins with `"` ends at the next `"`, so it may
/// hold a comma; `""` in it is one quote.
fn listed(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let mut value = String::new();
        if let Some(mut quoted) = rest.strip_prefix('"') {
            loop {
                let Some((part, after)) = quoted.split_once('"') else {
                    value.push_str(quoted);
                    rest = "";
                    break;
                };
                value.push_str(part);
                if let Some(more) = after.strip_prefix('"') {
                    value.push('"');
                    quoted = more;
                } else {
                    rest = after;
                    break;
                }
            }
        }
        let (part, after) = rest.split_once(',').unwrap_or((rest, ""));
        value.push_str(part);
        rest = after.trim_start();
        values.push(value.trim().to_string());
    }
    values.retain(|v| !v.is_empty());
    values
}

/// The file of one value of the split: letters, digits, `-`, `_` and `.` of the value, whatever it is, so no value names a
/// path. Two values that come to one name, on a disk that takes `A` and `a` as one too, are numbered.
fn file_name(page: &str, value: &str, taken: &mut HashSet<String>) -> String {
    let clean: String = value.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' }).take(80).collect();
    let stem = format!("{page}-{}", if clean.is_empty() { "blank" } else { &clean });
    let mut name = stem.clone();
    let mut n = 2;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{stem}-{n}");
        n += 1;
    }
    format!("{name}.pdf")
}

// ── INSIGHT-PRINT, in a Backend program (T83) ────────────────────────────────────────────────────

/// The filters `INSIGHT-PRINT-REQUEST` has room for.
pub const FILTERS: usize = 16;

/// The parameters it has room for.
pub const PARAMS: usize = 16;

/// `INSIGHT-PRINT-REQUEST` as `COBOL::"INSIGHT-PRINT-OPEN"` reads the group: each field's width, in order, then
/// [`FILTERS`] times [`FILTER_LAYOUT`], [`PARAM_COUNT`], and [`PARAMS`] times [`PARAM_LAYOUT`]. `cobolt-codegen`'s copybook is the same layout; a test holds the two equal.
pub const REQUEST_LAYOUT: [(&str, usize); 5] = [("IP-VERSION", 16), ("IP-FOLDER", 256), ("IP-SPLIT-BY", 30), ("IP-LANGUAGE", 16), ("IP-FILTER-COUNT", 3)];
pub const FILTER_LAYOUT: [(&str, usize); 2] = [("IP-F-FIELD", 30), ("IP-F-VALUES", 256)];
pub const PARAM_COUNT: (&str, usize) = ("IP-PARAM-COUNT", 3);
pub const PARAM_LAYOUT: [(&str, usize); 2] = [("IP-P-NAME", 30), ("IP-P-VALUES", 256)];

/// Where the files go when `IP-FOLDER` is blank: a folder of its own in here for each print ([`own_folder`]).
pub const FOLDER: &str = "data/prints";

/// The built-ins' statuses: call INSIGHT-SERVICE with the query; every row is here; the files are written; a split had no
/// rows; refused.
pub const ASK: &str = "00";
pub const READ: &str = "10";
pub const WRITTEN: &str = "00";
pub const NO_ROWS: &str = "20";
pub const REFUSED: &str = "90";

/// What a job in a Backend program needs beside its rows.
#[derive(Debug)]
pub struct Called {
    job: Job,
    /// The folder or file as the program named it, for the path it is answered.
    named: PathBuf,
    language: String,
}

/// What a built-in of INSIGHT-PRINT answers: its status, the `INSIGHT-QUERY` to ask next, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub status: &'static str,
    pub query: Vec<u8>,
    pub message: String,
    pub audit: Audit,
}

/// What the engine reports for the server's `audit` record: a code, a note of [`refusal`] and the names asked for.
pub type Audit = Option<(u32, &'static str, About)>;

/// What `COBOL::"INSIGHT-PRINT-WRITE"` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Printed {
    pub status: &'static str,
    pub message: String,
    pub sheets: usize,
    pub files: usize,
    /// The file, or the folder of a split, as the program can open it.
    pub path: String,
    pub audit: Audit,
}

fn refused<T>(message: impl Into<String>) -> Result<T, String> {
    Err(message.into())
}

/// `COBOL::"INSIGHT-PRINT-OPEN" ( insight page format request root … )`: the job, and its first step. `anchor` makes a path
/// of the Backend's folder whole.
pub fn open(insight: &str, page: &str, format: &str, request: &[u8], root: &str, drafts: Drafts, now: &str, anchor: fn(&str) -> String) -> (Option<Called>, Step) {
    let opened = || -> Result<Called, String> {
        if !matches!(format.trim(), "") && !format.trim().eq_ignore_ascii_case("pdf") {
            return refused(format!("A page is printed as PDF, not {}.", format.trim()));
        }
        let mut at = 0;
        let mut field = |width: usize| {
            let (from, to) = (at.min(request.len()), (at + width).min(request.len()));
            at += width;
            // A new group that was never filled holds spaces, or zeros when a program initialized it to them.
            String::from_utf8_lossy(&request[from..to]).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()
        };
        let [version, folder, split_by, language, count] = REQUEST_LAYOUT.map(|(_, width)| field(width));
        let table = |field: &mut dyn FnMut(usize) -> String, name: &str, count: &str, most: usize, what: &str, layout: [(&str, usize); 2]| -> Result<Vec<(String, String)>, String> {
            let count: usize = if count.is_empty() { 0 } else { count.parse().map_err(|_| format!("{name} is “{count}”, not a number."))? };
            if count > most {
                return refused(format!("{name} is {count}: a report has at most {most} {what}."));
            }
            let mut all: Vec<(String, String)> = (0..most).map(|_| (field(layout[0].1), field(layout[1].1))).collect();
            all.truncate(count);
            Ok(all)
        };
        let filters = table(&mut field, "IP-FILTER-COUNT", &count, FILTERS, "filters", FILTER_LAYOUT)?;
        // A program compiled before parameters passes a shorter group: it gives none.
        let count = field(PARAM_COUNT.1);
        let params = table(&mut field, PARAM_COUNT.0, &count, PARAMS, "parameters", PARAM_LAYOUT)?;
        let named = if folder.is_empty() { own_folder() } else { in_data(&folder)? };
        let asked = Asked {
            insight: insight.trim().to_string(),
            page: page.trim().to_string(),
            version: if version.is_empty() { "live".into() } else { version },
            now: now.to_string(),
            filters,
            params,
            split_by: Some(split_by).filter(|f| !f.is_empty()),
            out: anchor(&named.to_string_lossy()).into(),
        };
        let job = Job::open(Path::new(&anchor(root.trim())), &asked, drafts)?;
        Ok(Called { job, named, language: if language.is_empty() { "en-US".into() } else { language } })
    };
    match opened() {
        Ok(called) => {
            let step = called.step();
            (Some(called), step)
        }
        Err(message) => {
            let about = About { insight: plain_name(insight.trim()), page: plain_name(page.trim()), ..About::default() };
            (None, Step { status: REFUSED, message, audit: Some((90, refusal::PRINT, about)), ..Step::default() })
        }
    }
}

/// A folder no other print writes in: two callers who print the same page at once have different rows, and neither may be
/// handed the other's file.
fn own_folder() -> PathBuf {
    static PRINTS: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    Path::new(FOLDER).join(format!("{now:x}-{:x}-{:x}", std::process::id(), PRINTS.fetch_add(1, Ordering::Relaxed)))
}

/// `folder` when it is a path inside the Backend's `data` folder: a program, or a caller whose words it passes on, writes
/// nowhere else.
fn in_data(folder: &str) -> Result<PathBuf, String> {
    let path = Path::new(folder);
    let mut steps = path.components();
    let inside = !folder.contains(['\\', ':']) && steps.next() == Some(Component::Normal("data".as_ref())) && steps.all(|c| matches!(c, Component::Normal(_)));
    if inside {
        Ok(path.to_path_buf())
    } else {
        refused(format!("INSIGHT-PRINT writes in the Backend's data folder, such as {FOLDER}, not in “{folder}”."))
    }
}

impl Called {
    fn about(&self) -> About {
        About { insight: plain_name(&self.job.insight().id), version: plain_name(self.job.version()), page: plain_name(&self.job.page().id), visual: String::new() }
    }

    /// `COBOL::"INSIGHT-PRINT-ROWS" ( ia-status ia-message ia-json … )`: the service's answer taken, and the next step.
    pub fn rows(&mut self, status: &str, message: &str, json: &str) -> Step {
        let answer = serde_json::json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-JSON": json });
        match self.job.answered(&answer) {
            Ok(()) => self.step(),
            Err(message) => Step { status: REFUSED, message, ..Step::default() },
        }
    }

    fn step(&self) -> Step {
        let Some(ask) = self.job.ask() else { return Step { status: READ, ..Step::default() } };
        match query_record(&ask) {
            Ok(query) => Step { status: ASK, query, ..Step::default() },
            Err(message) => Step { status: REFUSED, message, ..Step::default() },
        }
    }

    /// `COBOL::"INSIGHT-PRINT-WRITE" ( … )`: the files, written with the host's writer.
    pub fn write(&self, by: Option<WritePages>, user: &str) -> Printed {
        let Some(by) = by else {
            return Printed { status: REFUSED, message: "INSIGHT-PRINT is for programs that run on the backend.".into(), ..Printed::default() };
        };
        let mut written = Vec::new();
        let outcome = self.job.write(by, user, &self.language, &mut written);
        let mut out = Printed { status: WRITTEN, sheets: written.iter().map(|w| w.sheets).sum(), files: written.len(), ..Printed::default() };
        if let Err(message) = outcome {
            return Printed { status: REFUSED, message, audit: Some((90, refusal::PRINT, self.about())), ..out };
        }
        if written.is_empty() {
            return Printed { status: NO_ROWS, message: "There are no rows to print.".into(), ..out };
        }
        let file = written[0].path.file_name();
        let path = if self.job.split_by.is_some() || file == self.named.file_name() { self.named.clone() } else { self.named.join(file.unwrap_or_default()) };
        out.path = path.to_string_lossy().replace('\\', "/");
        out.audit = Some((0, refusal::PRINTED, self.about()));
        out.message = written.iter().flat_map(|w| w.problems.iter()).next().cloned().unwrap_or_default();
        out
    }
}

/// An `INSIGHT-QUERY` as the bytes of its group. A number is written with its zeros, as a program holds one.
fn query_record(ask: &Value) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for (name, width) in QUERY_LAYOUT {
        let mut bytes = match &ask[name] {
            Value::Number(n) => format!("{:0>width$}", n.to_string()).into_bytes(),
            v => v.as_str().unwrap_or_default().as_bytes().to_vec(),
        };
        if bytes.len() > width {
            return refused(format!("The filters of this report are longer than the {width} characters {name} holds."));
        }
        bytes.resize(width, b' ');
        out.extend(bytes);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_value_names_a_path_or_another_values_file() {
        let mut taken = HashSet::new();
        let mut name = |v: &str| file_name("invoice", v, &mut taken);
        assert_eq!(name("A-100"), "invoice-A-100.pdf");
        assert_eq!(name("a-100"), "invoice-a-100-2.pdf", "one file on a disk that ignores case");
        assert_eq!(name("../../etc/passwd"), "invoice-..-..-etc-passwd.pdf");
        assert_eq!(name("São Paulo"), "invoice-São-Paulo.pdf");
        assert_eq!((name(""), name("  ")), ("invoice-blank.pdf".into(), "invoice-blank-2.pdf".into()));
        assert!(name(&"9".repeat(500)).len() < 100);
    }

    #[test]
    fn a_quoted_value_may_hold_a_comma() {
        assert_eq!(listed("South, São Paulo ,,"), ["South", "São Paulo"]);
        assert_eq!(listed(r#""Acme, Inc.", North,"The ""Blue"" Shop" "#), ["Acme, Inc.", "North", "The \"Blue\" Shop"]);
        assert_eq!(listed(r#""Acme, Inc."#), ["Acme, Inc."]);
        assert_eq!(listed(r#"6" pipe"#), ["6\" pipe"]);
        assert!(listed(" , ").is_empty() && listed(r#""""#).is_empty());
    }

    #[test]
    fn a_program_writes_in_the_data_folder_only() {
        for ok in ["data", "data/prints", "data/2026/bill.pdf"] {
            assert!(in_data(ok).is_ok(), "{ok}");
        }
        for no in ["/data", "../data", "data/../insights", "insights", "prints", "C:\\data", "data\\..\\bin", ""] {
            assert!(in_data(no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_print_that_names_no_folder_has_its_own() {
        let (a, b) = (own_folder(), own_folder());
        assert!(a != b && a.starts_with(FOLDER) && in_data(&a.to_string_lossy()).is_ok(), "{a:?} {b:?}");
    }

    #[test]
    fn a_query_fills_its_group() {
        let ask = serde_json::json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": "bills", "IQ-VERSION": "2", "IQ-PAGE": "bill", "IQ-VISUAL": "@rows", "IQ-FILTERS-LEN": 2, "IQ-FILTERS": "{}" });
        let r = query_record(&ask).unwrap();
        assert_eq!(r.len(), QUERY_LAYOUT.iter().map(|(_, w)| w).sum::<usize>());
        assert!(r.starts_with(b"003bills ") && r[3 + 64 + 16 + 64 + 64..].starts_with(b"000002{} "));
        let long = serde_json::json!({ "IQ-FILTERS": "x".repeat(16_001) });
        assert!(query_record(&long).unwrap_err().contains("IQ-FILTERS"));
    }
}
