// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The query grammar of spec 117 §7.4: one SELECT of plain columns over logical
//! tables, joined on keys, with a fixed filter of `=` and `IN` joined by `AND`.
//!
//! ```text
//! SELECT [alias.]column [AS name], …  |  *  |  alias.*
//! FROM   table [AS] alias
//! [ [INNER | LEFT] JOIN table [AS] alias ON alias.key = alias.key [AND …] ] …
//! [ WHERE [alias.]column = 'value' | [alias.]column IN ('a', 'b') [AND …] ]
//! ```
//!
//! One parser serves both languages (plan D9). [`Dialect::Partiql`] also takes
//! `IN ['a', 'b']`, and refuses PartiQL's path steps and bag literals with
//! their own message. Every construct outside the grammar is refused with a
//! [`Reason`] and a message that says what to write instead.
//!
//! Written for Spike B (T2). T9 adds the canonical printer, and T10 the rest of
//! the PartiQL dialect.

mod lexer;
mod parser;

/// The language a query is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Sql,
    Partiql,
}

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
    /// `count(…)`, `SUM(…)`, any call.
    Function,
    /// Arithmetic, `CASE`, a literal column, a comparison other than `=` and `IN`.
    Expression,
    Subquery,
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
    /// `<< … >>` (PartiQL).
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

/// Parses one query of the §7.4 grammar. A trailing `;` and comments (`--`,
/// `/* */`) are allowed.
pub fn parse(text: &str, dialect: Dialect) -> Result<Query, Refusal> {
    let tokens = lexer::lex(text, dialect)?;
    parser::Parser::new(tokens, dialect).query()
}
