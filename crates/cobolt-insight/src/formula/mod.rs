// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Formulas** of a prep flow (spec 118 §4.4, R16–R18; plan §3.2; T2): the product's own small, typed,
//! spreadsheet-like expression language. A Calculate node's columns and a Filter node's condition are formulas; they
//! are never SQL or PartiQL (operator rule, 2026-12-11), so the Studio checks them in the browser and the Backend runs
//! them, with the same code.
//!
//! ```text
//! IF([revenue] = 0, NULL, ([revenue] - [cost]) / [revenue])
//! [first_name] & " " & UPPER([last_name])
//! FISCALQUARTER([order_date], 4) = 1 AND [channel] <> "Internal"
//! ```
//!
//! - A column is `[name]`, matched without regard to case; a parameter of the query is `[param:name]`, and one that holds
//!   a list is read by `IN` and `ISNULL` alone. Text is in double quotes (`""` for a quote inside); a
//!   number is digits with an optional fraction (`12`, `0.25`); `TRUE`, `FALSE` and `NULL` are literals; a date is
//!   `DATE(2026, 12, 19)`.
//! - Operators, lowest first: `OR`, `AND`, `NOT`, the comparisons `= <> < <= > >=`, `&` (joins text), `+ -`, `* /`,
//!   and the sign `-`.
//! - Four types: number (an exact decimal, [`Dec`]), text, date and boolean. `NULL` belongs to every type.
//! - NULL propagates as SQL propagates it: arithmetic and comparisons with NULL are NULL, `AND`/`OR` are three-valued,
//!   and a Filter keeps a row only when its condition is TRUE. `&` and `CONCAT` read NULL as empty text, as a
//!   spreadsheet does.
//! - A date plus or minus a number moves it by days; a date minus a date is their distance in days.
//! - Division by zero stops the row with an error; `DIVIDE(a, b)` answers NULL instead.
//!
//! [`parse`] reads a formula, [`check`] types it against the columns a node receives, and [`eval`] computes it for one
//! row. Every error names where it is (its character, counted from 1) and what to write instead.

mod check;
pub mod date;
mod eval;
mod lexer;
mod parser;

#[cfg(test)]
mod tests;

pub use check::{check, columns_used, parameters_used};
pub(crate) use eval::compare;
pub use eval::{eval, EvalContext};
pub use parser::parse;

use crate::decimal::Dec;
use crate::model::ColumnType;

/// A formula's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Number,
    Text,
    Date,
    Boolean,
    /// The type of `NULL` alone: it fits every other.
    Null,
}

impl Type {
    /// The type of a source column.
    pub fn of_column(t: ColumnType) -> Type {
        match t {
            ColumnType::Integer | ColumnType::Decimal => Type::Number,
            ColumnType::Text => Type::Text,
            ColumnType::Date => Type::Date,
            ColumnType::Boolean => Type::Boolean,
        }
    }

    /// The column type a formula of this type makes (a whole-number formula is still a decimal column; `NULL` alone is
    /// text).
    pub fn column(self) -> ColumnType {
        match self {
            Type::Number => ColumnType::Decimal,
            Type::Text | Type::Null => ColumnType::Text,
            Type::Date => ColumnType::Date,
            Type::Boolean => ColumnType::Boolean,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Type::Number => "a number",
            Type::Text => "text",
            Type::Date => "a date",
            Type::Boolean => "TRUE or FALSE",
            Type::Null => "NULL",
        }
    }
}

/// A value a formula reads or makes.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Number(Dec),
    Text(String),
    /// Days since 1970-01-01.
    Date(i64),
    Boolean(bool),
}

impl Value {
    /// A row's text as a value of the column's type: a number as the engine writes one, a date as `YYYY-MM-DD` or
    /// `YYYYMMDD`, a boolean as `true`/`false`, `Y`/`N` or `1`/`0`. Text that does not read as its type is NULL.
    pub fn from_text(text: Option<&str>, ty: Type) -> Value {
        let Some(t) = text else { return Value::Null };
        match ty {
            Type::Number => Dec::parse(t).map(Value::Number).unwrap_or(Value::Null),
            Type::Text | Type::Null => Value::Text(t.to_string()),
            Type::Date => date::parse(t).map(Value::Date).unwrap_or(Value::Null),
            Type::Boolean => match t.trim().to_ascii_lowercase().as_str() {
                "true" | "y" | "yes" | "1" | "t" => Value::Boolean(true),
                "false" | "n" | "no" | "0" | "f" => Value::Boolean(false),
                _ => Value::Null,
            },
        }
    }

    /// The value as a row's text: `None` for NULL, a number in its shortest form, a date as `YYYY-MM-DD`, a boolean
    /// as `true` or `false`.
    pub fn to_text(&self) -> Option<String> {
        match self {
            Value::Null => None,
            Value::Number(d) => Some(d.to_string()),
            Value::Text(t) => Some(t.clone()),
            Value::Date(days) => Some(date::format(*days)),
            Value::Boolean(b) => Some(if *b { "true" } else { "false" }.to_string()),
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// A formula, parsed.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(Dec),
    Text(String),
    Boolean(bool),
    Null,
    /// `[name]`, at the `[`.
    Column { name: String, at: usize },
    /// `[param:name]`, at the `[`; what it holds once [`with_parameters`] said.
    Parameter { name: String, holds: Option<Holds>, at: usize },
    Unary { op: UnaryOp, expr: Box<Expr>, at: usize },
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr>, at: usize },
    /// A function, its name in capitals, at its name.
    Call { name: String, args: Vec<Expr>, at: usize },
}

/// What a parameter of a formula holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Holds {
    pub ty: Type,
    pub list: bool,
    pub values: Vec<Value>,
}

/// `expr` with its parameters found among `list`, holding their values ([`crate::parameters::Parameter::default`]).
pub fn with_parameters(mut expr: Expr, list: &[crate::parameters::Parameter]) -> Expr {
    fn fill(e: &mut Expr, list: &[crate::parameters::Parameter]) {
        match e {
            Expr::Parameter { name, holds, .. } => {
                *holds = list.iter().find(|p| p.name == *name).map(|p| {
                    let ty = Type::of_column(p.ty);
                    Holds { ty, list: p.list, values: p.default.iter().map(|v| Value::from_text(Some(v), ty)).collect() }
                });
            }
            Expr::Unary { expr, .. } => fill(expr, list),
            Expr::Binary { left, right, .. } => {
                fill(left, list);
                fill(right, list);
            }
            Expr::Call { args, .. } => args.iter_mut().for_each(|a| fill(a, list)),
            Expr::Number(_) | Expr::Text(_) | Expr::Boolean(_) | Expr::Null | Expr::Column { .. } => {}
        }
    }
    fill(&mut expr, list);
    expr
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Concat => "&",
            BinaryOp::Eq => "=",
            BinaryOp::Ne => "<>",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "AND",
            BinaryOp::Or => "OR",
        }
    }
}

/// What is wrong with a formula, or with computing it for a row: where (a character, counted from 0; shown from 1)
/// and a message that says what to write instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaError {
    pub at: usize,
    pub message: String,
}

impl FormulaError {
    pub fn new(at: usize, message: impl Into<String>) -> FormulaError {
        FormulaError { at, message: message.into() }
    }
}

impl std::fmt::Display for FormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "At character {}: {}", self.at + 1, self.message)
    }
}

impl std::error::Error for FormulaError {}

/// The functions a formula may call, in capitals: the catalogue of plan §3.2. A name outside it is refused with the
/// nearest name in it.
pub const FUNCTIONS: &[&str] = &[
    // Logic
    "IF", "IFS", "SWITCH", "COALESCE", "ISNULL", "NULLIF", "IN",
    // Text
    "LEN", "UPPER", "LOWER", "PROPER", "TRIM", "LEFT", "RIGHT", "MID", "REPLACE", "CONTAINS", "STARTSWITH", "ENDSWITH",
    "CONCAT", "TEXT", "SPLIT",
    // Number
    "ROUND", "FLOOR", "CEILING", "ABS", "MIN", "MAX", "MOD", "NUMBER", "DIVIDE",
    // Date
    "DATE", "TODAY", "YEAR", "MONTH", "DAY", "QUARTER", "WEEKDAY", "DATEADD", "DATEDIFF", "MONTHNAME", "FISCALQUARTER",
    "DATEVALUE",
];
