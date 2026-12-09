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
