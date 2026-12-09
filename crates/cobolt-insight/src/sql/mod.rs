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
//! [`parse_sent`] reads the second level, the statement the page sends for one
//! visual: the same FROM, JOIN and WHERE, plus the five aggregates, `GROUP BY`,
//! `ORDER BY` and `LIMIT` (§7.4, "What the page sends"). Both print back to one
//! canonical text (`to_string()`), which parses to the same value.
//!
//! Written for Spike B (T2), completed by T9 (the second level and the printer)
//! and T10 (the PartiQL dialect, [`Dialect`]).

mod ast;
mod dialect;
mod lexer;
mod parser;
mod print;

pub use ast::*;
pub use dialect::{switch, Dialect};
pub use print::quote_name;

/// Parses one query of the §7.4 grammar. A trailing `;` and comments (`--`,
/// `/* */`) are allowed.
pub fn parse(text: &str, dialect: Dialect) -> Result<Query, Refusal> {
    let tokens = lexer::lex(text, dialect)?;
    parser::Parser::new(tokens, dialect).query()
}

/// Parses the statement the page sends for one visual (§7.4, "What the page sends"). It is
/// checked here for shape only; T12 checks it against the visual's frozen query and the model.
pub fn parse_sent(text: &str, dialect: Dialect) -> Result<Sent, Refusal> {
    let tokens = lexer::lex(text, dialect)?;
    parser::Parser::new(tokens, dialect).sent()
}
