// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What INSIGHT-SERVICE runs (spec 117 §7.4, §10), as Rust the built-in `INSIGHT-SQL-PARSE` (T13)
//! hands to the generated backend.
//!
//! The page names a visual and sends the filters that reach it as values (`INSIGHT-QUERY`
//! contract 3, T39b): no query text or statement comes from it, and none goes back. The service
//! loads the version, reads the visual's frozen query, and builds the statement with
//! [`crate::cross::plan`]. Then:
//!
//! 1. [`check`] compares the statement with the frozen query, a second guard on what `plan`
//!    built. The tables and joins must be the query's, its fixed filter must be there, every
//!    column must be a field of the query, every aggregate the model's for that measure or the
//!    one the version's visual chose for it (T53), and the extra predicates `=` or `IN` on fields. Anything else is refused (status 90, A14).
//! 2. [`secure`] adds the policies of the identity, after the check, so no statement can leave
//!    them out. A row policy becomes a predicate, joining the policy's table on the model's
//!    joins when the statement does not read it. A field a column policy denies becomes
//!    `NULL AS name`. The answer is capped at `max_rows_per_query`.
//!
//! Both fail closed: a policy that cannot be applied refuses the statement, and an identity
//! without the claim a row policy needs gets no rows.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::cross::{literal_for, plan, CrossFilter, FilterValues, Filters, Selection, Slicer};
use crate::fields::{query_fields, resolve, Catalog, FieldKind, QueryField};
use crate::model::{ColumnType, ColumnAction, SemanticModel};
use crate::ask::{AskedOf, Asking, Plan as AskedPlan, Question, ASKED_VISUAL, ASK_VISUAL};
use crate::notes::{NotesAsk, Person, NOTES_VISUAL};
use crate::parameters::Given;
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

/// The aggregations a visual chose over its fields' own (T53), as field and aggregate: what
/// [`check`] accepts besides the model's, because the version's visual names them.
pub fn chosen(visual: &crate::model::Visual) -> Vec<(String, Aggregate)> {
    visual
        .agg
        .iter()
        .filter_map(|(key, agg)| {
            let slot = crate::fields::Slot::from_key(key).filter(|s| s.wants_measure())?;
            Some((slot.get(visual)?.to_string(), Aggregate::from(*agg)))
        })
        .collect()
}

/// [`chosen`], and what a narrative's text adds up, which names fields of its query `frozen`.
pub fn chosen_over(visual: &crate::model::Visual, frozen: &sql::Query, catalog: &Catalog) -> Vec<(String, Aggregate)> {
    let mut out = chosen(visual);
    if visual.kind == crate::model::VisualKind::Narrative {
        if let Ok(fields) = resolve(frozen, catalog) {
            out.extend(crate::cross::told_measures(visual, &fields).into_iter().map(|(name, agg)| (name, Aggregate::from(agg))));
        }
    }
    out
}

/// §7.4 step 1: does `sent` stay inside `frozen`, its visual's query in the version? An aggregate
/// is the model's for its measure, or one `chosen` names for it ([`chosen`]).
pub fn check(sent: &Sent, frozen: &sql::Query, catalog: &Catalog, chosen: &[(String, Aggregate)]) -> Result<Checked, Refused> {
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
                    FieldKind::Measure(_) if chosen.iter().any(|(name, a)| *name == f.name && a == agg) => {}
                    FieldKind::Measure(model) => {
                        return refused(format!(
                            "{}({column}) is not how the model adds up {}: it uses {}.",
                            agg.name(),
                            f.name,
                            Aggregate::from(model).name()
                        ))
                    }
                    // T54: a dimension is counted only where the version's visual counts it, and its lowest and highest
                    // are read only for the ends of a range filter.
                    FieldKind::Dimension if matches!(agg, Aggregate::Count | Aggregate::Min | Aggregate::Max) && chosen.iter().any(|(name, a)| *name == f.name && a == agg) => {}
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
    let extra = extra.into_iter().map(|i| field_of(sent.filter[i].column()).map(|f| (i, f.name))).collect::<Result<_, _>>()?;
    Ok(Checked { items, group_by, order_by, extra })
}

/// The name an item has in the answer.
fn output_name(item: &SentItem) -> &str {
    match item {
        SentItem::Column { name: Some(n), .. } | SentItem::Aggregate { name: n, .. } | SentItem::Null { name: n } => n,
        SentItem::Column { column, name: None } => &column.name,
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

    // Row policies: one predicate each, first in WHERE: the model's, in its order, then each curated dataset's that
    // the statement reads (spec 118 R27). A statement that reads only curated datasets reads no table of the model,
    // so the model's are not its: a flow's Output declares its own.
    let reads_a_source = std::iter::once(&sent.from).chain(sent.joins.iter().map(|j| &j.table)).any(|t| catalog.curated_of(&t.table).is_none());
    let mut rules: Vec<(&str, &str, &str, Option<&String>, bool)> = Vec::new();
    if let Some(model) = catalog.model().filter(|_| reads_a_source) {
        rules.extend(model.row_policies.iter().map(|p| (p.table.as_str(), p.column.as_str(), p.claim.as_str(), p.all_rows.as_ref(), false)));
    }
    for c in catalog.curated().filter(|c| alias_of(sent, &c.table.name).is_some()) {
        rules.extend(c.policies().0.iter().map(|p| (c.table.name.as_str(), p.field.as_str(), p.claim.as_str(), p.all_rows.as_ref(), true)));
    }
    let mut added = 0;
    for (table, column, claim, all_rows, curated) in rules {
        let values = identity.claims.get(claim).filter(|v| !v.is_empty());
        let Some(values) = values else {
            return Ok(Outcome::NoRows { reason: format!("The identity has no {claim} claim, so the row policy on {table}.{column} leaves no rows.") });
        };
        if all_rows.is_some_and(|all| values.contains(all)) {
            continue;
        }
        let alias = match (alias_of(&statement, table), curated, catalog.model()) {
            (Some(a), ..) => a,
            (None, false, Some(model)) => join_to(&mut statement, model, table).ok_or_else(|| Refused {
                message: format!("The row policy on {table} cannot be applied: the model joins none of this statement's tables to it."),
            })?,
            (None, ..) => return refused(format!("The row policy on {table} cannot be applied: the statement does not read it.")),
        };
        let column = ColumnRef { qualifier: Some(alias), name: column.to_string() };
        let mut literals: Vec<Literal> = values.iter().map(|v| Literal::Text(v.clone())).collect();
        let predicate = if literals.len() == 1 { Predicate::Eq(column.clone(), literals.remove(0)) } else { Predicate::In(column.clone(), literals) };
        statement.filter.insert(added, predicate);
        added += 1;
        notes.push(format!("added: row-level security ({column} from claim {claim})"));
    }

    // Column policies: what this identity's groups are denied, by the model or by a curated dataset read.
    let mut denied: BTreeMap<&str, ColumnAction> = BTreeMap::new();
    let model_policies = catalog.model().map(|m| m.column_policies.as_slice()).unwrap_or_default();
    let curated_policies = catalog.curated().filter(|c| alias_of(sent, &c.table.name).is_some()).flat_map(|c| c.policies().1);
    for c in model_policies.iter().chain(curated_policies) {
        if c.deny_groups.iter().any(|g| identity.groups.contains(g)) {
            for f in &c.fields {
                denied.entry(f.as_str()).or_insert(c.action);
            }
        }
    }
    // The personal-data gate (spec 118 R26): a curated personal or special field is hidden from every reader its
    // Output does not name. Hiding wins over a policy's mask.
    for c in catalog.curated().filter(|c| alias_of(sent, &c.table.name).is_some()) {
        for f in c.gated(&identity.groups) {
            denied.insert(f, ColumnAction::Hide);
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

    if max_rows > 0 && statement.limit.is_none_or(|n| n > max_rows) {
        statement.limit = Some(max_rows);
        notes.push(format!("added: LIMIT {max_rows} (max_rows_per_query)"));
    }
    Ok(Outcome::Run { statement: Box::new(statement), notes, restricted })
}

/// Both steps: the statement INSIGHT-SERVICE runs for `sent`, or why it is refused.
pub fn run(sent: &Sent, frozen: &sql::Query, catalog: &Catalog, chosen: &[(String, Aggregate)], identity: &Identity, max_rows: u64) -> Result<Outcome, Refused> {
    let checked = check(sent, frozen, catalog, chosen)?;
    secure(sent, &checked, catalog, identity, max_rows)
}

/// Every claim a row policy of the catalog reads: the model's, then the curated datasets'.
pub fn row_claims(catalog: &Catalog) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let model = catalog.model().map(|m| m.row_policies.iter().map(|p| p.claim.as_str()).collect::<Vec<_>>()).unwrap_or_default();
    for c in model.into_iter().chain(catalog.curated().flat_map(|c| c.policies().0.iter().map(|p| p.claim.as_str()))) {
        if !out.iter().any(|o| o == c) {
            out.push(c.to_string());
        }
    }
    out
}

/// The alias the statement reads `table` by.
pub(crate) fn alias_of(s: &Sent, table: &str) -> Option<String> {
    std::iter::once(&s.from)
        .chain(s.joins.iter().map(|j| &j.table))
        .find(|t| t.table.eq_ignore_ascii_case(table))
        .map(|t| t.alias.clone().unwrap_or_else(|| t.table.clone()))
}

/// Adds the shortest chain of the model's joins from a table the statement reads to `target`,
/// as inner joins, and answers the alias `target` is read by.
pub(crate) fn join_to(s: &mut Sent, model: &SemanticModel, target: &str) -> Option<String> {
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

/// `INSIGHT-QUERY` (contract 3, §7.2 as amended by T39b), as the built-in reads the group: each
/// field's width, in order. `cobolt-codegen`'s `INSIGHT-QUERY.cpy` is the same layout; a test
/// holds the two equal.
pub const QUERY_LAYOUT: [(&str, usize); 7] = [
    ("IQ-CONTRACT", 3),
    ("IQ-INSIGHT", 64),
    ("IQ-VERSION", 16),
    ("IQ-PAGE", 64),
    ("IQ-VISUAL", 64),
    ("IQ-FILTERS-LEN", 6),
    ("IQ-FILTERS", 16000),
];

/// The data contract `INSIGHT-QUERY` carries. Contract 2, in which the page sent the statement,
/// is refused (T39b).
pub const QUERY_CONTRACT: u32 = 3;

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
    /// The page, the visual or its query is not in that version, or the visual cannot ask yet (a slot left empty).
    pub const VISUAL: &str = "insight visual unknown";
    /// A filter names a field or a selecting visual the version does not have.
    pub const FILTERS: &str = "insight filters refused";
    /// The version's own query or data sources cannot be read.
    pub const DAMAGED: &str = "insight version unreadable";
    /// The statement built is not the visual's query with allowed predicates, or it would not fit the data contract.
    pub const STATEMENT: &str = "insight statement refused";
    /// The manifest a player fetched is not the version's own (P13): the web folder's copy was changed or replaced.
    pub const MANIFEST: &str = "insight manifest mismatch";
    /// A materialized flow's extract is missing, or was written by another definition of the flow (spec 118 T19).
    pub const EXTRACT: &str = "insight extract not ready";
    /// A refresh asked by a caller that may not ask one, or of a flow that is not materialized (spec 118 T19).
    pub const REFRESH: &str = "insight refresh refused";
    /// A paper report page a program asked INSIGHT-PRINT for was not printed (T83).
    pub const PRINT: &str = "insight report not printed";
    /// A note was not written, resolved or deleted, or the version takes none (M10).
    pub const NOTES: &str = "insight note refused";
    /// The insight is shared with others, and the caller is not one of them (§13).
    pub const SHARING: &str = "insight not shared with the caller";
    /// The version takes no questions in words, or the visual asked for is no plan of it (M10).
    pub const ASK: &str = "insight question refused";
    /// Every note, for a test that holds the log to them.
    pub const ALL: [&str; 13] = [REQUEST, VERSION, VISUAL, FILTERS, DAMAGED, STATEMENT, MANIFEST, EXTRACT, REFRESH, PRINT, NOTES, SHARING, ASK];
    /// Not a refusal: a program printed a paper report page as the caller (T83). It is audited with the code 0.
    pub const PRINTED: &str = "insight report printed";
    /// Not a refusal: a reader's question in words went to a model (M10). It is audited with the code 0.
    pub const ASKED: &str = "insight question asked";
}

/// One `INSIGHT-QUERY` record, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsightQuery {
    pub insight: String,
    /// `draft`, or the version number.
    pub version: String,
    pub page: String,
    pub visual: String,
    /// The slicers and selections that reach the visual, as the page sent them.
    pub filters: FilterValues,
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
        let len = text(field(6));
        let body = field(16000);
        if contract.parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            // Contract 2 carried the statement itself; a page sends none since T39b.
            return refused(format!("IQ-CONTRACT is “{contract}”; this backend reads contract {QUERY_CONTRACT}, in which the page names the visual and sends no statement."));
        }
        let n: usize = if len.is_empty() { 0 } else { len.parse().map_err(|_| Refused { message: format!("IQ-FILTERS-LEN is “{len}”, not a length.") })? };
        if n > body.len() {
            return refused(format!("IQ-FILTERS-LEN is {n}, longer than IQ-FILTERS."));
        }
        let json = std::str::from_utf8(&body[..n]).map_err(|_| Refused { message: "IQ-FILTERS is not UTF-8 text.".into() })?;
        let filters = FilterValues::from_json(json).map_err(|message| Refused { message })?;
        Ok(InsightQuery { insight, version, page, visual, filters })
    }
}

/// What the built-in answers: its status, its message, and the statement to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// [`STATUS_RUN`], [`STATUS_NO_ROWS`] or [`STATUS_REFUSED`].
    pub status: &'static str,
    /// Why it was refused or has no rows; for a statement to run, the notes of the filters that do
    /// not reach the visual and of what was added, separated by `; `. The page shows it, so it
    /// names fields and visuals, never a statement.
    pub message: String,
    /// The statement to run, in canonical SQL (§7.4); empty unless the status is [`STATUS_RUN`].
    /// It stays in the Backend: the generated service keeps it in its own storage, and the answer
    /// to the page does not carry it (T39b).
    pub statement: String,
    /// For a refusal, which step refused it, in the [`refusal`] words the server logs; `None` otherwise.
    pub refused: Option<&'static str>,
    /// What the request named, for the Backend's `audit` record of a refusal (plan §10 C4, T65).
    pub about: About,
}

impl Answer {
    fn refused(r: Refused, note: &'static str, about: About) -> Answer {
        Answer { status: STATUS_REFUSED, message: r.message, statement: String::new(), refused: Some(note), about }
    }
}

/// The names an `INSIGHT-QUERY` record gives: the insight, the version, the page and the visual (plan §10 C4, T65).
///
/// It is read from the record's fixed places, whatever else the record holds, so a request refused because it could
/// not be read is still audited with what it named. Each name is kept only when it is a plain name: at most 64
/// letters, digits, `-`, `_` or `.`. Anything else is `?`, an absent name is empty. A filter value is never kept: the
/// audit names what was asked for, never what the caller sent as data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub insight: String,
    /// `draft`, or the version number, as the page wrote it.
    pub version: String,
    pub page: String,
    pub visual: String,
}

impl About {
    /// The names `record` gives, by [`QUERY_LAYOUT`].
    pub fn from_record(record: &[u8]) -> About {
        let raw = |name: &str| -> String {
            let mut from = 0;
            for (n, width) in QUERY_LAYOUT {
                if n == name {
                    let bytes = &record[from.min(record.len())..(from + width).min(record.len())];
                    return String::from_utf8_lossy(bytes).trim().to_string();
                }
                from += width;
            }
            String::new()
        };
        let field = |name: &str| plain_name(&raw(name));
        // A manifest request (P13) is audited as one, though `@` is no plain name.
        let visual = Some(raw("IQ-VISUAL")).filter(|v| [MANIFEST_VISUAL, REFRESH_VISUAL, VALUES_VISUAL, ROWS_VISUAL, NOTES_VISUAL, ASK_VISUAL, ASKED_VISUAL].contains(&v.as_str())).unwrap_or_else(|| field("IQ-VISUAL"));
        About { insight: field("IQ-INSIGHT"), version: field("IQ-VERSION"), page: field("IQ-PAGE"), visual }
    }
}

/// `name` when it is a plain name; `?` otherwise; empty when empty.
pub(crate) fn plain_name(name: &str) -> String {
    let plain = name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if plain { name.to_string() } else { "?".to_string() }
}

/// An insight's id as a folder name: letters, digits, `-` and `_`, at most 64. Anything else is
/// refused before a path is made of it, so a page cannot name a folder outside `insights/`.
fn safe_id(id: &str) -> Result<&str, Refused> {
    if crate::state::is_insight_id(id) {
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

/// The prep flows of a folder, every `*.cflow` in name order (spec 118 R1); none when there is no such folder.
pub fn flows_in(dir: &std::path::Path) -> Result<Vec<crate::flow::Flow>, Refused> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(Vec::new()) };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cflow")).collect();
    paths.sort();
    paths
        .iter()
        .map(|p| crate::flow::Flow::from_json(&read(p)?).map_err(|e| Refused { message: format!("{}: {e}", p.display()) }))
        .collect()
}

/// The reference tables of a folder (spec 118 T11): every `*.cref` in name order, each with the CSV it names beside
/// it. Each one loaded, or why it cannot be. A table is kept in memory between answers while its two files are the
/// same (their length and time), since an IP table is large.
pub fn tables_in(dir: &std::path::Path) -> Vec<(String, Result<std::sync::Arc<crate::enrich::table::Table>, String>)> {
    use crate::enrich::table::{RefTable, Table};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Stamp = Vec<(u64, Option<std::time::SystemTime>)>;
    type Cache = Mutex<HashMap<std::path::PathBuf, (Stamp, Arc<Table>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let stamp = |p: &std::path::Path| std::fs::metadata(p).map(|m| (m.len(), m.modified().ok())).unwrap_or((0, None));
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cref")).collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let shown = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let loaded = (|| {
                let def = RefTable::from_toml(&read(&p).map_err(|e| e.message)?).map_err(|e| format!("{shown}: {e}"))?;
                let csv = dir.join(&def.file);
                let now: Stamp = vec![stamp(&p), stamp(&csv)];
                let cache = CACHE.get_or_init(Default::default);
                if let Some((was, t)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&p) {
                    if *was == now {
                        return Ok(t.clone());
                    }
                }
                let bytes = std::fs::read(&csv).map_err(|e| format!("{} cannot be read: {e}", csv.display()))?;
                let t = Arc::new(Table::new(def, &bytes)?);
                cache.lock().unwrap_or_else(|e| e.into_inner()).insert(p.clone(), (now, t.clone()));
                Ok(t)
            })();
            (shown, loaded)
        })
        .collect()
}

/// What a version (or the draft) serves: its definition, its model (an insight made before queries), its sources, its
/// flows and the enrichment providers they read.
struct Served {
    insight: crate::model::Insight,
    model: Option<SemanticModel>,
    sources: Vec<crate::model::DataSource>,
    flows: Vec<crate::flow::Flow>,
    providers: crate::enrich::Providers,
    /// The draft's reference tables that cannot be read, said in a refusal of a flow that does not check.
    table_problems: Vec<String>,
}

/// The connectors of a folder (spec 118 T22): every `*.cconn` in name order, each read, or why it cannot be.
pub fn connectors_in(dir: &std::path::Path) -> Vec<(String, Result<crate::enrich::connector::Connector, String>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == crate::enrich::connector::EXTENSION)).collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let shown = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let c = read(&p).map_err(|e| e.message).and_then(|t| crate::enrich::connector::Connector::from_toml(&t).map_err(|e| format!("{shown}: {e}")));
            (shown, c)
        })
        .collect()
}

/// The providers of a folder's reference tables and connectors. A version's file that cannot be read is damage; a
/// draft's is left out, and its problem kept.
fn providers_in(dir: &std::path::Path, version: bool) -> Result<(crate::enrich::Providers, Vec<String>), Refused> {
    let (mut tables, mut problems) = (Vec::new(), Vec::new());
    for (name, t) in tables_in(dir) {
        match t {
            Ok(t) => tables.push(t),
            Err(e) if version => return refused(format!("The version's reference table {name} cannot be read: {e}")),
            Err(e) => problems.push(e),
        }
    }
    let mut connectors = Vec::new();
    for (name, c) in connectors_in(dir) {
        match c {
            Ok(c) => connectors.push(std::sync::Arc::new(c)),
            Err(e) if version => return refused(format!("The version's connector {name} cannot be read: {e}")),
            Err(e) => problems.push(e),
        }
    }
    Ok((crate::enrich::Providers::with(tables, connectors), problems))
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
        // The model, when the insight has one, is a project path under `insights/models/`, and nothing else.
        let model = match insight.model.as_deref() {
            None => None,
            Some(named) => {
                let rel = std::path::Path::new(named);
                let inside = rel.starts_with("insights/models") && rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
                if !inside {
                    return refused(format!("The draft names the model “{named}”, which is not under insights/models/."));
                }
                Some(parse_model(&root.join(rel))?)
            }
        };
        let sources = sources_in(&insights.join("datasources"))?;
        let flows = flows_in(&insights.join("flows"))?;
        let (providers, table_problems) = providers_in(&insights.join("reference"), false)?;
        return Ok(Served { insight, model, sources, flows, providers, table_problems });
    }
    let dir = verified_version(root, id, version_number(version)?)?;
    let insight = parse_insight(&dir.join("insight.cins"))?;
    // A version freezes the model its insight names, and only then (spec 124 R18).
    let model = match insight.model {
        Some(_) => Some(parse_model(&dir.join("model.csem"))?),
        None => None,
    };
    let sources = sources_in(&dir.join("datasources"))?;
    let flows = flows_in(&dir.join("flows"))?;
    let (providers, table_problems) = providers_in(&dir.join("reference"), true)?;
    Ok(Served { insight, model, sources, flows, providers, table_problems })
}

/// The folder of version `number` of `id` under `root`'s `insights/`, once it is known to be served: the deployment
/// serves it (an archived insight nothing), it was published, and its files match its `SHA256SUMS` (A8, A20).
fn verified_version(root: &std::path::Path, id: &str, number: u32) -> Result<std::path::PathBuf, Refused> {
    let folder = root.join("insights").join(safe_id(id)?);
    // A deployment says what it serves (T58, T59): an archived insight nothing, and only the versions it carries. A
    // project folder has no `target.toml`, and serves every version it has.
    let deployed = folder.join(crate::target::TARGET_FILE);
    if deployed.is_file() {
        let target = crate::target::TargetFile::from_toml(&read(&deployed)?).map_err(|e| Refused { message: format!("{id}'s deployment cannot be trusted: {e}") })?;
        if target.archived {
            return refused(format!("{id}: this insight has been archived."));
        }
        if !target.serves(number) {
            return refused(format!("Version {number} of {id} is not deployed here."));
        }
    }
    let dir = folder.join("versions").join(crate::version::folder_name(number));
    // A version never published is said as such, not as a damaged one.
    if !dir.is_dir() {
        return refused(format!("{id} has no version {number}."));
    }
    let info = crate::version::verify(&dir).map_err(|e| Refused { message: format!("Version {number} of {id} is not served: {e}") })?;
    if info.insight != id || info.number != number {
        return refused(format!("{} holds version {} of {}, not version {number} of {id}.", dir.display(), info.number, info.insight));
    }
    Ok(dir)
}

// ── P13: the Backend vouches for a version's manifest ───────────────────────────────────────────────────────────────

/// `IQ-VISUAL` of a manifest request (spec 117 plan P13), with `IQ-PAGE` blank: no visual is named so, as a visual's
/// id has no `@`.
///
/// A browser fetches a version's `manifest.json` from the same web folder as the files it lists, so checking the files
/// against it proves the copy is whole, not that it is the published one. The player sends the manifest's SHA-256 in
/// `IQ-FILTERS` as `{"sha256":"<hex>"}`; the Backend compares it with `bundle/manifest.json` of the version it
/// serves, verified against its `SHA256SUMS`, and answers `00` with `{"columns":["manifest"],"rows":[["<hex>"]]}`, or
/// refuses ([`refusal::MANIFEST`], audited). Only a published version has a manifest.
pub const MANIFEST_VISUAL: &str = "@manifest";

/// The bundle's manifest inside a version folder.
const BUNDLE_MANIFEST: &str = "bundle/manifest.json";

/// `INSIGHT-QUERY` for a manifest request (the player's half of [`MANIFEST_VISUAL`]): contract 3, the insight, the
/// version, no page, and the SHA-256 the player computed.
pub fn manifest_record(insight: &str, version: u32, sha256: &str) -> Vec<u8> {
    let body = serde_json::json!({ "sha256": sha256 }).to_string();
    let mut out = Vec::new();
    let values = [QUERY_CONTRACT.to_string(), insight.to_string(), version.to_string(), String::new(), MANIFEST_VISUAL.to_string(), body.len().to_string(), body];
    for ((_, width), v) in QUERY_LAYOUT.iter().zip(values) {
        let mut b = v.into_bytes();
        b.resize(*width, b' ');
        out.extend(b);
    }
    out
}

/// What a manifest request names: the insight, the version (as the page wrote it) and the SHA-256 sent, when
/// `IQ-VISUAL` is [`MANIFEST_VISUAL`]; `None` for any other request.
fn manifest_asked(record: &[u8]) -> Option<Result<(String, String, String), Refused>> {
    let mut fields = Vec::new();
    let mut from = 0;
    for (_, width) in QUERY_LAYOUT {
        let end = (from + width).min(record.len());
        fields.push(&record[from.min(record.len())..end]);
        from += width;
    }
    let text = |i: usize| String::from_utf8_lossy(fields[i]).trim().to_string();
    if text(4) != MANIFEST_VISUAL {
        return None;
    }
    Some((|| {
        if text(0).parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            return refused(format!("IQ-CONTRACT is “{}”; this backend reads contract {QUERY_CONTRACT}.", text(0)));
        }
        if !text(3).is_empty() {
            return refused("A manifest request names no page.");
        }
        let n: usize = text(5).parse().map_err(|_| Refused { message: format!("IQ-FILTERS-LEN is “{}”, not a length.", text(5)) })?;
        let body = fields[6].get(..n).ok_or_else(|| Refused { message: format!("IQ-FILTERS-LEN is {n}, longer than IQ-FILTERS.") })?;
        let sent: serde_json::Value = serde_json::from_slice(body).map_err(|_| Refused { message: "A manifest request sends {\"sha256\": …}.".into() })?;
        let sha = sent.get("sha256").and_then(serde_json::Value::as_str).unwrap_or_default().to_ascii_lowercase();
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return refused("A manifest request sends the manifest's SHA-256 as 64 hexadecimal digits.");
        }
        Ok((text(1), text(2), sha))
    })())
}

/// The answer to a manifest request ([`MANIFEST_VISUAL`]): the version's own `bundle/manifest.json` hash compared with
/// the one the player sent.
fn manifest_answer(root: &std::path::Path, asked: Result<(String, String, String), Refused>, drafts: Drafts) -> Result<(Answer, Option<String>), Stopped> {
    let (id, version, sent) = asked.map_err(at(refusal::REQUEST))?;
    safe_id(&id).map_err(at(refusal::REQUEST))?;
    if version.eq_ignore_ascii_case("draft") {
        // Said the same way whatever the run: only a published version is shown from a manifest.
        let why = if drafts == Drafts::Served { "a draft has no manifest; a Viewer shows a published version" } else { "this Backend serves published versions only" };
        return Err((refusal::REQUEST, Refused { message: format!("{id} is asked for its draft's manifest: {why}.") }));
    }
    let number = version_number(&version).map_err(at(refusal::REQUEST))?;
    let dir = verified_version(root, &id, number).map_err(at(refusal::VERSION))?;
    // Verified above: the file matches its line in SHA256SUMS.
    let bytes = std::fs::read(dir.join(BUNDLE_MANIFEST)).map_err(|_| (refusal::DAMAGED, Refused { message: format!("Version {number} of {id} has no {BUNDLE_MANIFEST}.") }))?;
    let own = crate::version::sha256_hex(&bytes);
    if own != sent {
        return Err((refusal::MANIFEST, Refused { message: format!("The manifest.json the web server gave for version {number} of {id} is not the published one.") }));
    }
    let table = crate::exec::Table { columns: vec![crate::exec::OutColumn { name: "manifest".into(), numeric: false }], rows: vec![vec![Some(own)]], totals: Vec::new() };
    Ok((Answer { status: STATUS_RUN, message: String::new(), statement: String::new(), refused: None, about: About::default() }, Some(table.to_json())))
}

/// `IQ-VISUAL` of a **values** request (spec 124 R12): the values one of the insight's filters offers, read through one
/// of its queries under the caller's policies. `IQ-FILTERS` is `{"filter":"<id>","query":"<id>"}`: the version's own
/// filter says which field, so a page can list no field its developer did not offer. The answer has each value once, in
/// order, and how many rows have it; with `"slicers"`, the reader's other filters, only the rows those keep. For a range
/// it is the lowest and the highest number, or, with `"bars"`, the rows of each of those bars ([`crate::exec::Bars`]). A field the caller may not see is refused ([`refusal::FILTERS`]).
pub const VALUES_VISUAL: &str = "@values";

/// What a values request names, as `IQ-FILTERS` holds it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValuesOf {
    pub filter: String,
    pub query: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slicers: Vec<crate::cross::SlicerValues>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<crate::exec::Bars>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: Given,
}

impl ValuesOf {
    /// Read `IQ-FILTERS` of a values request: two ids, the other filters and a range's bars, and nothing else.
    pub fn from_json(text: &str) -> Result<ValuesOf, String> {
        let v: ValuesOf = serde_json::from_str(text).map_err(|e| format!("A values request sends {{\"filter\": …, \"query\": …}}: {e}"))?;
        if v.bars.as_ref().is_some_and(|b| !b.whole()) {
            return Err("The bars of a range go from a number to a higher one, a hundred of them at most.".into());
        }
        let slicers = FilterValues { slicers: v.slicers, ..FilterValues::default() }.whole()?.slicers;
        Ok(ValuesOf { slicers, ..v })
    }
}

/// `IQ-VISUAL` of a **rows** request (spec 117 T76): the rows the paper page `IQ-PAGE` prints, under the caller's
/// policies. `IQ-FILTERS` is a [`RowsOf`]. A report whose rows do not fit one answer is sent in parts, each from the
/// row after the last one received; every part says how many rows there are and carries the digest of them all, so a
/// page never joins parts of two different answers, nor prints a report that lacks rows ([`crate::exec::PageRows`]).
pub const ROWS_VISUAL: &str = "@rows";

/// What a rows request names, as `IQ-FILTERS` holds it: the page's slicers, and the rows the page has already.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowsOf {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slicers: Vec<crate::cross::SlicerValues>,
    #[serde(default)]
    pub from: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: Given,
}

impl RowsOf {
    pub fn from_json(text: &str) -> Result<RowsOf, String> {
        if text.trim().is_empty() {
            return Ok(RowsOf::default());
        }
        let r: RowsOf = serde_json::from_str(text).map_err(|e| format!("A rows request sends {{\"slicers\": …, \"from\": …}}: {e}"))?;
        let slicers = FilterValues { slicers: r.slicers, ..FilterValues::default() }.whole()?.slicers;
        Ok(RowsOf { slicers, ..r })
    }
}

/// What a request asks: a visual's data, a paper page's rows, or the values a filter offers.
struct Asked {
    insight: String,
    version: String,
    what: What,
}

enum What {
    Visual { page: String, visual: String, filters: FilterValues },
    Rows { page: String, of: RowsOf },
    Values(ValuesOf),
    /// The visual a model chose for a question (M10).
    Planned { page: String, visual: Box<crate::model::Visual>, plan: AskedPlan, filters: FilterValues },
}

impl What {
    /// What the page's address gave the insight's parameters.
    fn params(&self) -> &Given {
        match self {
            What::Visual { filters, .. } | What::Planned { filters, .. } => &filters.params,
            What::Rows { of, .. } => &of.params,
            What::Values(v) => &v.params,
        }
    }
}

/// `flows` with what the parameters of `insight` hold: what a request `given`, typed again here, else their defaults. No
/// page sends what the insight does not declare, or what does not fit.
fn with_parameters(insight: &crate::model::Insight, flows: Vec<crate::flow::Flow>, given: &Given) -> Result<Vec<crate::flow::Flow>, Refused> {
    if let Some(name) = given.keys().find(|n| !insight.parameters.iter().any(|p| p.name == **n)) {
        return refused(format!("{} has no parameter {}.", insight.id, plain_name(name)));
    }
    let (read, problems) = crate::parameters::read(&insight.parameters, given);
    if let Some(message) = problems.into_iter().next() {
        return Err(Refused { message });
    }
    let held = crate::parameters::all_held(&insight.parameters, &read);
    flows.into_iter().map(|f| f.given(&held)).collect::<Result<_, _>>().map_err(|message| Refused { message })
}

impl Asked {
    fn from_record(record: &[u8]) -> Result<Asked, Refused> {
        let raw = |k: usize| -> String {
            let from: usize = QUERY_LAYOUT[..k].iter().map(|(_, w)| w).sum();
            String::from_utf8_lossy(&record[from.min(record.len())..(from + QUERY_LAYOUT[k].1).min(record.len())]).trim().to_string()
        };
        let visual = raw(4);
        if ![VALUES_VISUAL, ROWS_VISUAL, ASKED_VISUAL].contains(&visual.as_str()) {
            let q = InsightQuery::from_record(record)?;
            return Ok(Asked { insight: q.insight, version: q.version, what: What::Visual { page: q.page, visual: q.visual, filters: q.filters } });
        }
        if raw(0).parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            return refused(format!("IQ-CONTRACT is “{}”; this backend reads contract {QUERY_CONTRACT}.", raw(0)));
        }
        let body = raw(6);
        let n: usize = raw(5).parse().map_err(|_| Refused { message: format!("IQ-FILTERS-LEN is “{}”, not a length.", raw(5)) })?;
        if n != body.len() {
            return refused(format!("IQ-FILTERS-LEN is {n}; IQ-FILTERS holds {} bytes.", body.len()));
        }
        let malformed = |message| Refused { message };
        let what = if visual == ROWS_VISUAL {
            What::Rows { page: raw(3), of: RowsOf::from_json(&body).map_err(malformed)? }
        } else if visual == ASKED_VISUAL {
            let of = AskedOf::from_json(&body).map_err(malformed)?;
            What::Planned { page: raw(3), visual: Box::new(of.plan.visual()), filters: of.all_filters(), plan: of.plan }
        } else {
            What::Values(ValuesOf::from_json(&body).map_err(malformed)?)
        };
        Ok(Asked { insight: raw(1), version: raw(2), what })
    }
}

/// The statement of a values request: the filter's field, each value once and in order with its rows, among those the
/// other filters keep; or for a range its lowest and highest, over the query as it is.
fn values_statement(insight: &crate::model::Insight, asked: &ValuesOf, frozen: &sql::Query, catalog: &Catalog) -> Result<Sent, Stopped> {
    let no = |message: String| (refusal::FILTERS, Refused { message });
    let filter = insight.filters.iter().find(|f| f.id == asked.filter).ok_or_else(|| no(format!("{} has no filter “{}”.", insight.id, plain_name(&asked.filter))))?;
    if filter.kind == crate::model::FilterKind::Period {
        return Err(no(format!("The filter {} is a {}, which lists no values.", filter.label, filter.kind.name())));
    }
    let fields = resolve(frozen, catalog).map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;
    let f = fields.iter().find(|f| f.name == filter.field).ok_or_else(|| no(format!("The query has no field {}, which the filter {} is on.", filter.field, filter.label)))?;
    let range = filter.kind == crate::model::FilterKind::Range;
    if range && asked.bars.is_none() {
        return Ok(crate::cross::extent(f, frozen));
    }
    if !range && asked.bars.is_some() {
        return Err(no(format!("The filter {} is a list, which has no bars.", filter.label)));
    }
    let of = fields_by_query(insight, &asked.query, frozen, catalog);
    let slicers = slicers_of(insight, &of, &asked.slicers)?;
    if slicers.iter().any(|s| s.field == filter.field) {
        return Err(no(format!("The rows of each {} are counted under the other filters, not under its own.", filter.label)));
    }
    Ok(crate::cross::counted(f, frozen, &fields, &slicers))
}

/// `IQ-VISUAL` of a **refresh** request (spec 118 R14, T19): run the materialized flow `IQ-FILTERS` names
/// (`{"flow":"<name>"}`), as version `IQ-VERSION` of the insight `IQ-INSIGHT` defines it, over its sources with no
/// filter and no policy, and write its extract ([`crate::extract`]). Its rows never reach the caller: the answer is one
/// row of the flow, the rows written and when. Asked by the Backend's scheduler and by `insight refresh`, never by a
/// page ([`Refreshes`]).
pub const REFRESH_VISUAL: &str = "@refresh";

/// `INSIGHT-QUERY` for a refresh request, as the record the built-in reads.
pub fn refresh_record(insight: &str, version: &str, flow: &str) -> Vec<u8> {
    let body = serde_json::json!({ "flow": flow }).to_string();
    let mut out = Vec::new();
    let values = [QUERY_CONTRACT.to_string(), insight.to_string(), version.to_string(), String::new(), REFRESH_VISUAL.to_string(), body.len().to_string(), body];
    for ((_, width), v) in QUERY_LAYOUT.iter().zip(values) {
        let mut b = v.into_bytes();
        b.resize(*width, b' ');
        out.extend(b);
    }
    out
}

/// [`refresh_record`] as the group a call to `INSIGHT-SERVICE` passes (the server's scheduler builds it so).
pub fn refresh_query(insight: &str, version: &str, flow: &str) -> serde_json::Value {
    let body = serde_json::json!({ "flow": flow }).to_string();
    serde_json::json!({
        "IQ-CONTRACT": QUERY_CONTRACT,
        "IQ-INSIGHT": insight,
        "IQ-VERSION": version,
        "IQ-PAGE": "",
        "IQ-VISUAL": REFRESH_VISUAL,
        "IQ-FILTERS-LEN": body.len(),
        "IQ-FILTERS": body,
    })
}

/// What a refresh request names: the insight, the version and the flow, when `IQ-VISUAL` is [`REFRESH_VISUAL`].
fn refresh_asked(record: &[u8]) -> Option<Result<(String, String, String), Refused>> {
    let mut fields = Vec::new();
    let mut from = 0;
    for (_, width) in QUERY_LAYOUT {
        let end = (from + width).min(record.len());
        fields.push(&record[from.min(record.len())..end]);
        from += width;
    }
    let text = |i: usize| String::from_utf8_lossy(fields[i]).trim().to_string();
    if text(4) != REFRESH_VISUAL {
        return None;
    }
    Some((|| {
        if text(0).parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            return refused(format!("IQ-CONTRACT is “{}”; this backend reads contract {QUERY_CONTRACT}.", text(0)));
        }
        if !text(3).is_empty() {
            return refused("A refresh request names no page.");
        }
        let n: usize = text(5).parse().map_err(|_| Refused { message: format!("IQ-FILTERS-LEN is “{}”, not a length.", text(5)) })?;
        let body = fields[6].get(..n).ok_or_else(|| Refused { message: format!("IQ-FILTERS-LEN is {n}, longer than IQ-FILTERS.") })?;
        let sent: serde_json::Value = serde_json::from_slice(body).map_err(|_| Refused { message: "A refresh request sends {\"flow\": …}.".into() })?;
        let flow = sent.get("flow").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
        if !crate::model::is_logical_name(&flow) {
            return refused("A refresh request names the query by its name: lower-case letters, digits and _.");
        }
        Ok((text(1), text(2), flow))
    })())
}

/// The run of a refresh request ([`REFRESH_VISUAL`]): the flow as the version defines it, materialized, its Source
/// steps asked whole.
fn refresh_run(root: &std::path::Path, asked: Result<(String, String, String), Refused>, drafts: Drafts, may: bool) -> Result<crate::exec::Run, Stopped> {
    let (id, version, flow) = asked.map_err(at(refusal::REQUEST))?;
    if !may {
        return Err((refusal::REFRESH, Refused { message: "A refresh is asked by the Backend's scheduler or by `insight refresh`, not by a page.".into() }));
    }
    safe_id(&id).map_err(at(refusal::REQUEST))?;
    if version.eq_ignore_ascii_case("draft") {
        if drafts == Drafts::Refused {
            return Err((refusal::VERSION, Refused { message: format!("{id} is asked for its draft; this Backend serves published versions only.") }));
        }
    } else {
        version_number(&version).map_err(at(refusal::REQUEST))?;
    }
    let served = load(root, &id, &version).map_err(at(refusal::VERSION))?;
    let (curated, broken) = crate::flow::Curated::all(served.flows, &served.sources, &served.providers);
    if let Some((_, problems)) = broken.iter().find(|(n, _)| *n == flow) {
        let why = problems.first().map(|p| p.to_string()).unwrap_or_default();
        return Err((refusal::DAMAGED, Refused { message: format!("The query {flow} does not check: {why}") }));
    }
    let c = curated.iter().find(|c| c.table.name == flow).ok_or_else(|| (refusal::REFRESH, Refused { message: format!("Version {version} of {id} has no query {flow}.") }))?;
    if !c.materialized() {
        return Err((refusal::REFRESH, Refused { message: format!("The query {flow} is live: it is computed each time it is read and has no extract to refresh.") }));
    }
    crate::exec::Run::refresh(c, &served.sources, root, &crate::state::now_utc(), crate::formula::EvalContext::now()).map_err(at(refusal::STATEMENT))
}

/// One refresh the scheduler should ask: the materialized flow `flow` as version `version` of `insight` defines it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshJob {
    pub insight: String,
    pub version: String,
    pub flow: String,
}

/// The materialized flows of what this Backend serves under `root`, each once, as the definition the scheduler
/// refreshes: a development run's drafts first, then each insight's live version, newest first. With `due_only`,
/// only those whose extract is due at `now` (seconds since 1970, [`crate::extract::due`]): never written, of another
/// definition, or older than their schedule. A flow with no schedule is refreshed on command only.
///
/// Two served definitions of one flow share its extract; the first listed is the one refreshed, and a query of the
/// other is refused ([`refusal::EXTRACT`]) until it is published again with the same flow.
pub fn refresh_jobs(root: &std::path::Path, drafts: Drafts, now: i64, due_only: bool) -> Vec<RefreshJob> {
    refresh_plan(root, drafts, now, due_only).0
}

/// [`refresh_jobs`], and why a served insight's flows could not be read or a materialized flow does not check: what
/// `insight refresh` says when it finds nothing to refresh.
pub fn refresh_plan(root: &std::path::Path, drafts: Drafts, now: i64, due_only: bool) -> (Vec<RefreshJob>, Vec<String>) {
    let mut problems = Vec::new();
    let mut served: Vec<(String, String)> = Vec::new();
    if drafts == Drafts::Served {
        if let Ok(entries) = std::fs::read_dir(root.join("insights")) {
            let mut ids: Vec<String> = entries.flatten().filter(|e| e.path().join("insight.cins").is_file()).filter_map(|e| e.file_name().to_str().map(String::from)).collect();
            ids.sort();
            served.extend(ids.into_iter().map(|id| (id, "draft".to_string())));
        }
    }
    let mut live: Vec<(u32, String)> = crate::operate::list(root)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|d| d.target.ok().and_then(|t| if t.archived { None } else { t.live }).map(|n| (n, d.id)))
        .collect();
    live.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    served.extend(live.into_iter().map(|(n, id)| (id, n.to_string())));

    let mut seen = std::collections::BTreeSet::new();
    let mut jobs = Vec::new();
    for (id, version) in served {
        let s = match load(root, &id, &version) {
            Ok(s) => s,
            Err(e) => {
                problems.push(format!("{id} ({version}): {}", e.message));
                continue;
            }
        };
        let materialized: Vec<String> = s.flows.iter().filter(|f| f.refresh.mode == crate::flow::RefreshMode::Materialized).map(|f| f.name.clone()).collect();
        let (curated, broken) = crate::flow::Curated::all(s.flows, &s.sources, &s.providers);
        for (name, p) in broken.iter().filter(|(n, _)| materialized.contains(n)) {
            problems.push(format!("{id} ({version}): the query {name} does not check: {}", p.first().map(|p| p.to_string()).unwrap_or_default()));
        }
        for c in curated.iter().filter(|c| c.materialized()) {
            if !seen.insert(c.table.name.clone()) {
                continue;
            }
            if due_only && (c.flow.refresh.every_minutes.is_none() || !crate::extract::due(root, c, now)) {
                continue;
            }
            jobs.push(RefreshJob { insight: id.clone(), version: version.clone(), flow: c.table.name.clone() });
        }
    }
    (jobs, problems)
}

/// The materialized flows a Backend built from the project folder `root` may serve, each once by name, as the data
/// sources of their extracts ([`crate::extract::data_source`]): the project's own flows (`insights/flows/`) first,
/// then each insight's versions, newest first, for a flow no longer in the project. A flow that does not check is left
/// out: a query of it is refused with its problem. The code generator writes `DS-X-<FLOW>` for each (spec 118 T19).
pub fn materialized_sources(root: &std::path::Path) -> Vec<crate::model::DataSource> {
    let insights = root.join("insights");
    let mut folders = vec![(insights.join("flows"), insights.join("datasources"), insights.join("reference"), false)];
    let mut ids: Vec<std::path::PathBuf> = std::fs::read_dir(&insights).map(|e| e.flatten().map(|e| e.path()).filter(|p| p.join("versions").is_dir()).collect()).unwrap_or_default();
    ids.sort();
    for id in ids {
        let mut versions: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(id.join("versions"))
            .map(|e| e.flatten().filter_map(|e| Some((e.file_name().to_str()?.trim_start_matches('v').parse::<u32>().ok()?, e.path()))).collect())
            .unwrap_or_default();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        folders.extend(versions.into_iter().map(|(_, d)| (d.join("flows"), d.join("datasources"), d.join("reference"), true)));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (flows, sources, reference, version) in folders {
        let Ok(flows) = flows_in(&flows) else { continue };
        if !flows.iter().any(|f| f.refresh.mode == crate::flow::RefreshMode::Materialized) {
            continue;
        }
        let (Ok(sources), Ok((providers, _))) = (sources_in(&sources), providers_in(&reference, version)) else { continue };
        let (curated, _) = crate::flow::Curated::all(flows, &sources, &providers);
        for c in curated.iter().filter(|c| c.materialized()) {
            if seen.insert(c.table.name.clone()) {
                out.push(crate::extract::data_source(c));
            }
        }
    }
    out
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
/// - `drafts` says whether this Backend serves an insight's draft: a development run's only ([`Drafts`]).
///
/// The statement is built from the visual's frozen query in that version and the filters the page
/// sent ([`statement_for`]), checked against that query and given the caller's policies ([`run`]).
pub fn answer(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64, drafts: Drafts) -> Answer {
    answer_planned(root, record, claim, roles, groups_claims, max_rows, drafts).0
}

/// Whether a Backend serves an insight's **draft** (`IQ-VERSION` `draft`), or published versions only (spec 117 §8.3,
/// plan §10 C3, T58).
///
/// Production serves a version, never the draft: a release Backend refuses it with status 90 and the refusal is
/// audited, whatever files it finds beside it. Only a development run (`rcrun backend run`, the IDE's Start and its
/// relay for the Studio) serves the draft. There is no default: every caller says which it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drafts {
    /// A development run: the draft is served with the project's model and sources.
    Served,
    /// A release run: only published versions are served.
    Refused,
}

/// [`answer`], and for a statement to run, how the runner runs it ([`crate::exec::plan`]): what
/// each data program is asked for and how their rows are combined (T16). A statement whose plan
/// would not fit `INSIGHT-REQUEST` is refused here, before any data program runs.
pub fn answer_planned(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64, drafts: Drafts) -> (Answer, Option<crate::exec::Plan>) {
    let about = About::from_record(record);
    match answer_inner(root, record, claim, roles, groups_claims, max_rows, drafts) {
        Ok((a, plan)) => (Answer { about, ..a }, plan),
        Err((note, r)) => (Answer::refused(r, note, about), None),
    }
}

/// [`answer_planned`] as the runner keeps it for the rest of the call: the [`crate::exec::Run`] that
/// `INSIGHT-NEXT-REQUEST`, `INSIGHT-ROW` and `INSIGHT-ANSWER` drive. A manifest request ([`MANIFEST_VISUAL`]) asks no
/// data program, and its run answers what the Backend vouched for.
pub fn answer_run(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64, drafts: Drafts) -> (Answer, Option<crate::exec::Run>) {
    answer_run_with(root, record, claim, roles, groups_claims, max_rows, drafts, Refreshes::Refused)
}

/// Whether this call may ask a materialized flow's refresh ([`REFRESH_VISUAL`], spec 118 T19). A browser's call may
/// not: only the Backend's own scheduler and the operator's `insight refresh` ask one, and any call of a development
/// run (whose Backend serves the developer alone). There is no default: every caller says which it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refreshes {
    /// The Backend's own call: the scheduler's, or the operator's command.
    Allowed,
    /// A page's call.
    Refused,
}

/// [`answer_run`], for a caller that says whether it may ask a refresh ([`Refreshes`]); a development run's
/// (`drafts` served) may, whatever it says.
#[allow(clippy::too_many_arguments)]
pub fn answer_run_with(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64, drafts: Drafts, refreshes: Refreshes) -> (Answer, Option<crate::exec::Run>) {
    let about = About::from_record(record);
    if let Some(asked) = refresh_asked(record) {
        let may = refreshes == Refreshes::Allowed || drafts == Drafts::Served;
        return match refresh_run(root, asked, drafts, may) {
            Ok(run) => (Answer { status: STATUS_RUN, message: String::new(), statement: String::new(), refused: None, about }, Some(run)),
            Err((note, r)) => (Answer::refused(r, note, about), None),
        };
    }
    if let Some(asked) = manifest_asked(record) {
        let shared = asked.as_ref().ok().map_or(Ok(()), |(id, ..)| shared_with(root, id, claim, roles, groups_claims, drafts));
        return match shared.and_then(|()| manifest_answer(root, asked, drafts)) {
            Ok((a, json)) => (Answer { about, ..a }, json.map(crate::exec::Run::answered)),
            Err((note, r)) => (Answer::refused(r, note, about), None),
        };
    }
    if let Some(asked) = notes_asked(record) {
        return match notes_answer(root, asked, claim, roles, groups_claims, drafts) {
            Ok(run) => (Answer { status: STATUS_RUN, message: String::new(), statement: String::new(), refused: None, about }, Some(run)),
            Err((note, r)) => (Answer::refused(r, note, about), None),
        };
    }
    if let Some(asked) = question_asked(record) {
        return match question_answer(root, asked, claim, roles, groups_claims, drafts) {
            Ok(run) => (Answer { status: STATUS_RUN, message: String::new(), statement: String::new(), refused: Some(refusal::ASKED), about }, Some(run)),
            Err((note, r)) => (Answer::refused(r, note, about), None),
        };
    }
    let (a, plan) = answer_planned(root, record, claim, roles, groups_claims, max_rows, drafts);
    (a, plan.map(crate::exec::Run::new))
}

/// The insight, the version and the body of a request for one of `visuals`, with which of them it is; `None` for any other.
fn body_asked(record: &[u8], visuals: &[&'static str]) -> Option<(&'static str, Result<(String, String, String), Refused>)> {
    let raw = |k: usize| -> String {
        let from: usize = QUERY_LAYOUT[..k].iter().map(|(_, w)| w).sum();
        String::from_utf8_lossy(&record[from.min(record.len())..(from + QUERY_LAYOUT[k].1).min(record.len())]).trim().to_string()
    };
    let visual = visuals.iter().copied().find(|v| *v == raw(4))?;
    let read = || {
        if raw(0).parse::<u32>().ok() != Some(QUERY_CONTRACT) {
            return refused(format!("IQ-CONTRACT is “{}”; this backend reads contract {QUERY_CONTRACT}.", raw(0)));
        }
        let body = raw(6);
        if raw(5).parse::<usize>().ok() != Some(body.len()) {
            return refused(format!("IQ-FILTERS-LEN is “{}”; IQ-FILTERS holds {} bytes.", plain_name(&raw(5)), body.len()));
        }
        Ok((raw(1), raw(2), body))
    };
    Some((visual, read()))
}

/// What a notes request ([`NOTES_VISUAL`]) names: the insight, the version and what it asks; `None` for any other.
fn notes_asked(record: &[u8]) -> Option<Result<(String, String, NotesAsk), Refused>> {
    let (_, read) = body_asked(record, &[NOTES_VISUAL])?;
    Some(read.and_then(|(id, version, body)| Ok((id, version, NotesAsk::from_json(&body).map_err(|message| Refused { message })?))))
}

/// What a question ([`ASK_VISUAL`]) names: the insight, the version and the question; `None` for any other request.
fn question_asked(record: &[u8]) -> Option<Result<(String, String, Question), Refused>> {
    let (_, read) = body_asked(record, &[ASK_VISUAL])?;
    Some(read.and_then(|(id, version, body)| Ok((id, version, Question::from_json(&body).map_err(|message| Refused { message })?))))
}

/// The run that asks the Backend's model about [`question_asked`], told of the fields this reader's policies show them.
fn question_answer(root: &std::path::Path, asked: Result<(String, String, Question), Refused>, claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, drafts: Drafts) -> Result<crate::exec::Run, Stopped> {
    let (id, version, question) = asked.map_err(at(refusal::REQUEST))?;
    let served = served_to(root, &id, &version, claim, roles, groups_claims, drafts)?;
    let no = |message: String| (refusal::ASK, Refused { message });
    if !served.insight.ask {
        return Err(no(format!("{} takes no questions.", served.insight.name)));
    }
    let (curated, _) = crate::flow::Curated::all(served.flows, &served.sources, &served.providers);
    let today = crate::formula::EvalContext::now();
    let catalog = Catalog::new(&served.sources, served.model.as_ref()).and_then(|c| c.with_curated(&curated, today)).map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;
    let identity = identity_of(&catalog, claim, roles, groups_claims);
    let mut fields: BTreeMap<String, Vec<QueryField>> = BTreeMap::new();
    for q in &served.insight.queries {
        let Ok(frozen) = q.parsed() else { continue };
        let Ok(own) = resolve(&frozen, &catalog) else { continue };
        let shown: Vec<QueryField> = own.iter().filter(|f| sees_field(f, &frozen, &catalog, &identity) == Sees::Values).cloned().collect();
        if !shown.is_empty() {
            fields.insert(q.id.clone(), shown);
        }
    }
    if fields.is_empty() {
        return Err(no("Your access shows none of this insight's data.".into()));
    }
    Ok(crate::exec::Run::asking(Asking::new(&served.insight, fields, &crate::state::now_utc()[..10], &question)))
}

/// What `version` of `id` serves to this caller: its version is one, this Backend serves it, and it is shared with them.
fn served_to(root: &std::path::Path, id: &str, version: &str, claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, drafts: Drafts) -> Result<Served, Stopped> {
    safe_id(id).map_err(at(refusal::REQUEST))?;
    if !version.eq_ignore_ascii_case("draft") {
        version_number(version).map_err(at(refusal::REQUEST))?;
    } else if drafts == Drafts::Refused {
        return Err((refusal::VERSION, Refused { message: format!("{id} is asked for its draft; this Backend serves published versions only.") }));
    }
    shared_with(root, id, claim, roles, groups_claims, drafts)?;
    load(root, id, version).map_err(at(refusal::VERSION))
}

/// The answer to a notes request: what it asks is done, then the insight's notes as the caller may read them.
fn notes_answer(root: &std::path::Path, asked: Result<(String, String, NotesAsk), Refused>, claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, drafts: Drafts) -> Result<crate::exec::Run, Stopped> {
    let (id, version, ask) = asked.map_err(at(refusal::REQUEST))?;
    let served = served_to(root, &id, &version, claim, roles, groups_claims, drafts)?;
    let no = |message: String| (refusal::NOTES, Refused { message });
    if !served.insight.notes {
        return Err(no(format!("{} takes no notes.", served.insight.name)));
    }
    let (curated, _) = crate::flow::Curated::all(served.flows, &served.sources, &served.providers);
    let catalog = Catalog::new(&served.sources, served.model.as_ref())
        .and_then(|c| c.with_curated(&curated, crate::formula::EvalContext::now()))
        .map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;
    let identity = identity_of(&catalog, claim, roles, groups_claims);
    // A development run without sign-in is the developer's own.
    let who = Person::from_claims(claim).or_else(|| (drafts == Drafts::Served).then(|| Person { id: "developer".into(), name: "Developer".into(), handles: vec!["developer".into()] }));
    let mut seen = std::collections::BTreeMap::new();
    let mut may_see = |page: &str, visual: &str, field: &str| -> Sees { *seen.entry((page.to_string(), visual.to_string(), field.to_string())).or_insert_with(|| sees(&served.insight, &catalog, &identity, page, visual, field)) };
    let file = crate::notes::file_of(root, &id, drafts == Drafts::Served);
    let mut notes = if ask == (NotesAsk::List {}) {
        crate::notes::read(&file).map_err(no)?
    } else {
        let Some(who) = &who else { return Err(no("Sign in to write a note.".into())) };
        if let NotesAsk::Add { page, visual, point, .. } = &ask {
            let on = served.insight.pages.iter().find(|p| p.id == *page);
            let there = page.is_empty() || on.is_some_and(|p| visual.is_empty() || p.visuals.iter().any(|v| v.id == *visual));
            let shown = point.as_ref().is_none_or(|p| may_see(page, visual, &p.field) == Sees::Values);
            if !there || !shown {
                return Err(no(format!("{} does not show what the note is about.", served.insight.name)));
            }
        }
        crate::notes::update(&file, |n| {
            // One they may not read is not there for them.
            let about = ask.target().and_then(|id| n.notes.iter().find(|x| x.id == id));
            if about.and_then(|x| Some((x, x.point.as_ref()?))).is_some_and(|(x, p)| may_see(&x.page, &x.visual, &p.field) == Sees::Nothing) {
                return Err("That note is no longer there.".into());
            }
            let changed = n.apply(&ask, who, &version, &crate::state::now_utc())?;
            Ok((changed, n.clone()))
        })
        .map_err(no)?
    };
    // A note pinned to a value of a field this reader's policies hide is not theirs to read, nor are its answers. One
    // whose visual is no longer in the version keeps its place without the value, which no policy can be asked about.
    notes.notes.retain_mut(|n| match &n.point {
        None => true,
        Some(p) => match may_see(&n.page, &n.visual, &p.field) {
            Sees::Values => true,
            Sees::Nothing => false,
            Sees::Unknown => {
                n.point = None;
                true
            }
        },
    });
    let (table, cut) = notes.table(&who.unwrap_or_default());
    Ok(crate::exec::Run::answered_cut(table.to_json(), cut))
}

/// Whether a reader may see the values of a visual's field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sees {
    Values,
    Nothing,
    /// The version has no such field to ask the policies about.
    Unknown,
}

/// What `identity` sees of `field` in `visual` of `page`: the same check a list of its values goes through.
fn sees(insight: &crate::model::Insight, catalog: &Catalog, identity: &Identity, page: &str, visual: &str, field: &str) -> Sees {
    let asked = || {
        let v = insight.pages.iter().find(|p| p.id == page)?.visuals.iter().find(|v| v.id == visual)?;
        let frozen = insight.queries.iter().find(|q| q.id == v.query)?.parsed().ok()?;
        let fields = resolve(&frozen, catalog).ok()?;
        Some(sees_field(fields.iter().find(|f| f.name == field)?, &frozen, catalog, identity))
    };
    asked().unwrap_or(Sees::Unknown)
}

/// What `identity` sees of the field `f` of the query `frozen`.
fn sees_field(f: &QueryField, frozen: &sql::Query, catalog: &Catalog, identity: &Identity) -> Sees {
    match run(&crate::cross::distinct(f, frozen), frozen, catalog, &[], identity, 0) {
        Ok(Outcome::Run { restricted, .. }) if restricted.is_empty() => Sees::Values,
        _ => Sees::Nothing,
    }
}

/// The document of `id` as this Backend serves it under `root`, for a batch run to print its pages (spec 117
/// T82), and the version it is: `version` is a number, `draft` (a development run's only), or `live`, the version the
/// deployment serves, or in a project the one live on Development. The rows are asked of INSIGHT-SERVICE as any page
/// asks them, so nothing here applies a policy.
pub fn printable(root: &std::path::Path, id: &str, version: &str, drafts: Drafts) -> Result<(crate::player::PlayerDoc, String), Refused> {
    let version = match version {
        v if v.eq_ignore_ascii_case("draft") => {
            if drafts == Drafts::Refused {
                return refused(format!("{id} is asked for its draft; this Backend serves published versions only."));
            }
            "draft".to_string()
        }
        v if v.eq_ignore_ascii_case("live") => live_version(root, id)?.to_string(),
        v => version_number(v)?.to_string(),
    };
    let served = load(root, id, &version)?;
    let (curated, _) = crate::flow::Curated::all(served.flows, &served.sources, &served.providers);
    let catalog = Catalog::new(&served.sources, served.model.as_ref())
        .and_then(|c| c.with_curated(&curated, crate::formula::EvalContext::now()))
        .map_err(|e| Refused { message: e.message })?;
    // A draft's query that does not check has no fields; one the page reads is refused by the service, with its problem.
    let fields = served.insight.queries.iter().filter_map(|q| Some((q.id.clone(), query_fields(q, &catalog).ok()?))).collect();
    Ok((crate::player::PlayerDoc::new(&served.insight, &fields), version))
}

/// The version of `id` that is live under `root`: what its deployment serves, or in a project folder what Development does.
fn live_version(root: &std::path::Path, id: &str) -> Result<u32, Refused> {
    let folder = root.join("insights").join(safe_id(id)?);
    let deployed = folder.join(crate::target::TARGET_FILE);
    let live = if deployed.is_file() {
        let t = crate::target::TargetFile::from_toml(&read(&deployed)?).map_err(|e| Refused { message: format!("{id}'s deployment cannot be trusted: {e}") })?;
        if t.archived {
            return refused(format!("{id}: this insight has been archived."));
        }
        t.live
    } else if folder.join("insight.cins").is_file() {
        match std::fs::read_to_string(folder.join("state.toml")) {
            Ok(text) => crate::state::StateFile::from_toml(&text).map_err(|e| Refused { message: format!("{id}'s state.toml: {e}") })?.file.live.get(crate::state::DEVELOPMENT).copied(),
            Err(_) => None,
        }
    } else {
        return refused(format!("There is no insight {id} here."));
    };
    live.ok_or_else(|| Refused { message: format!("{id} has no live version. Publish it, or name a version.") })
}

/// A refusal and the step that refused it ([`refusal`]).
type Stopped = (&'static str, Refused);

fn at(note: &'static str) -> impl Fn(Refused) -> Stopped {
    move |r| (note, r)
}

fn answer_inner(root: &std::path::Path, record: &[u8], claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, max_rows: u64, drafts: Drafts) -> Result<(Answer, Option<crate::exec::Plan>), Stopped> {
    let q = Asked::from_record(record).map_err(at(refusal::REQUEST))?;
    // An id that is no folder name, or a version that is neither `draft` nor a number, is a request no page makes;
    // `load` checks both again before it makes a path.
    safe_id(&q.insight).map_err(at(refusal::REQUEST))?;
    if !q.version.eq_ignore_ascii_case("draft") {
        version_number(&q.version).map_err(at(refusal::REQUEST))?;
    } else if drafts == Drafts::Refused {
        // Before any file is read: a release Backend does not look for a draft, so none it finds beside it is served.
        return Err((refusal::VERSION, Refused { message: format!("{} is asked for its draft; this Backend serves published versions only.", q.insight) }));
    }
    shared_with(root, &q.insight, claim, roles, groups_claims, drafts)?;
    let served = load(root, &q.insight, &q.version).map_err(at(refusal::VERSION))?;
    let visual_unknown = |message: String| (refusal::VISUAL, Refused { message });
    // The visual asked for and its page (none for a filter's values), and the query to read.
    let page_named = |p: &str| served.insight.pages.iter().find(|x| x.id == p).ok_or_else(|| visual_unknown(format!("{} has no page “{p}”.", q.insight)));
    let below;
    let (shown, query_id) = match &q.what {
        What::Rows { page: p, .. } => match page_named(p)?.paper.as_ref().map(|p| &p.rows) {
            Some(crate::model::RowSource::Query(id)) => (None, id.as_str()),
            Some(crate::model::RowSource::Inline(_)) => return Err(visual_unknown(format!("The rows of the page “{p}” are in the insight itself."))),
            None => return Err(visual_unknown(format!("The page “{p}” is not a paper report page."))),
        },
        What::Visual { page: p, visual: v, filters } => {
            let page = page_named(p)?;
            let mut visual = page.visuals.iter().find(|x| x.id == *v).ok_or_else(|| visual_unknown(format!("Page “{p}” has no visual “{v}”.")))?;
            // Its reader went down: the level the version itself has below the values picked.
            if !filters.path.is_empty() {
                let mut there = visual.clone();
                there.go(filters.path.clone()).map_err(|message| (refusal::FILTERS, Refused { message }))?;
                below = there;
                visual = &below;
            }
            (Some((page, visual)), visual.query.as_str())
        }
        What::Values(v) => (None, v.query.as_str()),
        What::Planned { page: p, visual, .. } => {
            if !served.insight.ask {
                return Err((refusal::ASK, Refused { message: format!("{} takes no questions.", served.insight.name) }));
            }
            (Some((page_named(p)?, &**visual)), visual.query.as_str())
        }
    };
    let query = served.insight.queries.iter().find(|x| x.id == query_id).ok_or_else(|| visual_unknown(format!("{} names no query “{query_id}”.", q.insight)))?;
    let frozen = query.parsed().map_err(|e| (refusal::DAMAGED, Refused { message: format!("The version's query {} does not parse: {e}", query.id) }))?;
    // The flows: a version's were checked when it was published, so one that does not check now is damage. A draft's
    // flow with a problem is left out (the Studio shows the problem), and a query that reads it is refused by name.
    let is_draft = q.version.eq_ignore_ascii_case("draft");
    let flows = with_parameters(&served.insight, served.flows, q.what.params()).map_err(at(refusal::FILTERS))?;
    let (curated, broken) = crate::flow::Curated::all(flows, &served.sources, &served.providers);
    for (name, problems) in &broken {
        let reads_it = std::iter::once(&frozen.from).chain(frozen.joins.iter().map(|j| &j.table)).any(|t| t.table.eq_ignore_ascii_case(name));
        if !is_draft || reads_it {
            let mut why = problems.first().map(|p| p.to_string()).unwrap_or_default();
            for t in &served.table_problems {
                why.push_str(&format!(" ({t})"));
            }
            let code = if is_draft { refusal::STATEMENT } else { refusal::DAMAGED };
            return Err((code, Refused { message: format!("The query {name} does not check: {why}") }));
        }
    }
    // A materialized flow the query reads is answered from its extract, which this definition must have written.
    for c in curated.iter().filter(|c| c.materialized()) {
        let reads_it = std::iter::once(&frozen.from).chain(frozen.joins.iter().map(|j| &j.table)).any(|t| t.table.eq_ignore_ascii_case(&c.table.name));
        if reads_it {
            crate::extract::ready(root, c).map_err(|message| (refusal::EXTRACT, Refused { message }))?;
        }
    }
    let catalog = Catalog::new(&served.sources, served.model.as_ref())
        .and_then(|c| c.with_curated(&curated, crate::formula::EvalContext::now()))
        .map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;
    let (sent, reach_notes) = match (&q.what, shown) {
        (What::Visual { filters, .. }, Some((page, visual))) => statement_for(&served.insight, page, visual, &frozen, &catalog, filters)?,
        (What::Planned { plan, filters, .. }, Some((page, visual))) => {
            // Checked again: what a page sends back need not be what the model answered.
            let own = resolve(&frozen, &catalog).map_err(|e| (refusal::DAMAGED, Refused { message: e.message }))?;
            plan.check(&BTreeMap::from([(plan.query.clone(), own)])).map_err(|message| (refusal::ASK, Refused { message }))?;
            statement_for(&served.insight, page, visual, &frozen, &catalog, filters)?
        }
        (What::Rows { page, of }, _) => {
            let page = page_named(page)?;
            let paper = page.paper.as_ref().expect("a rows request found its paper page above");
            rows_statement(&served.insight, page, paper, query_id, &frozen, &catalog, &of.slicers)?
        }
        (What::Values(v), _) => (values_statement(&served.insight, v, &frozen, &catalog)?, Vec::new()),
        (What::Visual { .. } | What::Planned { .. }, None) => unreachable!("a visual's request found its visual above"),
    };
    // An insight without a model reads queries only (spec 124 R19): a raw table would be read around the policies a
    // query's Output carries, and no model gives it any.
    if served.model.is_none() {
        if let Some(t) = std::iter::once(&sent.from).chain(sent.joins.iter().map(|j| &j.table)).find(|t| catalog.curated_of(&t.table).is_none()) {
            return Err((
                refusal::STATEMENT,
                Refused { message: format!("The query {} reads the table {} directly. Read it through a query, where its policies are.", query.name, t.table) },
            ));
        }
    }

    let identity = identity_of(&catalog, claim, roles, groups_claims);
    let chosen = match (&q.what, shown) {
        (_, Some((_, v))) => chosen_over(v, &frozen, &catalog),
        // The ends of a range filter, or the rows of each value of a list: its own field, and no other.
        (What::Values(v), _) => {
            let filter = served.insight.filters.iter().find(|f| f.id == v.filter);
            let read = |f: &crate::model::InsightFilter| if f.kind == crate::model::FilterKind::Range && v.bars.is_none() { vec![Aggregate::Min, Aggregate::Max] } else { vec![Aggregate::Count] };
            filter.into_iter().flat_map(|f| read(f).into_iter().map(|a| (f.field.clone(), a))).collect()
        }
        _ => Vec::new(),
    };
    // One row past the limit tells a report that has more rows than it allows, which is refused, from one that ends there.
    let asks = if matches!(q.what, What::Rows { .. }) && max_rows > 0 { max_rows + 1 } else { max_rows };
    Ok(match run(&sent, &frozen, &catalog, &chosen, &identity, asks).map_err(at(refusal::STATEMENT))? {
        // A visual shows a restricted column as such; a list of its values has nothing to show (spec 124 R11).
        Outcome::Run { restricted, .. } if matches!(q.what, What::Values(_)) && !restricted.is_empty() => {
            return Err((refusal::FILTERS, Refused { message: format!("{} is restricted for this identity, so its values are not listed.", restricted[0].0) }));
        }
        Outcome::Run { statement, notes, .. } => {
            let mut plan = crate::exec::plan(&statement, &catalog).map_err(at(refusal::STATEMENT))?;
            if let What::Rows { of, .. } = &q.what {
                // The policies' predicates are the first ones, in the caller's own values.
                let added = statement.filter.len() - sent.filter.len();
                let access = statement.filter[..added].iter().map(policy_text).collect::<Vec<_>>().join(" · ");
                let user = ["name", "email", "sub"].iter().map(|c| claim(c).trim().to_string()).find(|v| !v.is_empty()).unwrap_or_default();
                plan.page = Some(crate::exec::PageRows { from: of.from, at_most: max_rows, user, access });
            }
            if let What::Values(v) = &q.what {
                plan.bars = v.bars.clone();
            }
            plan.pivot = shown.and_then(|(_, visual)| crate::pivot::Pivot::of(visual));
            plan.calculated = shown.filter(|_| plan.pivot.is_none()).and_then(|(_, visual)| crate::calc::Calculated::of(visual));
            let message = reach_notes.into_iter().chain(notes).collect::<Vec<_>>().join("; ");
            (Answer { status: STATUS_RUN, message, statement: statement.to_string(), refused: None, about: About::default() }, Some(plan))
        }
        Outcome::NoRows { reason } => (Answer { status: STATUS_NO_ROWS, message: reason, statement: String::new(), refused: None, about: About::default() }, None),
    })
}

/// Refuses a caller the insight `id` is not shared with ([`crate::sharing`]), before anything of it is read. A development
/// run serves its developer alone, who has it all.
fn shared_with(root: &std::path::Path, id: &str, claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str, drafts: Drafts) -> Result<(), Stopped> {
    if drafts == Drafts::Served {
        return Ok(());
    }
    safe_id(id).map_err(at(refusal::REQUEST))?;
    crate::sharing::check(root, id, claim, &groups_of(claim, roles, groups_claims)).map_err(|message| (refusal::SHARING, Refused { message }))
}

/// The caller's groups: from the claims `groups_claims` names or, when it names none, their roles.
fn groups_of(claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str) -> Vec<String> {
    let named: Vec<&str> = groups_claims.split([',', ' ']).filter(|n| !n.is_empty()).collect();
    if named.is_empty() {
        return roles.to_vec();
    }
    named.iter().flat_map(|name| claim(name).split([',', ' ']).filter(|g| !g.is_empty()).map(String::from).collect::<Vec<_>>()).collect()
}

/// The caller as the policies of `catalog` ask about them: the claims its row policies name, and the caller's groups
/// ([`groups_of`]).
fn identity_of(catalog: &Catalog, claim: &dyn Fn(&str) -> String, roles: &[String], groups_claims: &str) -> Identity {
    let values = |text: String| -> Vec<String> { text.split(',').map(str::trim).filter(|v| !v.is_empty()).map(String::from).collect() };
    let mut identity = Identity::default();
    for c in row_claims(catalog) {
        identity.claims.entry(c.clone()).or_insert_with(|| values(claim(&c)));
    }
    for g in groups_of(claim, roles, groups_claims) {
        if !identity.groups.contains(&g) {
            identity.groups.push(g);
        }
    }
    identity
}

/// A row policy's predicate as a printed page says it: `region = North, East`.
fn policy_text(p: &Predicate) -> String {
    let said = |values: &[Literal]| {
        let of = |l: &Literal| match l {
            Literal::Text(t) | Literal::Number(t) => t.clone(),
        };
        format!("{} = {}", p.column().name, values.iter().map(of).collect::<Vec<_>>().join(", "))
    };
    match p {
        Predicate::Eq(_, v) => said(std::slice::from_ref(v)),
        Predicate::In(_, vs) => said(vs),
        other => other.to_string(),
    }
}

/// The statement of a paper page's rows, and the notes of the slicers that do not reach it. `query` is the one `paper`
/// reads, and `frozen` its text parsed.
pub fn rows_statement(insight: &crate::model::Insight, page: &crate::model::Page, paper: &crate::model::Paper, query: &str, frozen: &sql::Query, catalog: &Catalog, asked: &[crate::cross::SlicerValues]) -> Result<(Sent, Vec<String>), Stopped> {
    let fields = fields_by_query(insight, query, frozen, catalog);
    let own = fields.get(query).ok_or_else(|| (refusal::DAMAGED, Refused { message: format!("The version's query {query} does not resolve.") }))?;
    let slicers = slicers_of(insight, &fields, asked)?;
    let planned = crate::cross::detail(frozen, own, paper, page.filter.as_ref(), &slicers).map_err(|e| (refusal::VISUAL, Refused { message: format!("{}: {}", page.name, e.message) }))?;
    Ok((planned.sent, planned.notes))
}

/// Every query's fields, `own` as its frozen form has them: a slicer may be on a field of another query of the page.
fn fields_by_query<'a>(insight: &'a crate::model::Insight, own: &str, frozen: &sql::Query, catalog: &Catalog) -> BTreeMap<&'a str, Vec<QueryField>> {
    let of = |q: &crate::model::Query| if q.id == own { resolve(frozen, catalog).ok() } else { query_fields(q, catalog).ok() };
    insight.queries.iter().filter_map(|q| Some((q.id.as_str(), of(q)?))).collect()
}

/// The slicers a page sent, typed by the fields of its queries; or why one is refused.
fn slicers_of(insight: &crate::model::Insight, fields: &BTreeMap<&str, Vec<QueryField>>, asked: &[crate::cross::SlicerValues]) -> Result<Vec<Slicer>, Stopped> {
    let filters_refused = |message: String| (refusal::FILTERS, Refused { message });
    let mut slicers = Vec::new();
    for s in asked {
        let f = fields.values().flatten().find(|f| f.name == s.field).ok_or_else(|| filters_refused(format!("A slicer names the field “{}”, which no query of {} has.", s.field, insight.id)))?;
        // The ends of a range are numbers on a number, and of a period days on a date (spec 124 R10).
        for end in [&s.from, &s.to].into_iter().flatten() {
            let reads = match f.ty {
                ColumnType::Integer | ColumnType::Decimal => crate::decimal::Dec::parse(end).is_some(),
                ColumnType::Date => crate::formula::date::parse(end).is_some(),
                _ => return Err(filters_refused(format!("A slicer gives a range on “{}”, which is neither a number nor a date.", s.field))),
            };
            if !reads {
                return Err(filters_refused(format!("A slicer's range on “{}” has an end that is not a {}.", s.field, if f.ty == ColumnType::Date { "date (YYYY-MM-DD)" } else { "number" })));
            }
        }
        slicers.extend(Slicer::on(f, &s.values, s.from.as_deref(), s.to.as_deref()));
    }
    Ok(slicers)
}

/// The statement `visual` on `page` runs under the filters a page sent, built from the version's
/// own definition: the visual's frozen query, the page's and the visual's `where`, and the slicers
/// and selections that reach it ([`plan`]). Also the notes of the filters that do not reach it.
///
/// Refused ([`refusal::FILTERS`]): a slicer on a field no query of the insight has; a selection
/// made in a visual the page does not have, or on a field its query does not have. Refused
/// ([`refusal::VISUAL`]): a visual that cannot ask yet, a slot left empty in a draft.
pub fn statement_for(
    insight: &crate::model::Insight,
    page: &crate::model::Page,
    visual: &crate::model::Visual,
    frozen: &sql::Query,
    catalog: &Catalog,
    asked: &FilterValues,
) -> Result<(Sent, Vec<String>), Stopped> {
    let filters_refused = |message: String| (refusal::FILTERS, Refused { message });
    let fields_by_query = fields_by_query(insight, &visual.query, frozen, catalog);
    let own: &[QueryField] = fields_by_query
        .get(visual.query.as_str())
        .map(Vec::as_slice)
        .ok_or_else(|| (refusal::DAMAGED, Refused { message: format!("The version's query {} does not resolve.", visual.query) }))?;
    let slicers = slicers_of(insight, &fields_by_query, &asked.slicers)?;
    let mut cross = Vec::new();
    for c in &asked.selections {
        let by = page.visuals.iter().find(|v| v.id == c.visual).ok_or_else(|| filters_refused(format!("A selection was made in “{}”, which page “{}” does not have.", c.visual, page.id)))?;
        let f = fields_by_query
            .get(by.query.as_str())
            .and_then(|fs| fs.iter().find(|f| f.name == c.field))
            .ok_or_else(|| filters_refused(format!("A selection in “{}” names the field “{}”, which its query does not have.", by.title, c.field)))?;
        let values = c.values.iter().map(|v| literal_for(f, v)).collect();
        let selection = Selection { brushed: c.brushed, ..Selection::points(f, values) };
        cross.push(CrossFilter { visual: by.id.clone(), title: by.title.clone(), query: by.query.clone(), selection });
    }
    let filters = Filters { page: page.filter.as_ref(), slicers: &slicers, cross: &cross };
    let planned = plan(visual, frozen, own, &filters).map_err(|e| (refusal::VISUAL, Refused { message: format!("{}: {}", visual.title, e.message) }))?;
    Ok((planned.sent, planned.notes))
}
