// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What INSIGHT-SERVICE runs (spec 117 §7.4, §10), as Rust the built-in `INSIGHT-SQL-PARSE` (T13)
//! hands to the generated backend:
//!
//! 1. [`check`] compares the statement a page sent with the frozen query of its visual in that
//!    version. The tables and joins must be the query's, its fixed filter must be there, every
//!    column must be a field of the query, every aggregate the model's for that measure, and
//!    the extra predicates `=` or `IN` on fields. Anything else is refused (status 90, A14).
//! 2. [`secure`] adds the policies of the identity, after the check, so no statement can leave
//!    them out. A row policy becomes a predicate, joining the policy's table on the model's
//!    joins when the statement does not read it. A field a column policy denies becomes
//!    `NULL AS name`. The answer is capped at `max_rows_per_query`.
//!
//! Both fail closed: a policy that cannot be applied refuses the statement, and an identity
//! without the claim a row policy needs gets no rows.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::fields::{resolve, Catalog, FieldKind, QueryField};
use crate::model::{ColumnAction, SemanticModel};
use crate::sql::{self, Aggregate, ColumnRef, Columns, Join, JoinKind, Literal, Predicate, SelectItem, Sent, SentItem, TableRef};

/// Who is asking: the claims `WS-CLAIM` reads, and the identity provider's groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub claims: BTreeMap<String, Vec<String>>,
    pub groups: Vec<String>,
}

/// A statement refused with status 90, and why. The page and the audit line show the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub message: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

fn refused<T>(message: impl Into<String>) -> Result<T, Refused> {
    Err(Refused { message: message.into() })
}

/// A statement that passed the check: the field each part of it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// The field of each item, in order.
    pub items: Vec<String>,
    /// The field of each `GROUP BY` key.
    pub group_by: Vec<String>,
    /// The field of each `ORDER BY` key.
    pub order_by: Vec<String>,
    /// The predicates the page added to the query's fixed filter: their place in the statement's
    /// filter, and their field.
    pub extra: Vec<(usize, String)>,
}

/// §7.4 step 1: does `sent` stay inside `frozen`, its visual's query in the version?
pub fn check(sent: &Sent, frozen: &sql::Query, catalog: &Catalog) -> Result<Checked, Refused> {
    let fields = resolve(frozen, catalog).map_err(|e| Refused { message: format!("The version's query does not resolve: {e}") })?;
    if !same_table(&sent.from, &frozen.from) {
        return refused(format!("The statement reads {}; its query reads {}. Send the query's FROM as it is.", sent.from, frozen.from));
    }
    let same_joins = sent.joins.len() == frozen.joins.len()
        && sent.joins.iter().zip(&frozen.joins).all(|(a, b)| a.kind == b.kind && same_table(&a.table, &b.table) && a.on == b.on);
    if !same_joins {
        return refused("The statement's joins are not its query's. Send the query's JOIN clauses as they are.");
    }
    let mut extra: Vec<usize> = (0..sent.filter.len()).collect();
    for p in &frozen.filter {
        match extra.iter().position(|&i| sent.filter[i] == *p) {
            Some(at) => {
                extra.remove(at);
            }
            None => return refused(format!("The statement leaves out the query's fixed filter {p}.")),
        }
    }

    let field_of = |c: &ColumnRef| -> Result<QueryField, Refused> {
        let one = sql::Query {
            columns: Columns::Items(vec![SelectItem::Column { column: c.clone(), name: None }]),
            from: frozen.from.clone(),
            joins: frozen.joins.clone(),
            filter: Vec::new(),
        };
        let f = resolve(&one, catalog).map_err(|e| Refused { message: e.message })?.remove(0);
        if !fields.iter().any(|g| g.name == f.name) {
            return refused(format!("{c} is not a field of the version's query."));
        }
        Ok(f)
    };

    let mut items = Vec::new();
    let mut plain = Vec::new();
    let mut aggregated = false;
    for item in &sent.items {
        match item {
            SentItem::Column { column, .. } => {
                let f = field_of(column)?;
                plain.push(f.name.clone());
                items.push(f.name);
            }
            SentItem::Aggregate { agg, arg: None, .. } => {
                return refused(format!("{}(*) is not a measure of the model. Send a measure of the query.", agg.name()));
            }
            SentItem::Aggregate { agg, arg: Some(column), .. } => {
                let f = field_of(column)?;
                match f.kind {
                    FieldKind::Measure(model) if Aggregate::from(model) == *agg => {}
                    FieldKind::Measure(model) => {
                        return refused(format!(
                            "{}({column}) is not how the model adds up {}: it uses {}.",
                            agg.name(),
                            f.name,
                            Aggregate::from(model).name()
                        ))
                    }
                    FieldKind::Dimension => {
                        return refused(format!("{} is a dimension; the model adds up measures only.", f.name));
                    }
                }
                aggregated = true;
                items.push(f.name);
            }
            SentItem::Null { name } => return refused(format!("NULL AS {name} is not sent by a page.")),
        }
    }
    let group_by: Vec<String> = sent.group_by.iter().map(|c| field_of(c).map(|f| f.name)).collect::<Result<_, _>>()?;
    if aggregated {
        if let Some(loose) = plain.iter().find(|n| !group_by.contains(n)) {
            return refused(format!("{loose} is listed beside a measure: add it to GROUP BY."));
        }
    }
    let mut order_by = Vec::new();
    for key in &sent.order_by {
        let named = key.key.qualifier.is_none().then(|| {
            sent.items.iter().zip(&items).find(|(item, _)| output_name(item).eq_ignore_ascii_case(&key.key.name))
        });
        match named.flatten() {
            Some((_, field)) => order_by.push(field.clone()),
            None => order_by.push(field_of(&key.key)?.name),
        }
    }
    let extra = extra.into_iter().map(|i| field_of(predicate_column(&sent.filter[i])).map(|f| (i, f.name))).collect::<Result<_, _>>()?;
    Ok(Checked { items, group_by, order_by, extra })
}

/// The name an item has in the answer.
fn output_name(item: &SentItem) -> &str {
    match item {
        SentItem::Column { name: Some(n), .. } | SentItem::Aggregate { name: n, .. } | SentItem::Null { name: n } => n,
        SentItem::Column { column, name: None } => &column.name,
    }
}

fn predicate_column(p: &Predicate) -> &ColumnRef {
    match p {
        Predicate::Eq(c, _) | Predicate::In(c, _) => c,
    }
}

fn same_table(a: &TableRef, b: &TableRef) -> bool {
    let alias = |t: &TableRef| t.alias.clone().unwrap_or_else(|| t.table.clone()).to_ascii_lowercase();
    a.table.eq_ignore_ascii_case(&b.table) && alias(a) == alias(b)
}

/// What to run, or that the identity sees no rows.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Run {
        /// The statement the data programs run: the one sent, with the policies.
        statement: Box<Sent>,
        /// What was added, for the Query tab's comments (`added: row-level security (…)`).
        notes: Vec<String>,
        /// The answer's fields a column policy denies, and how: `hide` shows *Restricted*,
        /// `mask` shows blanks.
        restricted: Vec<(String, ColumnAction)>,
    },
    /// A row policy leaves this identity no rows; nothing is run.
    NoRows { reason: String },
}

/// §7.4 step 2: the statement with the identity's policies, after [`check`].
pub fn secure(sent: &Sent, checked: &Checked, catalog: &Catalog, identity: &Identity, max_rows: u64) -> Result<Outcome, Refused> {
    let mut statement = sent.clone();
    let mut notes = Vec::new();
    let mut restricted = Vec::new();

    if let Some(model) = catalog.model() {
        // Row policies: one predicate each, first in WHERE, in the model's order.
        let mut added = 0;
        for p in &model.row_policies {
            let values = identity.claims.get(&p.claim).filter(|v| !v.is_empty());
            let Some(values) = values else {
                return Ok(Outcome::NoRows {
                    reason: format!("The identity has no {} claim, so the row policy on {}.{} leaves no rows.", p.claim, p.table, p.column),
                });
            };
            if p.all_rows.as_ref().is_some_and(|all| values.contains(all)) {
                continue;
            }
            let alias = match alias_of(&statement, &p.table) {
                Some(a) => a,
                None => join_to(&mut statement, model, &p.table).ok_or_else(|| Refused {
                    message: format!("The row policy on {} cannot be applied: the model joins none of this statement's tables to it.", p.table),
                })?,
            };
            let column = ColumnRef { qualifier: Some(alias), name: p.column.clone() };
            let mut literals: Vec<Literal> = values.iter().map(|v| Literal::Text(v.clone())).collect();
            let predicate = if literals.len() == 1 { Predicate::Eq(column.clone(), literals.remove(0)) } else { Predicate::In(column.clone(), literals) };
            statement.filter.insert(added, predicate);
            added += 1;
            notes.push(format!("added: row-level security ({column} from claim {})", p.claim));
        }

        // Column policies: what this identity's groups are denied.
        let mut denied: BTreeMap<&str, ColumnAction> = BTreeMap::new();
        for c in &model.column_policies {
            if c.deny_groups.iter().any(|g| identity.groups.contains(g)) {
                for f in &c.fields {
                    denied.entry(f.as_str()).or_insert(c.action);
                }
            }
        }
        if let Some((_, field)) = checked.extra.iter().find(|(_, f)| denied.contains_key(f.as_str())) {
            return refused(format!("{field} is restricted for this identity, so the statement cannot filter on it."));
        }
        let mut masked = Vec::new();
        for (item, field) in statement.items.iter_mut().zip(&checked.items) {
            if let Some(action) = denied.get(field.as_str()) {
                let name = output_name(item).to_string();
                restricted.push((name.clone(), *action));
                masked.push(name.clone());
                *item = SentItem::Null { name };
            }
        }
        let keep = |fields: &[String], i: usize| !denied.contains_key(fields[i].as_str());
        statement.group_by = statement.group_by.iter().enumerate().filter(|(i, _)| keep(&checked.group_by, *i)).map(|(_, c)| c.clone()).collect();
        statement.order_by = statement.order_by.iter().enumerate().filter(|(i, _)| keep(&checked.order_by, *i)).map(|(_, k)| k.clone()).collect();
        if !masked.is_empty() {
            notes.push(format!("added: column-level security ({})", masked.join(", ")));
        }
    }

    if max_rows > 0 && statement.limit.is_none_or(|n| n > max_rows) {
        statement.limit = Some(max_rows);
        notes.push(format!("added: LIMIT {max_rows} (max_rows_per_query)"));
    }
    Ok(Outcome::Run { statement: Box::new(statement), notes, restricted })
}

/// Both steps: the statement INSIGHT-SERVICE runs for `sent`, or why it is refused.
pub fn run(sent: &Sent, frozen: &sql::Query, catalog: &Catalog, identity: &Identity, max_rows: u64) -> Result<Outcome, Refused> {
    let checked = check(sent, frozen, catalog)?;
    secure(sent, &checked, catalog, identity, max_rows)
}

/// The alias the statement reads `table` by.
fn alias_of(s: &Sent, table: &str) -> Option<String> {
    std::iter::once(&s.from)
        .chain(s.joins.iter().map(|j| &j.table))
        .find(|t| t.table.eq_ignore_ascii_case(table))
        .map(|t| t.alias.clone().unwrap_or_else(|| t.table.clone()))
}

/// Adds the shortest chain of the model's joins from a table the statement reads to `target`,
/// as inner joins, and answers the alias `target` is read by.
fn join_to(s: &mut Sent, model: &SemanticModel, target: &str) -> Option<String> {
    let start: Vec<String> = std::iter::once(&s.from).chain(s.joins.iter().map(|j| &j.table)).map(|t| t.table.to_ascii_lowercase()).collect();
    // Breadth-first over the model's joins: each table reached, and the hop that reached it.
    let mut came_from: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut queue: VecDeque<String> = start.iter().cloned().collect();
    let target = target.to_ascii_lowercase();
    while let Some(at) = queue.pop_front() {
        if at == target {
            break;
        }
        for (i, j) in model.joins.iter().enumerate() {
            let (l, r) = (j.left.to_ascii_lowercase(), j.right.to_ascii_lowercase());
            let next = if l == at { r } else if r == at { l } else { continue };
            if start.contains(&next) || came_from.contains_key(&next) {
                continue;
            }
            came_from.insert(next.clone(), (at.clone(), i));
            queue.push_back(next);
        }
    }
    let mut hops = Vec::new();
    let mut at = target.clone();
    while let Some((prev, i)) = came_from.get(&at) {
        hops.push((prev.clone(), at.clone(), *i));
        at = prev.clone();
    }
    if hops.is_empty() {
        return None;
    }
    hops.reverse();
    for (from, to, i) in hops {
        let j = &model.joins[i];
        let from_alias = alias_of(s, &from)?;
        let taken = |a: &str| {
            std::iter::once(&s.from).chain(s.joins.iter().map(|j| &j.table)).any(|t| t.alias.as_deref().unwrap_or(&t.table).eq_ignore_ascii_case(a))
        };
        let mut alias = to.clone();
        let mut n = 2;
        while taken(&alias) {
            alias = format!("{to}_{n}");
            n += 1;
        }
        let forward = j.left.eq_ignore_ascii_case(&from);
        let on = j
            .on
            .iter()
            .map(|(lcol, rcol)| {
                let (mine, theirs) = if forward { (rcol, lcol) } else { (lcol, rcol) };
                (
                    ColumnRef { qualifier: Some(alias.clone()), name: mine.clone() },
                    ColumnRef { qualifier: Some(from_alias.clone()), name: theirs.clone() },
                )
            })
            .collect();
        let table = TableRef { table: to.clone(), alias: (alias != to).then(|| alias.clone()) };
        s.joins.push(Join { kind: JoinKind::Inner, table, on });
    }
    alias_of(s, &target)
}

// ── `COBOL::"INSIGHT-SQL-PARSE"` (T13) ───────────────────────────────────────────────────────────

/// `INSIGHT-QUERY` (contract 2, §7.2), as the built-in reads the group: each field's width, in
/// order. `cobolt-codegen`'s `INSIGHT-QUERY.cpy` is the same layout; a test holds the two equal.
pub const QUERY_LAYOUT: [(&str, usize); 8] = [
    ("IQ-CONTRACT", 3),
    ("IQ-INSIGHT", 64),
    ("IQ-VERSION", 16),
    ("IQ-PAGE", 64),
    ("IQ-VISUAL", 64),
    ("IQ-LANG", 8),
    ("IQ-TEXT-LEN", 6),
    ("IQ-TEXT", 16000),
];

/// The data contract `INSIGHT-QUERY` carries.
pub const QUERY_CONTRACT: u32 = 2;

/// The built-in's status: the statement is to be run.
pub const STATUS_RUN: &str = "00";
/// The built-in's status: a row policy leaves the caller no rows, and nothing is to be run.
pub const STATUS_NO_ROWS: &str = "20";
/// The built-in's status: the statement is refused (§7.4 step 1, A14), or the version cannot be
/// served. The message says why.
pub const STATUS_REFUSED: &str = "90";

/// Why a statement was refused, in the fixed words the server's `refused` record carries (spec 117 §7, T16d). A refusal's
/// message may quote the statement or the caller's values, so it is never logged; these name only the step that refused.
pub mod refusal {
    /// The `INSIGHT-QUERY` record is not one: a contract, a language or an id it cannot be.
    pub const REQUEST: &str = "insight request malformed";
    /// The version asked for is not served: unknown, not published, or its files do not match their sums.
    pub const VERSION: &str = "insight version not served";
    /// The page, the visual or its query is not in that version.
    pub const VISUAL: &str = "insight visual unknown";
    /// The version's own query or data sources cannot be read.
    pub const DAMAGED: &str = "insight version unreadable";
    /// The statement is not the visual's query with allowed predicates, or it would not fit the data contract.
    pub const STATEMENT: &str = "insight statement refused";
    /// Every note, for a test that holds the log to them.
    pub const ALL: [&str; 5] = [REQUEST, VERSION, VISUAL, DAMAGED, STATEMENT];
}

/// One `INSIGHT-QUERY` record, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsightQuery {
    pub insight: String,
    /// `draft`, or the version number.
    pub version: String,
    pub page: String,
    pub visual: String,
    pub dialect: sql::Dialect,
    pub text: String,
}

impl InsightQuery {
    /// Reads the group's bytes by [`QUERY_LAYOUT`]. A record shorter than the layout reads as if
    /// padded with spaces, as a COBOL group shorter than its receiver would be.
    pub fn from_record(record: &[u8]) -> Result<InsightQuery, Refused> {
        let mut at = 0;
        let mut field = |width: usize| -> &[u8] {
            let start = at.min(record.len());
            let end = (at + width).min(record.len());
            at += width;
            &record[start..end]
        };
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
        let contract = text(field(3));
        let insight = text(field(64));
        let version = text(field(16));
        let page = text(field(64));
        let visual = text(field(64));
        let lang = text(field(8));
        let len = text(field(6));
        let body = field(16000);
        if contract.parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            return refused(format!("IQ-CONTRACT is “{contract}”; this backend reads contract {QUERY_CONTRACT}."));
        }
        let dialect = match lang.to_ascii_uppercase().as_str() {
            "SQL" => sql::Dialect::Sql,
            "PARTIQL" => sql::Dialect::Partiql,
            _ => return refused(format!("IQ-LANG is “{lang}”; send SQL or PARTIQL.")),
        };
        let n: usize = len.parse().map_err(|_| Refused { message: format!("IQ-TEXT-LEN is “{len}”, not a length.") })?;
        if n > body.len() {
            return refused(format!("IQ-TEXT-LEN is {n}, longer than IQ-TEXT."));
        }
        let text = std::str::from_utf8(&body[..n]).map_err(|_| Refused { message: "IQ-TEXT is not UTF-8 text.".into() })?.to_string();
        Ok(InsightQuery { insight, version, page, visual, dialect, text })
    }
}

/// What the built-in answers: its status, its message, and the statement to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// [`STATUS_RUN`], [`STATUS_NO_ROWS`] or [`STATUS_REFUSED`].
    pub status: &'static str,
    /// Why it was refused or has no rows; for a statement to run, the notes of what was added,
    /// separated by `; `.
    pub message: String,
    /// The statement to run, in canonical SQL (§7.4); empty unless the status is [`STATUS_RUN`].
    pub statement: String,
    /// For a refusal, which step refused it, in the [`refusal`] words the server logs; `None` otherwise.
    pub refused: Option<&'static str>,
}

impl Answer {
    fn refused(r: Refused, note: &'static str) -> Answer {
        Answer { status: STATUS_REFUSED, message: r.message, statement: String::new(), refused: Some(note) }
    }
}

/// An insight's id as a folder name: letters, digits, `-` and `_`, at most 64. Anything else is
/// refused before a path is made of it, so a page cannot name a folder outside `insights/`.
fn safe_id(id: &str) -> Result<&str, Refused> {
    let ok = !id.is_empty() && id.len() <= 64 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(id)
    } else {
        refused(format!("“{id}” is not an insight id."))
    }
}

/// `IQ-VERSION` as a version's number (`1`, `v1`, `0001`); `draft` is not one.
fn version_number(version: &str) -> Result<u32, Refused> {
    version.trim_start_matches(['v', 'V']).parse().map_err(|_| Refused { message: format!("IQ-VERSION is “{version}”; send draft or a version number.") })
}

fn read(path: &std::path::Path) -> Result<String, Refused> {
    std::fs::read_to_string(path).map_err(|e| Refused { message: format!("{} cannot be read: {e}", path.display()) })
}

/// The data sources of a folder, every `*.cdsrc` in name order.
fn sources_in(dir: &std::path::Path) -> Result<Vec<crate::model::DataSource>, Refused> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| Refused { message: format!("{} cannot be read: {e}", dir.display()) })?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "cdsrc"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| crate::model::DataSource::from_toml(&read(p)?).map_err(|e| Refused { message: format!("{}: {e}", p.display()) }))
        .collect()
}

/// What a version (or the draft) serves: its definition, its model and its sources.
struct Served {
    insight: crate::model::Insight,
    model: SemanticModel,
    sources: Vec<crate::model::DataSource>,
}

/// Loads `insights/<id>/` under the project folder `root`: the draft, with the project's model
/// and sources, or a version, verified against its `SHA256SUMS` first (A8, A20).
fn load(root: &std::path::Path, id: &str, version: &str) -> Result<Served, Refused> {
    let insights = root.join("insights");
    let folder = insights.join(safe_id(id)?);
    let parse_insight = |p: &std::path::Path| crate::model::Insight::from_json(&read(p)?).map_err(|e| Refused { message: format!("{}: {e}", p.display()) });
    let parse_model = |p: &std::path::Path| SemanticModel::from_toml(&read(p)?).map_err(|e| Refused { message: format!("{}: {e}", p.display()) });
    if version.eq_ignore_ascii_case("draft") {
        let insight = parse_insight(&folder.join("insight.cins"))?;
        // The model is a project path under `insights/models/`, and nothing else.
        let rel = std::path::Path::new(&insight.model);
        let inside = rel.starts_with("insights/models") && rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside {
            return refused(format!("The draft names the model “{}”, which is not under insights/models/.", insight.model));
        }
        let model = parse_model(&root.join(rel))?;
        let sources = sources_in(&insights.join("datasources"))?;
        return Ok(Served { insight, model, sources });
    }
    let number = version_number(version)?;
    let dir = folder.join("versions").join(crate::version::folder_name(number));
    // A version never published is said as such, not as a damaged one.
    if !dir.is_dir() {
        return refused(format!("{id} has no version {number}."));
    }
    let info = crate::version::verify(&dir).map_err(|e| Refused { message: format!("Version {number} of {id} is not served: {e}") })?;
    if info.insight != id || info.number != number {
        return refused(format!("{} holds version {} of {}, not version {number} of {id}.", dir.display(), info.number, info.insight));
    }
    let insight = parse_insight(&dir.join("insight.cins"))?;
    let model = parse_model(&dir.join("model.csem"))?;
    let sources = sources_in(&dir.join("datasources"))?;
    Ok(Served { insight, model, sources })
}

/// `COBOL::"INSIGHT-SQL-PARSE"`: what INSIGHT-SERVICE does with one `INSIGHT-QUERY`, shared by
/// the interpreter and the WebAssembly runner so both answer the same.
///
/// - `root` is the project folder that holds `insights/`.
/// - `claim` answers a claim of the caller's validated token, empty when it has none, as
///   `WS-CLAIM` does; a claim with several values holds them separated by commas.
/// - `roles` are the caller's roles as the Backend resolved them from its identity settings (`[auth] roles_claims`, or
///   the profile's own claims): the caller's groups, unless `groups_claims` names others.
/// - `groups_claims`, when not blank, names the claims that hold the caller's groups instead, separated by commas or
///   spaces. The generated INSIGHT-SERVICE leaves it blank, so the groups are always the roles the server checks a
///   program's `roles` against, and a deployment's identity settings apply without a new Build (T19).
/// - `max_rows` is `max_rows_per_query`; 0 for no cap.
///
/// The statement is read in the record's language, checked against the frozen query of the
/// visual in that version, and given the caller's policies ([`run`]).
pub fn answer(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64) -> Answer {
    answer_planned(root, record, claim, roles, groups_claims, max_rows).0
}

/// [`answer`], and for a statement to run, how the runner runs it ([`crate::exec::plan`]): what
/// each data program is asked for and how their rows are combined (T16). A statement whose plan
/// would not fit `INSIGHT-REQUEST` is refused here, before any data program runs.
pub fn answer_planned(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64) -> (Answer, Option<crate::exec::Plan>) {
    match answer_inner(root, record, claim, roles, groups_claims, max_rows) {
        Ok(a) => a,
        Err((note, r)) => (Answer::refused(r, note), None),
    }
}

/// A refusal and the step that refused it ([`refusal`]).
type Stopped = (&'static str, Refused);

fn at(note: &'static str) -> impl Fn(Refused) -> Stopped {
    move |r| (note, r)
}

fn answer_inner(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64) -> Result<(Answer, Option<crate::exec::Plan>), Stopped> {
    let q = InsightQuery::from_record(record).map_err(at(refusal::REQUEST))?;
    // An id that is no folder name, or a version that is neither `draft` nor a number, is a request no page makes;
    // `load` checks both again before it makes a path.
    safe_id(&q.insight).map_err(at(refusal::REQUEST))?;
    if !q.version.eq_ignore_ascii_case("draft") {
        version_number(&q.version).map_err(at(refusal::REQUEST))?;
    }
    let served = load(root, &q.insight, &q.version).map_err(at(refusal::VERSION))?;
    let visual_unknown = |message: String| (refusal::VISUAL, Refused { message });
    let page = served.insight.pages.iter().find(|p| p.id == q.page).ok_or_else(|| visual_unknown(format!("{} has no page “{}”.", q.insight, q.page)))?;
    let visual = page.visuals.iter().find(|v| v.id == q.visual).ok_or_else(|| visual_unknown(format!("Page “{}” has no visual “{}”.", q.page, q.visual)))?;
    let query = served.insight.queries.iter().find(|x| x.id == visual.query).ok_or_else(|| visual_unknown(format!("{} names no query “{}”.", q.insight, visual.query)))?;
    let frozen = sql::parse(&query.text, query.lang.into()).map_err(|e| (refusal::DAMAGED, Refused { message: format!("The version's query {} does not parse: {e}", query.id) }))?;
    let sent = sql::parse_sent(&q.text, q.dialect).map_err(|e| (refusal::STATEMENT, Refused { message: e.to_string() }))?;
    let catalog = Catalog::new(&served.sources, Some(&served.model)).map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;

    let values = |text: String| -> Vec<String> { text.split(',').map(str::trim).filter(|v| !v.is_empty()).map(String::from).collect() };
    let mut identity = Identity::default();
    for p in &served.model.row_policies {
        identity.claims.entry(p.claim.clone()).or_insert_with(|| values(claim(&p.claim)));
    }
    let named: Vec<&str> = groups_claims.split([',', ' ']).filter(|n| !n.is_empty()).collect();
    let groups: Vec<String> = if named.is_empty() {
        roles.to_vec()
    } else {
        named.iter().flat_map(|name| claim(name).split([',', ' ']).filter(|g| !g.is_empty()).map(String::from).collect::<Vec<_>>()).collect()
    };
    for g in groups {
        if !identity.groups.contains(&g) {
            identity.groups.push(g);
        }
    }
    Ok(match run(&sent, &frozen, &catalog, &identity, max_rows).map_err(at(refusal::STATEMENT))? {
        Outcome::Run { statement, notes, .. } => {
            let plan = crate::exec::plan(&statement, &catalog).map_err(at(refusal::STATEMENT))?;
            (Answer { status: STATUS_RUN, message: notes.join("; "), statement: statement.to_string(), refused: None }, Some(plan))
        }
        Outcome::NoRows { reason } => (Answer { status: STATUS_NO_ROWS, message: reason, statement: String::new(), refused: None }, None),
    })
}
