// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The statements of §7.4 as values: a stored [`Query`], and the [`Sent`] statement the page
//! posts for one visual.

/// A query of the §7.4 grammar.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub columns: Columns,
    pub from: TableRef,
    pub joins: Vec<Join>,
    /// The fixed filter: every predicate holds (`AND`).
    pub filter: Vec<Predicate>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Columns {
    /// `SELECT *`
    All,
    Items(Vec<SelectItem>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelectItem {
    /// `[alias.]column [AS name]`
    Column { column: ColumnRef, name: Option<String> },
    /// `alias.*`
    AllOf(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnRef {
    pub qualifier: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableRef {
    pub table: String,
    pub alias: Option<String>,
}

/// The statement the page sends for one visual (§7.4, "What the page sends"): the visual's
/// dimensions and the model's aggregates of its measures, over the query's FROM, JOIN and fixed
/// WHERE plus the filters that reach it, then GROUP BY, ORDER BY and LIMIT.
///
/// INSIGHT-SERVICE checks it against the visual's frozen query before anything runs (T12).
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub items: Vec<SentItem>,
    pub from: TableRef,
    pub joins: Vec<Join>,
    pub filter: Vec<Predicate>,
    pub group_by: Vec<ColumnRef>,
    pub order_by: Vec<OrderKey>,
    pub limit: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SentItem {
    /// A dimension: `[alias.]column [AS name]`.
    Column { column: ColumnRef, name: Option<String> },
    /// A measure: `SUM(l.revenue) AS revenue`. `arg` is `None` for `COUNT(*)`. The name is
    /// required: it is how the page finds the value in the answer.
    Aggregate { agg: Aggregate, arg: Option<ColumnRef>, name: String },
    /// `NULL AS name`: a field the identity may not see, put in by INSIGHT-SERVICE for a column
    /// policy (§7.4 step 2, §10). Never read from a page: [`super::parse_sent`] refuses `NULL`.
    Null { name: String },
}

/// The five aggregates a model's measure can have (`model::Aggregation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aggregate {
    Sum,
    Avg,
    Min,
    Max,
    Count,
}

impl Aggregate {
    pub const ALL: [Aggregate; 5] = [Aggregate::Sum, Aggregate::Avg, Aggregate::Min, Aggregate::Max, Aggregate::Count];

    /// The SQL function, upper case.
    pub fn name(self) -> &'static str {
        match self {
            Aggregate::Sum => "SUM",
            Aggregate::Avg => "AVG",
            Aggregate::Min => "MIN",
            Aggregate::Max => "MAX",
            Aggregate::Count => "COUNT",
        }
    }

    /// The aggregate a function name spells, in any case.
    pub fn from_name(word: &str) -> Option<Aggregate> {
        Aggregate::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(word))
    }
}

impl From<crate::model::Aggregation> for Aggregate {
    fn from(a: crate::model::Aggregation) -> Self {
        use crate::model::Aggregation as M;
        match a {
            M::Sum => Aggregate::Sum,
            M::Avg => Aggregate::Avg,
            M::Min => Aggregate::Min,
            M::Max => Aggregate::Max,
            M::Count => Aggregate::Count,
        }
    }
}

/// `ORDER BY` a column, or the name of a sent item, `[ASC | DESC]`.
#[derive(Clone, Debug, PartialEq)]
pub struct OrderKey {
    pub key: ColumnRef,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinKind {
    Inner,
    Left,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    pub kind: JoinKind,
    pub table: TableRef,
    /// `ON a.k = b.k [AND …]`: pairs of keys.
    pub on: Vec<(ColumnRef, ColumnRef)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Predicate {
    Eq(ColumnRef, Literal),
    In(ColumnRef, Vec<Literal>),
    /// `column >= value`: a filter's lower end (spec 124 R10). Only in a statement the Backend builds: the grammar of
    /// a query has `=` and `IN` only (spec 117 Q8).
    AtLeast(ColumnRef, Literal),
    /// `column <= value`: a filter's upper end, included.
    AtMost(ColumnRef, Literal),
}

impl Predicate {
    /// The column it is on.
    pub fn column(&self) -> &ColumnRef {
        match self {
            Predicate::Eq(c, _) | Predicate::In(c, _) | Predicate::AtLeast(c, _) | Predicate::AtMost(c, _) => c,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Text(String),
    Number(String),
}

/// Why a statement is refused. Each has a message that says what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reason {
    /// Not a SELECT: a write, DDL, `WITH`, a procedure call.
    NotSelect,
    /// More than one statement.
    MoreThanOne,
    /// `count(…)`, `SUM(…)`, any call in a query; in a sent statement, any call but the five
    /// aggregates. Spec Q8 (open) asks whether a query may compute; until then a computed value
    /// is a measure of the semantic model.
    Function,
    /// Arithmetic, `CASE`, a literal column, a comparison other than `=` and `IN` (spec Q8).
    Expression,
    Subquery,
    /// `GROUP BY`, `ORDER BY`, `HAVING` and `LIMIT` in a query: the visual adds its own. A sent
    /// statement has them (§7.4, "What the page sends"), but never `HAVING`.
    GroupBy,
    OrderBy,
    Having,
    /// `LIMIT`, `OFFSET`, `FETCH`, `TOP`.
    Limit,
    Distinct,
    Or,
    /// `UNION`, `INTERSECT`, `EXCEPT`.
    SetOperation,
    /// `RIGHT`, `FULL`, `CROSS` or a comma join, or an `ON` that is not key = key.
    Join,
    /// A dotted name deeper than `alias.column`, or `x['a']` / `x[0]` (PartiQL).
    PathStep,
    /// A PartiQL literal the grammar does not read: a bag (`<< … >>`), a struct (`{ … }`) or an
    /// Ion value (`` `…` ``).
    BagLiteral,
    /// Anything else the grammar does not read.
    Syntax,
}

/// A refused statement: why, what to do, and where (1-based line and column).
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub reason: Reason,
    pub message: String,
    pub line: u32,
    pub column: u32,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for Refusal {}
