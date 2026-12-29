// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What INSIGHT-SERVICE does with a statement it may run (spec 117 §7.1 steps 3–5, T16a).
//!
//! Each data source exposes one logical table, so a statement with a JOIN reads several sources.
//! [`plan`] turns the secured statement into one [`SourceRequest`] per table: the fields it needs
//! and the `=` and `IN` predicates on its columns, with the values carried as values, never as
//! SQL text (§7.1: "Literals in the statement are bound as parameters"). Each data program writes
//! its own physical statement from its request, and hands its rows back as text, one value per
//! field, in the request's field order.
//!
//! [`Plan::combine`] then does what the federation built-ins of §7.1 describe (join, aggregate,
//! sort, limit) over those rows: hash joins on the `ON` keys, every predicate applied again after
//! the joins (so a `LEFT JOIN` filtered in `WHERE` means what SQL means), the visual's grouping
//! with exact decimal arithmetic, its `ORDER BY` and its `LIMIT`. A SQL source may have its rows added
//! up by its database first ([`crate::grouped`]): the runner does the same with its groups. COBOL drives each step; this is
//! only the arithmetic of combining.

use crate::decimal::Dec;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::fields::Catalog;
use crate::flow::{self, Curated, FlowContext};
use crate::formula::EvalContext;
use crate::grouped::{note, unfold, Candidate, Cell, Fold, Grouped, Grouping, Use, Uses, ONE_GROUP};
use crate::model::{ColumnType, Sort, SourceKind};
use crate::pivot::{Pivot, Totals};
use crate::service::Refused;
use crate::sql::{Aggregate, ColumnRef, JoinKind, Literal, Predicate, Sent, SentItem};

/// `INSIGHT-REQUEST`'s fields and widths, in order (§7.2, `cobolt-codegen` `insights.rs`). A
/// repeated field is listed once with its width and count.
pub const REQUEST_CONTRACT: u32 = 1;
/// The most fields, filters and groups a request carries (the copybook's `OCCURS`).
pub const MAX_FIELDS: usize = 64;
pub const MAX_FILTERS: usize = 32;
pub const MAX_GROUPS: usize = 16;
/// The widths of a name and of a filter's value (`PIC X(30)`, `PIC X(256)`).
pub const NAME_WIDTH: usize = 30;
pub const VALUE_WIDTH: usize = 256;
pub const USER_WIDTH: usize = 128;
/// The record's length: 3 + 30 + 3 + 64×30 + 3 + 32×(30+4+256) + 3 + 16×30 + 9 + 128.
pub const REQUEST_LEN: usize = 3 + NAME_WIDTH + 3 + MAX_FIELDS * NAME_WIDTH + 3 + MAX_FILTERS * (NAME_WIDTH + 4 + VALUE_WIDTH) + 3 + MAX_GROUPS * NAME_WIDTH + 9 + USER_WIDTH;
/// The separator between the values of an `IN` filter in `IR-F-VALUE`, and between the values of
/// a row a data program hands back (as `PARTIQL-FETCH` separates a row's values).
pub const SEPARATOR: char = '\t';

/// One predicate on a column of the request's table: `EQ` with one value, `IN` with several, `GE` and `LE` for a
/// filter's ends (spec 124 R10). A data program pushes what it can to its source and hands back every row the rest
/// may keep: the runner applies all of them again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub field: String,
    pub values: Vec<String>,
    pub test: Test,
}

/// How a [`Filter`] compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    /// Equal to one of the values.
    Is,
    AtLeast,
    AtMost,
}

impl Filter {
    /// `IR-F-OP`: `EQ`, `IN`, `GE` or `LE`.
    pub fn op(&self) -> &'static str {
        match self.test {
            Test::Is if self.values.len() == 1 => "EQ",
            Test::Is => "IN",
            Test::AtLeast => "GE",
            Test::AtMost => "LE",
        }
    }
}

/// What one data program is asked for: `INSIGHT-REQUEST` as a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRequest {
    /// The data source's name: the program is `DS-<source>`.
    pub source: String,
    /// The logical table, and the alias the statement reads it by.
    pub table: String,
    pub alias: String,
    /// The logical columns the statement needs from this table, in the order the rows hold them.
    pub fields: Vec<String>,
    pub filters: Vec<Filter>,
    /// Set only when this table is the whole statement and nothing is aggregated or sorted: the
    /// data program may stop after this many rows.
    pub limit: Option<u64>,
    /// Set for a SQL source whose rows the database can add up: the data program hands groups of rows
    /// ([`crate::grouped`]).
    pub groups: Option<Grouping>,
}

impl SourceRequest {
    /// Whether a row of `n` values answers it: one for each field, or a row of groups when it asks for them.
    fn takes(&self, n: usize) -> bool {
        n == self.fields.len().max(1) || self.groups.as_ref().is_some_and(|g| n == g.width(&self.fields))
    }

    /// The `INSIGHT-REQUEST` record (contract 1), each field padded to its width; `user` is the
    /// caller's subject, for the data program's own checks and audit. `IR-GROUP-COUNT` is 0 when it asks for rows;
    /// one group of them all is the group [`ONE_GROUP`].
    pub fn to_record(&self, user: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(REQUEST_LEN);
        let put = |out: &mut Vec<u8>, text: &str, width: usize| {
            let mut b = text.as_bytes().to_vec();
            b.truncate(width);
            b.resize(width, b' ');
            out.extend(b);
        };
        put(&mut out, &format!("{REQUEST_CONTRACT:03}"), 3);
        put(&mut out, &self.source, NAME_WIDTH);
        put(&mut out, &format!("{:03}", self.fields.len()), 3);
        for i in 0..MAX_FIELDS {
            put(&mut out, self.fields.get(i).map_or("", String::as_str), NAME_WIDTH);
        }
        put(&mut out, &format!("{:03}", self.filters.len()), 3);
        for i in 0..MAX_FILTERS {
            let f = self.filters.get(i);
            put(&mut out, f.map_or("", |f| f.field.as_str()), NAME_WIDTH);
            put(&mut out, f.map_or("", |f| f.op()), 4);
            put(&mut out, &f.map_or(String::new(), |f| f.values.join(&SEPARATOR.to_string())), VALUE_WIDTH);
        }
        let by: Vec<&str> = match &self.groups {
            None => Vec::new(),
            Some(g) if g.by.is_empty() => vec![ONE_GROUP],
            Some(g) => g.by.iter().map(String::as_str).collect(),
        };
        put(&mut out, &format!("{:03}", by.len()), 3);
        for i in 0..MAX_GROUPS {
            put(&mut out, by.get(i).copied().unwrap_or(""), NAME_WIDTH);
        }
        put(&mut out, &format!("{:09}", self.limit.unwrap_or(0).min(999_999_999)), 9);
        put(&mut out, user, USER_WIDTH);
        out
    }
}

/// A column of the answer: its name, and whether its values are numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutColumn {
    pub name: String,
    pub numeric: bool,
}

/// How the runner answers one secured statement: what each data program is asked for, and how
/// their rows become the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub statement: Sent,
    /// What the data programs are asked for, in order: one request per data-source table of the statement, and for
    /// a curated table one per Source step of its flow (spec 118 T6).
    pub requests: Vec<SourceRequest>,
    pub columns: Vec<OutColumn>,
    /// What the statement needs of each of its tables, in FROM-then-JOIN order: the fields its rows hold and the
    /// filters on them. For a data-source table it is that table's request.
    asks: Vec<SourceRequest>,
    /// For each table, whether each of its fields is a number (for comparing and joining).
    numeric_fields: Vec<Vec<bool>>,
    /// For each table, where its rows come from.
    feeds: Vec<Feed>,
    /// The source whose rows the database adds up, if one's are.
    grouped: Option<Grouped>,
    /// What a flow's `TODAY()` reads.
    today: EvalContext,
    /// What must be shown beside the answer: [`Curated::credits`] of the queries it reads.
    credits: Vec<String>,
    /// Set for a paper page's rows, whose answer is a part of them ([`PageRows`]).
    pub page: Option<PageRows>,
    /// Set for the bars over a range's track: the answer, a value and its rows, is folded into them ([`Bars`]).
    pub bars: Option<Bars>,
    /// Set for a visual that shows something else than its groups' totals: a running total, a share, a difference.
    pub calculated: Option<crate::calc::Calculated>,
    /// Set for a pivot table: its order, its first rows and its totals.
    pub pivot: Option<Pivot>,
}

/// Bars of one width from one number to another, and how many rows each has: what a range filter draws over its track. The
/// answer has two columns, `bar` (the first is 0) and `rows`, and no line for a bar without rows.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bars {
    pub from: String,
    pub to: String,
    pub count: u8,
}

impl Bars {
    fn ends(&self) -> Option<(Dec, Dec)> {
        let (from, to) = (Dec::parse(&self.from)?, Dec::parse(&self.to)?);
        (from < to && (1..=100).contains(&self.count)).then_some((from, to))
    }

    /// Two numbers, the second higher, and one to a hundred bars.
    pub fn whole(&self) -> bool {
        self.ends().is_some()
    }

    /// `table` lists values, each with its rows. A number outside the bars belongs to the nearest one.
    fn fold(&self, table: Table) -> Table {
        let mut rows = vec![0i64; usize::from(self.count)];
        let place = |value: &str| -> Option<usize> {
            let (from, to) = self.ends()?;
            let at = Dec::parse(value)?.checked_sub(from)?.checked_mul(Dec::from_i64(i64::from(self.count)))?.checked_div(to.checked_sub(from)?)?.floor()?.to_i64()?;
            Some(usize::try_from(at).unwrap_or(0).min(rows.len() - 1))
        };
        let placed: Vec<(usize, i64)> = table.rows.iter().filter_map(|r| Some((place(r.first()?.as_deref()?)?, r.get(1)?.as_deref()?.parse().ok()?))).collect();
        for (i, n) in placed {
            rows[i] += n;
        }
        Table {
            columns: ["bar", "rows"].map(|name| OutColumn { name: name.into(), numeric: true }).to_vec(),
            rows: rows.iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| vec![Some(i.to_string()), Some(n.to_string())]).collect(),
            totals: Vec::new(),
        }
    }
}

/// A paper page's rows (spec 117 T76). The answer carries, beside its columns and rows, `total` (the rows in all),
/// `digest` (of them all), and what the page prints of the caller: `user` and `access`.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRows {
    /// The rows the page has already: the answer starts after them.
    pub from: usize,
    /// More rows than this are refused, never cut: the report's totals would be wrong. 0 allows any number.
    pub at_most: u64,
    pub user: String,
    pub access: String,
}

/// Where a table's rows come from.
#[derive(Clone, Debug, PartialEq)]
enum Feed {
    /// One data program's rows: the request at this index.
    Source(usize),
    /// A curated dataset: its flow run over its Source steps' rows, each the request at its index.
    Flow { curated: Box<Curated>, reads: Vec<usize> },
}

/// Rows a data program handed back for its request: one value per field, in the request's order.
/// A data program's rows: each value in its request's field order, `None` for SQL's NULL.
pub type Rows = Vec<Vec<Option<String>>>;

/// `row` without its trailing spaces, a block at a time: a row comes in a field of 64 KB or more, nearly all of it blank.
fn without_trailing_spaces(row: &str) -> &str {
    const BLANK: [u8; 64] = [b' '; 64];
    let bytes = row.as_bytes();
    let mut end = bytes.len();
    while end >= BLANK.len() && bytes[end - BLANK.len()..end] == BLANK {
        end -= BLANK.len();
    }
    row[..end].trim_end_matches(' ')
}

/// How a value travels in a row's text (`INSIGHT-ROW`), as PostgreSQL's `COPY` text format writes it: values separated
/// by a tab, `\N` alone for NULL, and a backslash before `t`, `n`, `r` or another backslash for a tab, a line feed, a
/// carriage return or a backslash inside a value. Trailing spaces of a value are not kept (a COBOL field's padding).
pub fn decode_value(text: &str) -> Option<String> {
    let text = text.trim_end_matches(' ');
    if text == "\\N" {
        return None;
    }
    if !text.contains('\\') {
        return Some(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// A value as a row's text carries it ([`decode_value`]'s inverse): what a data program writes.
pub fn encode_value(value: Option<&str>) -> String {
    match value {
        None => "\\N".to_string(),
        Some(v) => {
            let mut out = String::with_capacity(v.len());
            for c in v.chars() {
                match c {
                    '\t' => out.push_str("\\t"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\\' => out.push_str("\\\\"),
                    c => out.push(c),
                }
            }
            out
        }
    }
}

/// The answer: its columns, and its rows, `None` for SQL's NULL (a masked field, the missing side
/// of a `LEFT JOIN`, the aggregate of nothing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<OutColumn>,
    pub rows: Vec<Vec<Option<String>>>,
    /// A pivot table's totals.
    pub totals: Vec<Totals<Option<String>>>,
}

impl Table {
    /// `{"columns":[…],"rows":[[…],…]}`: a number column's values as JSON numbers, text as
    /// strings, NULL as `null`. A pivot table's has its totals too: `"totals":[{"by":[0],"rows":[[…]]}]`.
    pub fn to_json(&self) -> String {
        let columns: Vec<serde_json::Value> = self.columns.iter().map(|c| serde_json::Value::String(c.name.clone())).collect();
        let mut out = format!("{{\"columns\":{},\"rows\":", serde_json::Value::Array(columns));
        self.write_rows(&self.rows, &mut out);
        for (i, t) in self.totals.iter().enumerate() {
            out.push_str(if i == 0 { ",\"totals\":[" } else { "," });
            out.push_str(&format!("{{\"by\":{:?},\"rows\":", t.by));
            self.write_rows(&t.rows, &mut out);
            out.push('}');
        }
        out.push_str(if self.totals.is_empty() { "}" } else { "]}" });
        out
    }

    fn write_rows(&self, rows: &[Vec<Option<String>>], out: &mut String) {
        out.push('[');
        for (r, row) in rows.iter().enumerate() {
            if r > 0 {
                out.push(',');
            }
            out.push('[');
            for (i, v) in row.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match v {
                    None => out.push_str("null"),
                    Some(text) if self.columns[i].numeric && Dec::parse(text).is_some() => out.push_str(&Dec::parse(text).unwrap().to_string()),
                    Some(text) => out.push_str(&serde_json::Value::String(text.clone()).to_string()),
                }
            }
            out.push(']');
        }
        out.push(']');
    }
}

impl Table {
    /// [`Table::to_json`] in at most `cap` bytes: whole rows are left out from the end until it
    /// fits, so the text is always valid JSON. `true` when rows were left out; `None` when not
    /// even the columns fit, or a pivot table's totals and one of its rows.
    pub fn to_json_within(&self, cap: usize) -> Option<(String, bool)> {
        let full = self.to_json();
        if full.len() <= cap {
            return Some((full, false));
        }
        let (mut lo, mut hi) = (0usize, self.rows.len());
        // The most rows that fit, by halving: the text grows with each row.
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let t = Table { rows: self.rows[..mid].to_vec(), ..self.bare() };
            if t.to_json().len() <= cap {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo == 0 && !self.rows.is_empty() && !self.totals.is_empty() {
            return None;
        }
        let t = Table { rows: self.rows[..lo].to_vec(), ..self.bare() };
        let json = t.to_json();
        (json.len() <= cap).then_some((json, true))
    }

    /// Without its rows.
    fn bare(&self) -> Table {
        Table { columns: self.columns.clone(), rows: Vec::new(), totals: self.totals.clone() }
    }
}

/// The most rows one data program may hand back for one call. A statement that would read more
/// is answered with status 90 and asked to filter.
pub const MAX_BATCH_ROWS: usize = 1_000_000;

fn no_batch(handle: usize) -> String {
    format!("{handle} is not a batch of this call; use the handle INSIGHT-NEXT-REQUEST gave.")
}

/// Why a sample refused a row: it has the rows it asked for.
const SAMPLE_FULL: &str = "the sample has its rows";

/// One call of INSIGHT-SERVICE, as the runner keeps it between the built-ins (T16b): the plan
/// `INSIGHT-SQL-PARSE` made, which request goes next, and the rows each data program handed back.
/// The interpreter and the WebAssembly runner both keep one, so both answer the same.
#[derive(Clone, Debug)]
pub struct Run {
    /// `None` for a run whose answer is already known ([`Run::answered`]), or a refresh.
    plan: Option<Plan>,
    /// A materialized flow's refresh ([`Run::refresh`]).
    refresh: Option<Box<Refreshing>>,
    /// The answer of a run that asks no data program.
    answered: Option<(String, bool)>,
    next: usize,
    batches: Vec<Rows>,
    /// The first row refused, and why: [`Run::answer`] answers it.
    failed: Option<String>,
    /// How a refresh's connectors reach their services ([`Run::reach`]).
    outside: Option<Reach>,
    /// A developer's look at one data program ([`Run::sample`]).
    sample: Option<Box<Sample>>,
    /// A reader's question in words ([`Run::asking`]).
    asking: Option<Box<crate::ask::Asking>>,
}

/// One data program asked for its first rows, outside any query.
#[derive(Clone, Debug)]
struct Sample {
    request: SourceRequest,
    limit: usize,
}

/// The [`crate::enrich::connector::Outside`] of a run.
#[derive(Clone)]
struct Reach(std::sync::Arc<dyn crate::enrich::connector::Outside>);

impl std::fmt::Debug for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reach")
    }
}

/// A materialized flow's refresh (spec 118 R14, T19): every Source step its Output reads, asked for its columns with
/// no filter, then the flow run and its rows written as the extract under `root`.
#[derive(Clone, Debug)]
pub struct Refreshing {
    curated: Curated,
    requests: Vec<SourceRequest>,
    root: std::path::PathBuf,
    now: String,
    today: EvalContext,
}

impl Run {
    pub fn new(plan: Plan) -> Run {
        let n = plan.requests.len();
        Run { plan: Some(plan), refresh: None, answered: None, next: 0, outside: None, batches: vec![Vec::new(); n], failed: None, sample: None, asking: None }
    }

    /// A run that asks no data program and answers `json` (a manifest request, P13).
    pub fn answered(json: String) -> Run {
        Run::answered_cut(json, false)
    }

    /// [`Run::answered`], saying whether rows were left out.
    pub fn answered_cut(json: String, cut: bool) -> Run {
        Run { plan: None, refresh: None, answered: Some((json, cut)), next: 0, outside: None, batches: Vec::new(), failed: None, sample: None, asking: None }
    }

    /// A run that asks no data program and answers what a model says to `question` ([`crate::ask`]).
    pub fn asking(question: crate::ask::Asking) -> Run {
        Run { asking: Some(Box::new(question)), ..Run::answered(String::new()) }
    }

    /// It asks a model, so it needs the Backend's way out ([`Run::reach`]) whoever calls.
    pub fn asks_a_model(&self) -> bool {
        self.asking.is_some()
    }

    /// The refresh of `curated` (materialized), over `sources` (the data sources it was checked against): its
    /// answer writes the extract under `root` (the Backend's folder), stamped `now` (`YYYY-MM-DDTHH:MM:SSZ`).
    pub fn refresh(curated: &Curated, sources: &[crate::model::DataSource], root: &std::path::Path, now: &str, today: EvalContext) -> Result<Run, Refused> {
        let mut requests = Vec::new();
        for (step, source, fields) in curated.reads() {
            let ds = sources.iter().find(|d| d.name == source).ok_or_else(|| Refused { message: format!("The query {} reads {source}, which is not a data source of this project.", curated.table.name) })?;
            requests.push(SourceRequest { source: source.to_string(), table: ds.table.name.clone(), alias: format!("{}.{step}", curated.table.name), fields, filters: Vec::new(), limit: None, groups: None });
        }
        check_requests(&requests)?;
        let n = requests.len();
        let job = Refreshing { curated: curated.clone(), requests, root: root.to_path_buf(), now: now.to_string(), today };
        Ok(Run { plan: None, refresh: Some(Box::new(job)), answered: None, next: 0, outside: None, batches: vec![Vec::new(); n], failed: None, sample: None, asking: None })
    }

    /// One data program's first `limit` rows, as the wizard previews them: no query, no policy. A row past the limit is
    /// refused, so the program stops; [`Run::sampled`] then answers what it had handed back.
    pub fn sample(request: SourceRequest, limit: usize) -> Result<Run, Refused> {
        check_requests(std::slice::from_ref(&request))?;
        let sample = Some(Box::new(Sample { request, limit }));
        Ok(Run { plan: None, refresh: None, answered: None, next: 0, outside: None, batches: vec![Vec::new()], failed: None, sample, asking: None })
    }

    /// The rows of a [`Run::sample`], and whether the program had more; or why one of its rows was refused.
    pub fn sampled(&self) -> Result<(&Rows, bool), String> {
        match &self.failed {
            Some(e) if e != SAMPLE_FULL => Err(e.clone()),
            full => Ok((&self.batches[0], full.is_some())),
        }
    }

    /// Lets this run's connectors ask their services through `outside` (spec 118 T22), or its question reach the model.
    /// The Backend gives it to its own refreshes and to a question ([`Run::asks_a_model`]) only; without it a step that
    /// sends values out is refused.
    pub fn reach(&mut self, outside: Option<std::sync::Arc<dyn crate::enrich::connector::Outside>>) {
        self.outside = outside.map(Reach);
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    /// The data programs this run asks, in order.
    fn requests(&self) -> &[SourceRequest] {
        match (&self.plan, &self.refresh, &self.sample) {
            (Some(p), _, _) => &p.requests,
            (None, Some(r), _) => &r.requests,
            (None, None, Some(s)) => std::slice::from_ref(&s.request),
            (None, None, None) => &[],
        }
    }

    /// `COBOL::"INSIGHT-NEXT-REQUEST"`: the next data program's `INSIGHT-REQUEST` and the handle
    /// its rows go to (1 for the first source), or `None` when every source has been asked.
    pub fn next_request(&mut self, user: &str) -> Option<(usize, Vec<u8>)> {
        let r = self.requests().get(self.next)?.to_record(user);
        self.next += 1;
        Some((self.next, r))
    }

    /// `COBOL::"INSIGHT-ROW"`: one row for the batch `handle`, its values separated by a tab
    /// (a COBOL field's trailing spaces are not a value). A refused row is remembered, and
    /// [`Run::answer`] answers its reason.
    pub fn add_row(&mut self, handle: usize, row: &str) -> Result<(), String> {
        let added = self.push_row(handle, row);
        if let Err(e) = &added {
            self.failed.get_or_insert_with(|| e.clone());
        }
        added
    }

    fn push_row(&mut self, handle: usize, row: &str) -> Result<(), String> {
        let values = without_trailing_spaces(row).split(SEPARATOR).map(decode_value).collect();
        self.push_values(handle, values)
    }

    /// `COBOL::"INSIGHT-FILE-ROWS"`: the rows of a table of a file for the batch `handle`, read by `read`, the engine's
    /// reader (`None`: this run reads no files). The columns are the request's fields, in its order. An error is the
    /// reader's, for the data program to answer; a refused row is remembered as [`Run::add_row`] remembers it.
    pub fn add_file(&mut self, handle: usize, ask: &crate::files::FileAsk, read: Option<crate::files::ReadRows>) -> Result<(), String> {
        if handle == 0 || handle > self.batches.len() {
            return Err(no_batch(handle));
        }
        let read = read.ok_or("COBOL::\"INSIGHT-FILE-ROWS\" is for programs that run on the backend")?;
        // The request's limit is given only when any rows of the table will do.
        let limit = self.requests().get(handle - 1).and_then(|r| r.limit).map_or(usize::MAX, |n| n as usize);
        let had = self.batches[handle - 1].len();
        let mut enough = false;
        let done = read(ask, &mut |values| {
            if self.batches[handle - 1].len() - had >= limit && self.sample.is_none() {
                enough = true;
                return Err(String::new());
            }
            let added = self.push_values(handle, values);
            if let Err(e) = &added {
                self.failed.get_or_insert_with(|| e.clone());
            }
            added
        });
        if enough { Ok(()) } else { done }
    }

    fn push_values(&mut self, handle: usize, values: Vec<Option<String>>) -> Result<(), String> {
        let Some(batch) = handle.checked_sub(1).and_then(|i| self.batches.get_mut(i)) else { return Err(no_batch(handle)) };
        let asked = match (&self.plan, &self.refresh, &self.sample) {
            (Some(p), _, _) => p.requests.get(handle - 1),
            (None, Some(r), _) => r.requests.get(handle - 1),
            (None, None, s) => s.as_ref().map(|s| &s.request),
        };
        // A hand-written program's row may leave a value out: a wrong answer in the next column, so it is refused.
        if let Some(r) = asked.filter(|r| !r.takes(values.len().max(1))) {
            return Err(format!("DS-{} handed back a row of {} values for the {} fields it was asked for.", r.source, values.len(), r.fields.len()));
        }
        if self.sample.as_ref().is_some_and(|s| batch.len() >= s.limit) {
            return Err(SAMPLE_FULL.into());
        }
        if batch.len() >= MAX_BATCH_ROWS {
            let source = self.requests()[handle - 1].source.as_str();
            return Err(format!("DS-{source} handed back more than {MAX_BATCH_ROWS} rows. Filter the query so it reads fewer."));
        }
        batch.push(values);
        Ok(())
    }

    /// `COBOL::"INSIGHT-ANSWER"`: the rows combined into the answer, as JSON in at most `cap`
    /// bytes; `true` when rows were left out to fit.
    pub fn answer(&self, cap: usize) -> Result<(String, bool), String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if let Some(job) = &self.refresh {
            return self.refreshed(job, cap);
        }
        if let Some(q) = &self.asking {
            let json = q.answer(self.outside.as_ref().map(|o| &*o.0))?;
            return if json.len() <= cap { Ok((json, false)) } else { Err(format!("The answer is longer than its {cap} bytes.")) };
        }
        let Some(plan) = &self.plan else {
            let (json, cut) = self.answered.clone().unwrap_or_default();
            return if json.len() <= cap { Ok((json, cut)) } else { Err(format!("The answer is longer than its {cap} bytes.")) };
        };
        if self.next < plan.requests.len() {
            let source = &plan.requests[self.next].source;
            return Err(format!("DS-{source} was not asked yet; call INSIGHT-NEXT-REQUEST until its handle is 0."));
        }
        let mut table = plan.combine(&self.batches)?;
        if let Some(b) = &plan.bars {
            table = b.fold(table);
        }
        // `{"columns": …, "rows": …}`, and its credits when a licence asks for them.
        let mut more = if plan.credits.is_empty() { String::new() } else { format!(",\"credits\":{}", serde_json::json!(plan.credits)) };
        if let Some(p) = &plan.page {
            let total = table.rows.len();
            if p.at_most > 0 && total as u64 > p.at_most {
                return Err(format!("This page has more than {} rows, the most one request may read (max_rows_per_query), and a report that lacks rows would print wrong totals. Filter the page, or raise the limit in the project's settings.", p.at_most));
            }
            let digest = crate::version::sha256_hex(table.to_json().as_bytes());
            more.push_str(&format!(",\"total\":{total},\"digest\":\"{digest}\",\"user\":{},\"access\":{}", serde_json::json!(p.user), serde_json::json!(p.access)));
            table.rows.drain(..p.from.min(total));
        }
        let left = table.rows.len();
        let (mut json, cut) = table.to_json_within(cap.saturating_sub(more.len())).ok_or_else(|| {
            if table.totals.is_empty() {
                format!("The answer's columns alone are longer than its {cap} bytes.")
            } else {
                format!("The totals of this pivot table are longer than an answer, which holds {cap} bytes. Filter it, take out a level, or show fewer rows.")
            }
        })?;
        if plan.page.is_some() && left > 0 && json.ends_with("\"rows\":[]}") {
            return Err(format!("One row of this page is longer than an answer, which holds {cap} bytes."));
        }
        json.insert_str(json.len() - 1, &more);
        Ok((json, cut))
    }

    /// A refresh's answer: the flow run over every batch, its rows written as the extract, and one row saying so.
    fn refreshed(&self, job: &Refreshing, cap: usize) -> Result<(String, bool), String> {
        if let Some(r) = job.requests.get(self.next) {
            return Err(format!("DS-{} was not asked yet; call INSIGHT-NEXT-REQUEST until its handle is 0.", r.source));
        }
        let mut k = 0;
        let mut read = |source: &str, columns: &[String]| -> Result<Rows, String> {
            let at = k;
            k += 1;
            match job.requests.get(at) {
                Some(r) if r.source == source && r.fields == columns => Ok(self.batches[at].clone()),
                _ => Err(format!("{source} was not asked for {}.", columns.join(", "))),
            }
        };
        let c = &job.curated;
        let live = self.outside.as_ref().map(|o| c.providers.live(&o.0, &job.root));
        let providers = live.as_ref().unwrap_or(&c.providers).refs();
        let cx = FlowContext { sources: &[], providers: &providers };
        let rows = flow::run(&c.flow, &c.analysis, &cx, None, &mut read, &job.today).map_err(|e| format!("The query {}: {e}", c.table.name))?;
        let meta = crate::extract::write(&job.root, c, &rows, &job.now)?;
        let column = |name: &str, numeric| OutColumn { name: name.into(), numeric };
        let table = Table { columns: vec![column("flow", false), column("rows", true), column("refreshed", false)], rows: vec![vec![Some(meta.flow), Some(meta.rows.to_string()), Some(meta.refreshed)]], totals: Vec::new() };
        table.to_json_within(cap).ok_or_else(|| format!("The answer's columns alone are longer than its {cap} bytes."))
    }
}

fn refused<T>(message: String) -> Result<T, Refused> {
    Err(Refused { message })
}

/// The tables the statement reads, in order: FROM, then each JOIN; each with its alias.
fn tables(sent: &Sent) -> Vec<(String, String)> {
    let mut v = vec![(sent.from.table.clone(), sent.from.alias.clone().unwrap_or_else(|| sent.from.table.clone()))];
    for j in &sent.joins {
        v.push((j.table.table.clone(), j.table.alias.clone().unwrap_or_else(|| j.table.table.clone())));
    }
    v
}

/// The table (its index in [`tables`]) and the lower-case column a reference names.
fn resolve(sent_tables: &[(String, String)], catalog: &Catalog, c: &ColumnRef) -> Result<(usize, String), Refused> {
    let name = c.name.to_ascii_lowercase();
    if let Some(q) = &c.qualifier {
        return match sent_tables.iter().position(|(_, alias)| alias.eq_ignore_ascii_case(q)) {
            Some(i) => Ok((i, name)),
            None => refused(format!("{q}.{} names no table of the statement.", c.name)),
        };
    }
    let has = |i: &usize| catalog.table(&sent_tables[*i].0).is_some_and(|t| t.columns.iter().any(|col| col.name.eq_ignore_ascii_case(&name)));
    let found: Vec<usize> = (0..sent_tables.len()).filter(has).collect();
    match found.as_slice() {
        [i] => Ok((*i, name)),
        [] => refused(format!("No table of the statement has the column {}.", c.name)),
        _ => refused(format!("{} is in more than one table of the statement. Qualify it.", c.name)),
    }
}

fn literal(l: &Literal) -> String {
    match l {
        Literal::Text(t) | Literal::Number(t) => t.clone(),
    }
}

/// Plan a secured statement ([`crate::service::Outcome::Run`]) over the sources of `catalog`.
///
/// Refused, with what to do, when a request would not fit `INSIGHT-REQUEST`: more than 64 fields
/// or 32 filters for one table, a name longer than 30 characters, or a filter's values longer
/// than 256 bytes.
pub fn plan(sent: &Sent, catalog: &Catalog) -> Result<Plan, Refused> {
    let ts = tables(sent);
    let mut requests: Vec<SourceRequest> = Vec::new();
    let mut numeric_fields: Vec<Vec<bool>> = Vec::new();
    for (table, alias) in &ts {
        let source = match (catalog.source_of(table), catalog.curated_of(table)) {
            (Some(ds), _) => ds.name.clone(),
            (None, Some(c)) => c.table.name.clone(),
            (None, None) => return refused(format!("No data source or query has the table {table}.")),
        };
        let name = catalog.table(table).expect("found above").name.clone();
        requests.push(SourceRequest { source, table: name, alias: alias.clone(), fields: Vec::new(), filters: Vec::new(), limit: None, groups: None });
        numeric_fields.push(Vec::new());
    }
    let numeric_of = |i: usize, column: &str| -> bool {
        catalog
            .table(&ts[i].0)
            .and_then(|t| t.columns.iter().find(|c| c.name.eq_ignore_ascii_case(column)))
            .is_some_and(|c| matches!(c.kind, ColumnType::Integer | ColumnType::Decimal))
    };
    let need = |requests: &mut Vec<SourceRequest>, numeric_fields: &mut Vec<Vec<bool>>, c: &ColumnRef| -> Result<(), Refused> {
        let (i, name) = resolve(&ts, catalog, c)?;
        if !requests[i].fields.contains(&name) {
            requests[i].fields.push(name.clone());
            numeric_fields[i].push(numeric_of(i, &name));
        }
        Ok(())
    };

    let mut columns = Vec::new();
    for item in &sent.items {
        match item {
            SentItem::Column { column, name } => {
                need(&mut requests, &mut numeric_fields, column)?;
                let (i, col) = resolve(&ts, catalog, column)?;
                columns.push(OutColumn { name: name.clone().unwrap_or_else(|| column.name.clone()), numeric: numeric_of(i, &col) });
            }
            SentItem::Aggregate { agg, arg, name } => {
                let numeric = match (agg, arg) {
                    (Aggregate::Min | Aggregate::Max, Some(c)) => {
                        let (i, col) = resolve(&ts, catalog, c)?;
                        numeric_of(i, &col)
                    }
                    _ => true,
                };
                if let Some(c) = arg {
                    need(&mut requests, &mut numeric_fields, c)?;
                }
                columns.push(OutColumn { name: name.clone(), numeric });
            }
            SentItem::Null { name } => columns.push(OutColumn { name: name.clone(), numeric: false }),
        }
    }
    for j in &sent.joins {
        for (a, b) in &j.on {
            need(&mut requests, &mut numeric_fields, a)?;
            need(&mut requests, &mut numeric_fields, b)?;
        }
    }
    for p in &sent.filter {
        let c = p.column();
        let (test, values) = match p {
            Predicate::Eq(_, l) => (Test::Is, vec![literal(l)]),
            Predicate::In(_, ls) => (Test::Is, ls.iter().map(literal).collect()),
            Predicate::AtLeast(_, l) => (Test::AtLeast, vec![literal(l)]),
            Predicate::AtMost(_, l) => (Test::AtMost, vec![literal(l)]),
        };
        need(&mut requests, &mut numeric_fields, c)?;
        let (i, field) = resolve(&ts, catalog, c)?;
        requests[i].filters.push(Filter { field, values, test });
    }
    for g in &sent.group_by {
        need(&mut requests, &mut numeric_fields, g)?;
    }
    for o in &sent.order_by {
        let names_an_item = o.key.qualifier.is_none() && columns.iter().any(|c| c.name.eq_ignore_ascii_case(&o.key.name));
        if !names_an_item {
            need(&mut requests, &mut numeric_fields, &o.key)?;
        }
    }
    // `COUNT(*)` alone needs a row from each table, so each request asks for at least one field.
    for (i, r) in requests.iter_mut().enumerate() {
        if r.fields.is_empty() {
            let t = catalog.table(&r.table).expect("resolved above");
            let first = t.keys.first().cloned().or_else(|| t.columns.first().map(|c| c.name.clone())).unwrap_or_default();
            numeric_fields[i].push(numeric_of(i, &first));
            r.fields.push(first);
        }
    }
    let aggregated = !sent.group_by.is_empty() || sent.items.iter().any(|i| matches!(i, SentItem::Aggregate { .. }));
    // A data program reads in its own order, so it may stop early only when nothing is joined,
    // grouped or sorted after it.
    if requests.len() == 1 && !aggregated && sent.order_by.is_empty() {
        requests[0].limit = sent.limit;
    }
    // What the data programs are asked: a source's table as it is, a curated table as its flow's Source steps, each
    // with the columns that step reads and the statement's filters the flow lets through to it (R13). The statement's
    // filters on a curated table are all applied again after its flow runs, so a filter that cannot be pushed is lost
    // to no one.
    let asks = requests;
    let mut requests: Vec<SourceRequest> = Vec::new();
    let mut feeds = Vec::new();
    for ask in &asks {
        match catalog.curated_of(&ask.table) {
            None => {
                feeds.push(Feed::Source(requests.len()));
                requests.push(ask.clone());
            }
            // A materialized flow (spec 118 R14, T19): its extract's data program, asked as a CSV source is, the
            // statement's filters pushed to it whole.
            Some(c) if c.materialized() => {
                feeds.push(Feed::Source(requests.len()));
                requests.push(SourceRequest { source: crate::extract::source_name(&c.table.name), ..ask.clone() });
            }
            Some(c) => {
                let mut reads = Vec::new();
                for (step, source, fields) in c.reads() {
                    let ds = catalog.sources().find(|d| d.name == source).ok_or_else(|| Refused { message: format!("The query {} reads {source}, which is not a data source of this project.", c.table.name) })?;
                    let mut filters: Vec<Filter> = Vec::new();
                    for f in &ask.filters {
                        for (_, column) in c.origins(&f.field).into_iter().filter(|(s, _)| s == step) {
                            if filters.len() < MAX_FILTERS {
                                filters.push(Filter { field: column, values: f.values.clone(), test: f.test });
                            }
                        }
                    }
                    reads.push(requests.len());
                    requests.push(SourceRequest { source: source.to_string(), table: ds.table.name.clone(), alias: format!("{}.{step}", c.table.name), fields, filters, limit: None, groups: None });
                }
                feeds.push(Feed::Flow { curated: Box::new(c.clone()), reads });
            }
        }
    }
    let grouped = if aggregated { group(uses(sent, catalog, &ts, &asks)?, &asks, &feeds, &mut requests, catalog) } else { None };
    check_requests(&requests)?;
    let mut credits: Vec<String> = Vec::new();
    for c in asks.iter().filter_map(|a| catalog.curated_of(&a.table)).flat_map(|c| c.credits()) {
        if !credits.contains(&c) {
            credits.push(c);
        }
    }
    Ok(Plan { statement: sent.clone(), requests, columns, asks, numeric_fields, feeds, grouped, today: catalog.today(), credits, page: None, bars: None, calculated: None, pivot: None })
}

/// What a statement that groups needs of each table's fields: a value in every row, or only what they add up to.
fn uses(sent: &Sent, catalog: &Catalog, ts: &[(String, String)], asks: &[SourceRequest]) -> Result<Vec<Uses>, Refused> {
    let mut out: Vec<Uses> = vec![Uses::new(); ts.len()];
    let mut used = |c: &ColumnRef, what: fn(bool) -> Use| -> Result<(), Refused> {
        let (i, name) = resolve(ts, catalog, c)?;
        let number = catalog.table(&ts[i].0).and_then(|t| t.columns.iter().find(|x| x.name.eq_ignore_ascii_case(&name))).is_some_and(|x| matches!(x.kind, ColumnType::Integer | ColumnType::Decimal));
        note(&mut out[i], &name, what(number));
        Ok(())
    };
    let read = |_| Use::Read;
    for item in &sent.items {
        match item {
            SentItem::Column { column, .. } => used(column, read)?,
            SentItem::Aggregate { agg: Aggregate::Count, arg: Some(c), .. } => used(c, |_| Use::Counted)?,
            // The lowest and the highest text are the runner's to find: a database may order its letters otherwise.
            SentItem::Aggregate { agg: Aggregate::Min | Aggregate::Max, arg: Some(c), .. } => used(c, |number| if number { Use::Added } else { Use::Read })?,
            SentItem::Aggregate { arg: Some(c), .. } => used(c, |_| Use::Added)?,
            SentItem::Aggregate { arg: None, .. } | SentItem::Null { .. } => {}
        }
    }
    let keys = sent.joins.iter().flat_map(|j| &j.on).flat_map(|(a, b)| [a, b]);
    for c in keys.chain(sent.filter.iter().map(Predicate::column)).chain(&sent.group_by) {
        used(c, read)?;
    }
    // An ORDER BY names one of the items.
    // `COUNT(*)` alone asks for a field that nothing uses.
    for (table, ask) in out.iter_mut().zip(asks) {
        for f in ask.fields.iter().filter(|f| !table.contains_key(*f)).collect::<Vec<_>>() {
            note(table, f, Use::Counted);
        }
    }
    Ok(out)
}

/// Turns the request of one SQL source into one for groups, when the database can add its rows up.
fn group(uses: Vec<Uses>, asks: &[SourceRequest], feeds: &[Feed], requests: &mut [SourceRequest], catalog: &Catalog) -> Option<Grouped> {
    let numbers = |source: &str, column: &str| -> Option<bool> {
        let ds = catalog.sources().find(|d| d.name == source && d.kind == SourceKind::Sql)?;
        ds.table.columns.iter().find(|c| c.name == column).map(|c| matches!(c.kind, ColumnType::Integer | ColumnType::Decimal))
    };
    let mut all = Vec::new();
    for (table, (feed, ask)) in feeds.iter().zip(asks).enumerate() {
        match feed {
            Feed::Source(k) => {
                let columns: Option<Vec<(String, bool)>> = ask.fields.iter().map(|f| numbers(&requests[*k].source, f).map(|n| (f.clone(), n))).collect();
                let added = ask.fields.iter().enumerate().map(|(i, f)| uses[table].get(f).is_some_and(|u| *u < Use::Read).then_some(i)).collect();
                if let Some(columns) = columns {
                    all.push(Candidate { grouped: Grouped { request: *k, table, step: None, added }, uses: uses[table].clone(), columns });
                }
            }
            Feed::Flow { curated, reads } => all.extend(Candidate::of_query(curated, table, &ask.fields, &uses[table], reads, numbers)),
        }
    }
    let one = Candidate::best(all)?;
    let (fields, groups) = one.request(MAX_GROUPS)?;
    let r = &mut requests[one.grouped.request];
    (r.fields, r.groups) = (fields, Some(groups));
    Some(one.grouped)
}

/// Refuses a request that would not fit `INSIGHT-REQUEST`.
fn check_requests(requests: &[SourceRequest]) -> Result<(), Refused> {
    for r in requests {
        if r.fields.len() > MAX_FIELDS {
            let hint = if r.alias.contains('.') { " List the columns the query needs in its Source step." } else { "" };
            return refused(format!("The statement needs {} columns of {}; a data program is asked for at most {MAX_FIELDS}.{hint}", r.fields.len(), r.table));
        }
        if r.filters.len() > MAX_FILTERS {
            return refused(format!("The statement filters {} {} times; a data program takes at most {MAX_FILTERS} filters.", r.table, r.filters.len()));
        }
        if let Some(long) = r.fields.iter().chain(std::iter::once(&r.source)).find(|n| n.len() > NAME_WIDTH) {
            return refused(format!("{long} is longer than {NAME_WIDTH} characters. Rename it in its data source."));
        }
        for f in &r.filters {
            let bytes = f.values.iter().map(String::len).sum::<usize>() + f.values.len().saturating_sub(1);
            if bytes > VALUE_WIDTH || f.values.iter().any(|v| v.contains(SEPARATOR)) {
                return refused(format!("The filter on {}.{} has more values than a data program takes ({VALUE_WIDTH} bytes, no tabs). Filter on fewer values.", r.alias, f.field));
            }
        }
    }
    Ok(())
}

/// A value as compared and joined: a number in its canonical form, text without its trailing
/// spaces (a COBOL `PIC X` field is padded).
fn key_of(text: &str, numeric: bool) -> String {
    let t = text.trim_end();
    if numeric {
        if let Some(d) = Dec::parse(t) {
            return d.to_string();
        }
    }
    t.to_string()
}

/// A joined row: one value per (table, field), `None` for the missing side of a `LEFT JOIN`.
type Joined = Vec<Option<Vec<Option<String>>>>;

impl Plan {
    /// The field position of a column in its request.
    fn slot(&self, c: &ColumnRef, ts: &[(String, String)]) -> Option<(usize, usize)> {
        let name = c.name.to_ascii_lowercase();
        let i = match &c.qualifier {
            Some(q) => ts.iter().position(|(_, a)| a.eq_ignore_ascii_case(q))?,
            None => self.asks.iter().position(|r| r.fields.contains(&name))?,
        };
        let f = self.asks[i].fields.iter().position(|x| *x == name)?;
        Some((i, f))
    }

    fn value<'r>(&self, row: &'r Joined, c: &ColumnRef, ts: &[(String, String)]) -> Option<&'r str> {
        let (i, f) = self.slot(c, ts)?;
        row[i].as_ref().and_then(|r| r[f].as_deref())
    }

    fn numeric(&self, c: &ColumnRef, ts: &[(String, String)]) -> bool {
        self.slot(c, ts).is_some_and(|(i, f)| self.numeric_fields[i][f])
    }

    /// Combine the rows each data program handed back (in the order of [`Plan::requests`]) into
    /// the answer. A row with a different number of values than its request's fields is an error
    /// of that data program, named.
    pub fn combine(&self, batches: &[Rows]) -> Result<Table, String> {
        if batches.len() != self.requests.len() {
            return Err(format!("{} data programs answered; the plan asked {}.", batches.len(), self.requests.len()));
        }
        for (r, rows) in self.requests.iter().zip(batches) {
            if let Some(bad) = rows.iter().find(|row| !r.takes(row.len())) {
                return Err(format!("DS-{} handed back a row of {} values for {} fields.", r.source, bad.len(), r.fields.len()));
            }
        }
        let ts = tables(&self.statement);
        let s = &self.statement;
        let (batches, folds) = self.tables_rows(batches)?;

        // FROM, then each JOIN by a hash of its keys.
        let mut joined: Vec<Joined> = batches[0].iter().map(|r| vec![Some(r.clone())]).collect();
        for (j, join) in s.joins.iter().enumerate() {
            let right = j + 1;
            // Each ON pair: the side on the new table, the side on a table already joined.
            let pairs: Vec<(ColumnRef, ColumnRef)> = join
                .on
                .iter()
                .map(|(a, b)| if self.slot(a, &ts).is_some_and(|(i, _)| i == right) { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) })
                .collect();
            // A key with a NULL in it joins nothing, as in SQL: such a row is never indexed.
            let key_right = |row: &Vec<Option<String>>| -> Option<String> {
                pairs
                    .iter()
                    .map(|(r, _)| {
                        let (_, f) = self.slot(r, &ts).expect("planned");
                        row[f].as_deref().map(|v| key_of(v, self.numeric(r, &ts)))
                    })
                    .collect::<Option<Vec<_>>>()
                    .map(|k| k.join("\u{1}"))
            };
            let mut index: HashMap<String, Vec<&Vec<Option<String>>>> = HashMap::new();
            for row in batches[right].iter() {
                if let Some(k) = key_right(row) {
                    index.entry(k).or_default().push(row);
                }
            }
            let mut next = Vec::new();
            for mut row in joined {
                row.push(None);
                let key: Option<Vec<String>> = pairs.iter().map(|(_, l)| self.value(&row, l, &ts).map(|v| key_of(v, self.numeric(l, &ts)))).collect();
                match key.and_then(|k| index.get(&k.join("\u{1}"))) {
                    Some(matches) => {
                        for m in matches {
                            let mut r = row.clone();
                            r[right] = Some((*m).clone());
                            next.push(r);
                        }
                    }
                    None if join.kind == JoinKind::Left => next.push(row),
                    None => {}
                }
            }
            joined = next;
        }

        // WHERE, all of it, after the joins.
        joined.retain(|row| {
            s.filter.iter().all(|p| {
                let c = p.column();
                let numeric = self.numeric(c, &ts);
                let same = |v: &str, l: &Literal| key_of(&literal(l), numeric) == key_of(v, numeric);
                self.value(row, c, &ts).is_some_and(|v| match p {
                    Predicate::Eq(_, l) => same(v, l),
                    Predicate::In(_, ls) => ls.iter().any(|l| same(v, l)),
                    Predicate::AtLeast(_, l) => against(v, &literal(l), numeric).is_some_and(Ordering::is_ge),
                    Predicate::AtMost(_, l) => against(v, &literal(l), numeric).is_some_and(Ordering::is_le),
                })
            })
        });

        if let Some(p) = &self.pivot {
            return self.pivoted(p, &joined, &ts, &folds);
        }

        // The items, grouped when the statement aggregates.
        let aggregated = !s.group_by.is_empty() || s.items.iter().any(|i| matches!(i, SentItem::Aggregate { .. }));
        let mut rows: Vec<Vec<Option<String>>> = if aggregated {
            // A group's key keeps NULL apart from an empty text, as SQL's GROUP BY does.
            let mut groups: BTreeMap<Vec<Option<String>>, Vec<&Joined>> = BTreeMap::new();
            let mut order: Vec<Vec<Option<String>>> = Vec::new();
            for row in &joined {
                let key: Vec<Option<String>> = s.group_by.iter().map(|g| self.value(row, g, &ts).map(|v| key_of(v, self.numeric(g, &ts)))).collect();
                let entry = groups.entry(key.clone()).or_default();
                if entry.is_empty() {
                    order.push(key);
                }
                entry.push(row);
            }
            // An aggregate over no rows and no GROUP BY is one row (SQL's `SELECT COUNT(*)` of nothing).
            if s.group_by.is_empty() && order.is_empty() {
                order.push(Vec::new());
                groups.insert(Vec::new(), Vec::new());
            }
            let mut out = Vec::new();
            for key in order {
                let members = &groups[&key];
                let mut row = Vec::new();
                for item in &s.items {
                    row.push(match item {
                        SentItem::Column { column, .. } => members.first().and_then(|m| self.value(m, column, &ts)).map(|v| v.trim_end().to_string()),
                        SentItem::Null { .. } => None,
                        SentItem::Aggregate { agg, arg, .. } => self.aggregate(*agg, arg.as_ref(), members, &ts, &folds)?,
                    });
                }
                out.push(row);
            }
            out
        } else {
            joined
                .iter()
                .map(|row| {
                    s.items
                        .iter()
                        .map(|item| match item {
                            SentItem::Column { column, .. } => self.value(row, column, &ts).map(|v| v.trim_end().to_string()),
                            _ => None,
                        })
                        .collect()
                })
                .collect()
        };

        // ORDER BY: an item's name, or a column of the items.
        let mut keys: Vec<(usize, bool, bool)> = Vec::new();
        for o in &s.order_by {
            let by_name = if o.key.qualifier.is_none() { self.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&o.key.name)) } else { None };
            let at = by_name.or_else(|| {
                s.items.iter().position(|i| match i {
                    SentItem::Column { column, .. } => self.slot(column, &ts).is_some() && self.slot(column, &ts) == self.slot(&o.key, &ts),
                    _ => false,
                })
            });
            match at {
                Some(i) => keys.push((i, o.descending, self.columns[i].numeric)),
                None => return Err(format!("ORDER BY {} names no column of the answer.", o.key.name)),
            }
        }
        let names: Vec<&str> = self.columns.iter().map(|c| c.name.as_str()).collect();
        if (keys.is_empty() || self.calculated.is_some()) && !s.group_by.is_empty() {
            self.own_order(s, &mut rows);
        }
        if let Some(c) = &self.calculated {
            c.before_sort(&names, &mut rows)?;
        }
        if !keys.is_empty() {
            rows.sort_by(|a, b| {
                for (i, desc, numeric) in &keys {
                    let o = compare(a[*i].as_deref(), b[*i].as_deref(), *numeric);
                    let o = if *desc { o.reverse() } else { o };
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                Ordering::Equal
            });
        }
        if let Some(c) = &self.calculated {
            c.after_sort(&names, &mut rows)?;
        }
        if let Some(n) = s.limit {
            rows.truncate(usize::try_from(n).unwrap_or(usize::MAX));
        }
        Ok(Table { columns: self.columns.clone(), rows, totals: Vec::new() })
    }

    /// The cells of a pivot table and its totals, each from the rows behind it.
    fn pivoted(&self, p: &Pivot, joined: &[Joined], ts: &[(String, String)], folds: &[Fold]) -> Result<Table, String> {
        let mut members: Vec<&Joined> = joined.iter().collect();
        let first = p.cells().len();
        let ordered = |by: &[usize], members: &[&Joined]| -> Result<Vec<Vec<Option<String>>>, String> {
            let mut rows = self.grouped_by(by, members, ts, folds)?;
            self.own_order(&self.statement, &mut rows);
            // By their value: the rows, not what runs across.
            if p.sort != Sort::Natural && first < self.columns.len() && !(p.across && by.contains(&p.levels)) {
                rows.sort_by(|a, b| {
                    let o = compare(a[first].as_deref(), b[first].as_deref(), self.columns[first].numeric);
                    if p.sort == Sort::Desc { o.reverse() } else { o }
                });
            }
            Ok(rows)
        };
        let whole = if p.shares.is_empty() { Vec::new() } else { self.grouped_by(&[], &members, ts, folds)? };
        if p.limit > 0 {
            let kept: HashSet<Option<String>> = ordered(&[0], &members)?.into_iter().take(p.limit).map(|mut r| r.swap_remove(0)).collect();
            members.retain(|m| kept.contains(&self.dimension(0, m, ts)));
        }
        let mut table = Table { columns: self.columns.clone(), rows: ordered(&p.cells(), &members)?, totals: Vec::new() };
        if !table.rows.is_empty() {
            for by in p.totals() {
                let rows = ordered(&by, &members)?;
                table.totals.push(Totals { by, rows });
            }
        }
        for row in table.rows.iter_mut().chain(table.totals.iter_mut().flat_map(|t| &mut t.rows)) {
            for &at in &p.shares {
                let of = |r: &[Option<String>]| r[at].as_deref().and_then(Dec::parse);
                row[at] = of(row).zip(whole.first().and_then(|w| of(w))).and_then(|(part, whole)| crate::calc::percent(part, whole)).map(|v| v.to_string());
            }
        }
        Ok(table)
    }

    /// The value of the dimension that is the statement's item `i` in a joined row; `None` for one a policy hides.
    fn dimension(&self, i: usize, row: &Joined, ts: &[(String, String)]) -> Option<String> {
        match &self.statement.items[i] {
            SentItem::Column { column, .. } => self.value(row, column, ts).map(|v| key_of(v, self.numeric(column, ts))),
            _ => None,
        }
    }

    /// The statement's items over `members` for each value of the items `by`: empty in its other dimensions.
    fn grouped_by(&self, by: &[usize], members: &[&Joined], ts: &[(String, String)], folds: &[Fold]) -> Result<Vec<Vec<Option<String>>>, String> {
        let mut places: HashMap<Vec<Option<String>>, usize> = HashMap::new();
        let mut groups: Vec<(Vec<Option<String>>, Vec<&Joined>)> = Vec::new();
        for &m in members {
            let key: Vec<Option<String>> = by.iter().map(|&i| self.dimension(i, m, ts)).collect();
            let at = *places.entry(key.clone()).or_insert(groups.len());
            if at == groups.len() {
                groups.push((key, Vec::new()));
            }
            groups[at].1.push(m);
        }
        let of = |(key, members): (Vec<Option<String>>, Vec<&Joined>)| {
            let item = |(i, item): (usize, &SentItem)| match item {
                SentItem::Aggregate { agg, arg, .. } => self.aggregate(*agg, arg.as_ref(), &members, ts, folds),
                _ => Ok(by.iter().position(|b| *b == i).and_then(|at| key[at].clone())),
            };
            self.statement.items.iter().enumerate().map(item).collect()
        };
        groups.into_iter().map(of).collect()
    }

    /// Groups no `ORDER BY` sorts, in their dimensions' own order ([`crate::model::insight::Sort::Natural`]): the order
    /// their rows came in changes with every filter. A missing value goes last; a dimension with no order of its own keeps
    /// the one it has.
    fn own_order(&self, s: &Sent, rows: &mut Vec<Vec<Option<String>>>) {
        let mut keys: Vec<Vec<Option<Dec>>> = vec![Vec::new(); rows.len()];
        for (i, _) in s.items.iter().enumerate().filter(|(_, item)| matches!(item, SentItem::Column { .. })) {
            let values: Vec<&str> = rows.iter().filter_map(|r| r[i].as_deref()).collect();
            let places: Option<Vec<Dec>> = if self.columns[i].numeric {
                values.iter().map(|v| Dec::parse(v)).collect()
            } else {
                crate::calendar::places(&values).and_then(|p| p.iter().map(|n| Dec::parse(&n.to_string())).collect())
            };
            let Some(places) = places else { continue };
            let mut places = places.into_iter();
            for (row, key) in rows.iter().zip(&mut keys) {
                key.push(row[i].as_ref().and_then(|_| places.next()));
            }
        }
        let mut both: Vec<_> = keys.into_iter().zip(std::mem::take(rows)).collect();
        both.sort_by(|(a, _), (b, _)| {
            let of = |(x, y): (&Option<Dec>, &Option<Dec>)| match (x, y) {
                (Some(x), Some(y)) => x.cmp(y),
                (x, y) => y.is_some().cmp(&x.is_some()),
            };
            a.iter().zip(b).map(of).find(|o| *o != Ordering::Equal).unwrap_or(Ordering::Equal)
        });
        *rows = both.into_iter().map(|(_, row)| row).collect();
    }

    /// Each table's rows, in its ask's field order: a data program's as it answered, a curated table's by running its
    /// flow over its Source steps' rows. When the database added a source's rows up, also what each of its groups holds:
    /// a row of that source's table has one value more, the place of its group.
    fn tables_rows<'b>(&self, batches: &'b [Rows]) -> Result<(Vec<std::borrow::Cow<'b, Rows>>, Vec<Fold>), String> {
        use std::borrow::Cow;
        let mut out = Vec::with_capacity(self.feeds.len());
        let (mut folded, mut folds): (Rows, Vec<Fold>) = Default::default();
        if let Some(g) = &self.grouped {
            let r = &self.requests[g.request];
            if let Some(by) = &r.groups {
                (folded, folds) = unfold(&r.fields, by, &batches[g.request]).map_err(|e| format!("DS-{} answered a row that cannot be read: {e}.", r.source))?;
            }
        }
        for (table, (feed, ask)) in self.feeds.iter().zip(&self.asks).enumerate() {
            let grouped = self.grouped.as_ref().filter(|g| g.table == table);
            out.push(match feed {
                Feed::Source(_) if grouped.is_some() => {
                    for (i, row) in folded.iter_mut().enumerate() {
                        row.push(Some(i.to_string()));
                    }
                    Cow::Owned(std::mem::take(&mut folded))
                }
                Feed::Source(k) => Cow::Borrowed(&batches[*k]),
                Feed::Flow { curated, reads } => {
                    // The run reads the Output's Source steps in the order `Curated::reads` lists them: the k-th read
                    // is the k-th request, with that step's filters.
                    let mut next = reads.iter();
                    let mut read = |source: &str, columns: &[String]| -> Result<Rows, String> {
                        match next.next() {
                            // Its groups, a column the statement does not need left empty.
                            Some(&k) if grouped.is_some_and(|g| g.request == k) => {
                                let at: Vec<Option<usize>> = columns.iter().map(|c| self.requests[k].fields.iter().position(|f| f == c)).collect();
                                Ok(folded.iter().map(|row| at.iter().map(|i| i.and_then(|i| row[i].clone())).collect()).collect())
                            }
                            Some(&k) if self.requests[k].source == source && self.requests[k].fields == columns => Ok(batches[k].clone()),
                            _ => Err(format!("{source} was not asked for {}.", columns.join(", "))),
                        }
                    };
                    let providers = curated.providers.refs();
                    let cx = FlowContext { sources: &[], providers: &providers };
                    let traced = grouped.and_then(|g| g.step.as_deref());
                    let (t, origins) = flow::run::run_traced(&curated.flow, &curated.analysis, &cx, None, &mut read, &self.today, traced).map_err(|e| format!("The query {}: {e}", curated.table.name))?;
                    let at: Vec<usize> = ask
                        .fields
                        .iter()
                        .map(|f| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(f)).ok_or_else(|| format!("The query {} has no field {f}.", curated.table.name)))
                        .collect::<Result<_, _>>()?;
                    let mut rows: Rows = t.rows.iter().map(|row| at.iter().map(|&i| row[i].clone()).collect()).collect();
                    if traced.is_some() {
                        for (row, origin) in rows.iter_mut().zip(origins) {
                            row.push(origin.map(|i| i.to_string()));
                        }
                    }
                    Cow::Owned(rows)
                }
            });
        }
        Ok((out, folds))
    }

    /// The group a joined row stands for, when the database added its table's rows up.
    fn fold<'f>(&self, row: &Joined, folds: &'f [Fold]) -> Option<&'f Fold> {
        let g = self.grouped.as_ref()?;
        let place = row[g.table].as_ref()?.get(self.asks[g.table].fields.len())?.as_deref()?;
        folds.get(place.parse::<usize>().ok()?)
    }

    /// [`Plan::aggregate`] over rows some of which stand for many.
    fn aggregate_groups(&self, agg: Aggregate, arg: Option<&ColumnRef>, members: &[&Joined], ts: &[(String, String)], folds: &[Fold]) -> Result<Option<String>, String> {
        let many = |c: &str| format!("The sum of {c} is too large.");
        let rows = |m: &Joined| self.fold(m, folds).map_or(1, |f| f.rows);
        let Some(c) = arg else {
            return Ok(Some(members.iter().map(|m| i128::from(rows(m))).sum::<i128>().to_string()));
        };
        let added = self.slot(c, ts).and_then(|(i, f)| self.grouped.as_ref().filter(|g| g.table == i).and_then(|g| g.added[f]));
        let numeric = self.numeric(c, ts);
        let (mut count, mut sum, mut best) = (0i128, Dec::ZERO, None::<String>);
        let mut offer = |v: &str| {
            let better = best.as_deref().is_none_or(|b| {
                let o = compare(Some(v), Some(b), numeric);
                if agg == Aggregate::Min { o.is_lt() } else { o.is_gt() }
            });
            if better {
                best = Some(v.to_string());
            }
        };
        for m in members {
            let cell = match added {
                Some(i) => self.fold(m, folds).and_then(|f| f.cells[i].clone()).unwrap_or(Cell::Empty),
                None => self.value(m, c, ts).map_or(Cell::Empty, |v| Cell::Same(v.to_string(), rows(m))),
            };
            match cell {
                Cell::Empty => {}
                Cell::Many(n) => count += i128::from(n),
                Cell::Same(v, n) => {
                    let v = v.trim();
                    if v.is_empty() {
                        continue;
                    }
                    count += i128::from(n);
                    match agg {
                        Aggregate::Min | Aggregate::Max => offer(v),
                        Aggregate::Sum | Aggregate::Avg => {
                            let d = Dec::parse(v).ok_or_else(|| format!("{} holds “{v}”, which is not a number.", c.name))?;
                            sum = d.checked_mul(Dec::from_i64(n)).and_then(|d| sum.checked_add(d)).ok_or_else(|| many(&c.name))?;
                        }
                        Aggregate::Count => {}
                    }
                }
                Cell::Number { count: n, sum: part, low, high } => {
                    count += i128::from(n);
                    match agg {
                        Aggregate::Min => offer(&low),
                        Aggregate::Max => offer(&high),
                        _ => sum = sum.checked_add(part).ok_or_else(|| many(&c.name))?,
                    }
                }
            }
        }
        Ok(match agg {
            Aggregate::Count => Some(count.to_string()),
            _ if count == 0 => None,
            Aggregate::Min | Aggregate::Max => best.map(|v| key_of(&v, numeric)),
            Aggregate::Sum => Some(sum.to_string()),
            Aggregate::Avg => Some(sum.div_count(count).ok_or_else(|| format!("The average of {} is too large.", c.name))?.to_string()),
        })
    }

    fn aggregate(&self, agg: Aggregate, arg: Option<&ColumnRef>, members: &[&Joined], ts: &[(String, String)], folds: &[Fold]) -> Result<Option<String>, String> {
        if self.grouped.is_some() {
            return self.aggregate_groups(agg, arg, members, ts, folds);
        }
        let Some(c) = arg else {
            return Ok(Some(members.len().to_string()));
        };
        let present: Vec<&str> = members.iter().filter_map(|m| self.value(m, c, ts)).map(str::trim).filter(|v| !v.is_empty()).collect();
        if agg == Aggregate::Count {
            return Ok(Some(present.len().to_string()));
        }
        if present.is_empty() {
            return Ok(None);
        }
        let numeric = self.numeric(c, ts);
        match agg {
            Aggregate::Min | Aggregate::Max => {
                let pick = present.iter().copied().reduce(|a, b| {
                    let o = compare(Some(a), Some(b), numeric);
                    if (agg == Aggregate::Min) == (o != Ordering::Greater) {
                        a
                    } else {
                        b
                    }
                });
                Ok(pick.map(|v| key_of(v, numeric)))
            }
            Aggregate::Sum | Aggregate::Avg => {
                let mut sum = Dec::ZERO;
                for v in &present {
                    let d = Dec::parse(v).ok_or_else(|| format!("{} holds “{v}”, which is not a number.", c.name))?;
                    sum = sum.checked_add(d).ok_or_else(|| format!("The sum of {} is too large.", c.name))?;
                }
                if agg == Aggregate::Sum {
                    Ok(Some(sum.to_string()))
                } else {
                    Ok(Some(sum.div_count(present.len() as i128).ok_or_else(|| format!("The average of {} is too large.", c.name))?.to_string()))
                }
            }
            Aggregate::Count => unreachable!(),
        }
    }
}

/// How `value` stands to one end of a range: by number for a numeric column, by day for two dates (however each is
/// written, and whatever time follows, so a period's last day is whole), else by text. `None` for a value that is empty
/// or no number: such a row is in no range.
fn against(value: &str, end: &str, numeric: bool) -> Option<Ordering> {
    let (value, end) = (value.trim(), end.trim());
    if value.is_empty() {
        return None;
    }
    if numeric {
        return Some(Dec::parse(value)?.cmp(&Dec::parse(end)?));
    }
    use crate::formula::date::parse;
    match (parse(value), parse(end)) {
        (Some(a), Some(b)) => Some(a.cmp(&b)),
        (None, Some(_)) => None,
        _ => Some(value.cmp(end)),
    }
}

/// NULL first, then numbers by value when both are numbers, then text by bytes.
fn compare(a: Option<&str>, b: Option<&str>, numeric: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Less,
        (_, None) => Ordering::Greater,
        (Some(a), Some(b)) => {
            if numeric {
                if let (Some(x), Some(y)) = (Dec::parse(a), Dec::parse(b)) {
                    return x.cmp(&y);
                }
            }
            a.trim_end().cmp(b.trim_end())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plan, Bars, OutColumn, Rows, Table};
    use crate::decimal::Dec;
    use crate::fields::Catalog;
    use crate::model::DataSource;
    use crate::sql::{parse_sent, Dialect};

    fn sources() -> Vec<DataSource> {
        [include_str!("../tests/fixtures/LEDGER-PG.cdsrc"), include_str!("../tests/fixtures/CUSTMAST.cdsrc")].iter().map(|t| DataSource::from_toml(t).unwrap()).collect()
    }

    /// Rows as a data program writes them: `\\N` is NULL ([`decode_value`]).
    fn rows(r: &[&[&str]]) -> Rows {
        r.iter().map(|row| row.iter().map(|v| super::decode_value(v)).collect()).collect()
    }

    /// A row in a long field loses its trailing spaces and nothing else, wherever its text ends in a block.
    #[test]
    fn a_rows_padding_is_cut_and_nothing_else() {
        use super::without_trailing_spaces;
        for used in [0, 1, 63, 64, 65, 127, 128, 200] {
            let text = "x".repeat(used);
            for blanks in [0, 1, 63, 64, 65, 1000] {
                assert_eq!(without_trailing_spaces(&format!("{text}{}", " ".repeat(blanks))), text, "{used} and {blanks}");
            }
        }
        assert_eq!(without_trailing_spaces(&format!("a é{}", " ".repeat(130))), "a é");
        assert_eq!(without_trailing_spaces("a \t  "), "a \t");
    }

    /// A LEFT JOIN keeps a ledger row without a customer (NULL segment); a WHERE on customers then
    /// drops it, as SQL does, because every predicate is applied again after the joins.
    #[test]
    fn a_left_join_keeps_the_unmatched_row_until_where_drops_it() {
        let ds = sources();
        let catalog = Catalog::new(&ds, None).unwrap();
        let sent = parse_sent("SELECT l.cust_id, c.segment FROM ledger AS l LEFT JOIN customers AS c ON c.cust_id = l.cust_id ORDER BY l.cust_id", Dialect::Sql).unwrap();
        let p = plan(&sent, &catalog).unwrap();
        assert_eq!(p.requests[1].fields, ["segment", "cust_id"], "the items' fields first, then the join keys");
        let ledger = rows(&[&["C1"], &["C9"]]);
        let customers = rows(&[&["SMB ", "C1  "]]);
        assert_eq!(p.combine(&[ledger.clone(), customers.clone()]).unwrap().to_json(), r#"{"columns":["cust_id","segment"],"rows":[["C1","SMB"],["C9",null]]}"#);
        let filtered = parse_sent("SELECT l.cust_id, c.segment FROM ledger AS l LEFT JOIN customers AS c ON c.cust_id = l.cust_id WHERE c.segment = 'SMB'", Dialect::Sql).unwrap();
        let p = plan(&filtered, &catalog).unwrap();
        assert_eq!(p.combine(&[ledger, customers]).unwrap().to_json(), r#"{"columns":["cust_id","segment"],"rows":[["C1","SMB"]]}"#);
    }

    /// A row's text carries NULL as `\N` and a tab, a line break or a backslash escaped (PostgreSQL's `COPY` text), and
    /// a NULL acts as SQL's: it joins nothing, matches no filter, is left out of an aggregate, and answers `null`.
    #[test]
    fn a_null_and_escaped_text_cross_a_row_as_sql_reads_them() {
        use super::{decode_value, encode_value};
        for v in [None, Some(""), Some("plain"), Some("a\tb"), Some("two\nlines\r"), Some(r"C:\temp\N"), Some(r"\N")] {
            assert_eq!(decode_value(&encode_value(v)), v.map(String::from), "{v:?}");
        }
        assert_eq!(encode_value(Some("a\tb\\")), r"a\tb\\");
        assert_eq!((decode_value(r"\N"), decode_value(r"\N  "), decode_value("x  ")), (None, None, Some("x".into())), "a field's padding is not data");

        let ds = sources();
        let catalog = Catalog::new(&ds, None).unwrap();
        // A NULL key joins nothing, on either side.
        let sent = parse_sent("SELECT l.cust_id, c.segment FROM ledger AS l LEFT JOIN customers AS c ON c.cust_id = l.cust_id ORDER BY l.cust_id", Dialect::Sql).unwrap();
        let p = plan(&sent, &catalog).unwrap();
        let ledger = rows(&[&["C1"], &[r"\N"]]);
        let customers = rows(&[&["SMB", "C1"], &["Gov", r"\N"]]);
        assert_eq!(p.combine(&[ledger, customers]).unwrap().to_json(), r#"{"columns":["cust_id","segment"],"rows":[[null,null],["C1","SMB"]]}"#);
        // A NULL is left out of SUM and COUNT of a column, groups as its own key (first, as NULLs sort) apart from an
        // empty text, and a tab in a value stays in its value.
        let ledger = rows(&[&["Web", "10.5"], &["Web", r"\N"], &[r"\N", "99"], &["", "5"], &[r"Re\ttail", "1"]]);
        let sent = parse_sent("SELECT l.channel, SUM(l.revenue) AS revenue, COUNT(l.revenue) AS n FROM ledger AS l GROUP BY l.channel ORDER BY l.channel", Dialect::Sql).unwrap();
        let p = plan(&sent, &catalog).unwrap();
        assert_eq!(p.combine(std::slice::from_ref(&ledger)).unwrap().to_json(), "{\"columns\":[\"channel\",\"revenue\",\"n\"],\"rows\":[[null,99,1],[\"\",5,1],[\"Re\\ttail\",1,1],[\"Web\",10.5,1]]}");
        // A NULL matches no filter.
        let sent = parse_sent("SELECT l.channel, SUM(l.revenue) AS revenue FROM ledger AS l WHERE l.channel IN ('Web', 'Retail') GROUP BY l.channel", Dialect::Sql).unwrap();
        let p = plan(&sent, &catalog).unwrap();
        assert_eq!(p.combine(&[ledger]).unwrap().to_json(), r#"{"columns":["channel","revenue"],"rows":[["Web",10.5]]}"#);
    }

    /// Groups in their dimensions' own order, whatever row comes first: a filter does not shuffle a chart's months. A
    /// missing value goes last, and names with no order of their own keep the rows'.
    #[test]
    fn groups_nobody_sorted_have_their_own_order() {
        let ds = sources();
        let catalog = Catalog::new(&ds, None).unwrap();
        let ledger = rows(&[&["Jun", "3"], &[r"\N", "9"], &["Jan", "1"], &["Mar", "2"], &["Jan", "1"]]);
        let by = |column: &str, tail: &str| {
            let sent = parse_sent(&format!("SELECT l.{column}, SUM(l.revenue) AS revenue FROM ledger AS l GROUP BY l.{column}{tail}"), Dialect::Sql).unwrap();
            plan(&sent, &catalog).unwrap()
        };
        assert_eq!(by("month", "").combine(std::slice::from_ref(&ledger)).unwrap().to_json(), r#"{"columns":["month","revenue"],"rows":[["Jan",2],["Mar",2],["Jun",3],[null,9]]}"#);
        assert_eq!(by("month", " ORDER BY revenue DESC").combine(&[ledger]).unwrap().to_json(), r#"{"columns":["month","revenue"],"rows":[[null,9],["Jun",3],["Jan",2],["Mar",2]]}"#, "a sort asked for is kept");
        let channels = rows(&[&["Web", "3"], &["Retail", "1"]]);
        assert_eq!(by("channel", "").combine(&[channels]).unwrap().to_json(), r#"{"columns":["channel","revenue"],"rows":[["Web",3],["Retail",1]]}"#);
    }

    /// A call's run: the requests in order, rows by handle, the answer only after every source,
    /// and an answer longer than its receiver loses whole rows, never its JSON shape.
    #[test]
    fn a_run_asks_each_source_once_takes_rows_by_handle_and_answers_within_its_size() {
        let ds = sources();
        let catalog = Catalog::new(&ds, None).unwrap();
        let sent = parse_sent("SELECT l.channel, c.segment FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id ORDER BY l.channel", Dialect::Sql).unwrap();
        let mut run = super::Run::new(plan(&sent, &catalog).unwrap());
        let (h1, r1) = run.next_request("ana").unwrap();
        assert_eq!((h1, &r1[3..12]), (1, &b"LEDGER-PG"[..]));
        assert!(run.answer(1000).unwrap_err().starts_with("DS-CUSTMAST was not asked yet"));
        let (h2, _) = run.next_request("ana").unwrap();
        assert_eq!(h2, 2);
        assert!(run.next_request("ana").is_none());
        for (h, row) in [(1, "Web\tC1      "), (1, "Retail\tC2"), (2, "SMB\tC1"), (2, "Ent\tC2    ")] {
            run.add_row(h, row).unwrap();
        }
        assert_eq!(run.add_row(3, "x").unwrap_err(), "3 is not a batch of this call; use the handle INSIGHT-NEXT-REQUEST gave.");
        assert_eq!(run.add_row(0, "x").unwrap_err(), "0 is not a batch of this call; use the handle INSIGHT-NEXT-REQUEST gave.");
        assert_eq!(run.clone().answer(1000).unwrap_err(), "3 is not a batch of this call; use the handle INSIGHT-NEXT-REQUEST gave.", "the first refusal is the answer");
        run.failed = None;
        let full = r#"{"columns":["channel","segment"],"rows":[["Retail","Ent"],["Web","SMB"]]}"#;
        assert_eq!(run.answer(1000).unwrap(), (full.to_string(), false));
        assert_eq!(run.answer(full.len() - 1).unwrap(), (r#"{"columns":["channel","segment"],"rows":[["Retail","Ent"]]}"#.to_string(), true));
        assert!(run.answer(10).unwrap_err().starts_with("The answer's columns alone"));
    }

    /// A pivot table's totals are whole or there is no answer: its rows alone are left out.
    #[test]
    fn a_pivot_tables_totals_are_never_cut() {
        use crate::pivot::Totals;
        let cell = |s: &str| Some(s.to_string());
        let column = |name: &str, numeric| OutColumn { name: name.into(), numeric };
        let rows: Vec<Vec<Option<String>>> = ["East", "North"].iter().map(|r| vec![cell(r), cell("1")]).collect();
        let t = Table { columns: vec![column("region", false), column("sales", true)], rows, totals: vec![Totals { by: vec![], rows: vec![vec![None, cell("2")]] }] };
        let full = t.to_json();
        assert_eq!(full, r#"{"columns":["region","sales"],"rows":[["East",1],["North",1]],"totals":[{"by":[],"rows":[[null,2]]}]}"#);
        let (one, cut) = t.to_json_within(full.len() - 1).unwrap();
        assert!(cut && one.contains(r#""rows":[["East",1]],"totals":[{"by":[],"rows":[[null,2]]}]"#), "{one}");
        assert_eq!(t.to_json_within(one.len() - 1), None, "totals of no row at all");
    }

    /// The five aggregates a model's measure may have, over text and numbers, and over nothing.
    #[test]
    fn count_avg_min_max_and_sum_over_groups_and_over_no_rows() {
        let ds = sources();
        let catalog = Catalog::new(&ds, None).unwrap();
        let sent = parse_sent("SELECT l.channel, COUNT(*) AS n, AVG(l.revenue) AS avg, MIN(l.month) AS first, MAX(l.orders) AS most, COUNT(l.cost) AS costed FROM ledger AS l GROUP BY l.channel ORDER BY n DESC", Dialect::Sql).unwrap();
        let p = plan(&sent, &catalog).unwrap();
        assert_eq!(p.requests[0].fields, ["channel", "revenue", "month", "orders", "cost"]);
        let ledger = rows(&[&["Web", "10", "Mar", "1", "2"], &["Web", "20.5", "Apr", "12", " "], &["Retail", "7", "Jan", "3", "1"]]);
        assert_eq!(
            p.combine(&[ledger]).unwrap().to_json(),
            r#"{"columns":["channel","n","avg","first","most","costed"],"rows":[["Web",2,15.25,"Apr",12,1],["Retail",1,7,"Jan",3,1]]}"#
        );
        let total = parse_sent("SELECT COUNT(*) AS n, SUM(l.revenue) AS revenue FROM ledger AS l", Dialect::Sql).unwrap();
        let p = plan(&total, &catalog).unwrap();
        assert_eq!(p.requests[0].fields, ["revenue"]);
        assert_eq!(p.combine(&[Vec::new()]).unwrap().to_json(), r#"{"columns":["n","revenue"],"rows":[[0,null]]}"#, "an aggregate of nothing is one row");
    }

    #[test]
    fn decimals_parse_add_average_and_print_exactly() {
        let d = |t: &str| Dec::parse(t).unwrap_or_else(|| panic!("{t}"));
        for (text, shown) in [("12", "12"), ("-12.50", "-12.5"), ("+0.5", "0.5"), ("0007", "7"), ("12.50-", "-12.5"), (" 3.000 ", "3"), (".25", "0.25")] {
            assert_eq!(d(text).to_string(), shown, "{text}");
        }
        for bad in ["", "-", ".", "1.2.3", "12a", "1e5", "N/A"] {
            assert!(Dec::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(d("0.1").checked_add(d("0.2")).unwrap().to_string(), "0.3", "no binary rounding");
        assert_eq!(d("10").div_count(3).unwrap().to_string(), "3.333333");
        assert_eq!(d("-10").div_count(3).unwrap().to_string(), "-3.333333");
        assert_eq!(d("2").div_count(3).unwrap().to_string(), "0.666667", "half away from zero");
        assert!(d("9.5") < d("10") && d("-1") < d("0.01"));
    }

    /// Each number in its bar, the highest in the last one, what is beyond the ends in the nearest; an empty bar is not said.
    #[test]
    fn values_and_their_rows_are_folded_into_bars() {
        let bars = Bars { from: "-10".into(), to: "10".into(), count: 4 };
        let cell = |s: &str| Some(s.to_string());
        let rows = [("-10", "1"), ("-5.01", "2"), ("-5", "4"), ("9.99", "8"), ("10", "16"), ("11", "32"), ("-99", "64")];
        let table = Table { columns: Vec::new(), rows: rows.iter().map(|(v, n)| vec![cell(v), cell(n)]).chain([vec![None, cell("9")]]).collect(), totals: Vec::new() };
        assert_eq!(bars.fold(table).to_json(), r#"{"columns":["bar","rows"],"rows":[[0,67],[1,4],[3,56]]}"#);
        assert!(bars.whole() && !Bars { to: "-10".into(), ..bars }.whole());
    }
}
