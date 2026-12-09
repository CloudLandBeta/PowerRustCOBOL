// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The two languages of a query (spec §7.4, plan D9). The grammar is the subset where SQL and
//! PartiQL agree, read by one parser. What differs is small and lives here:
//!
//! | | SQL | PartiQL |
//! |---|---|---|
//! | a quoted name | `"name"` or `` `name` `` | `"name"` |
//! | an `IN` list | `IN ('a', 'b')` | `IN ('a', 'b')` or `IN ['a', 'b']` |
//! | refused with its own message | a physical name `db.schema.table` | path steps `a.b.c`, `x['k']`, `x[0]`; `@name`; bag, struct and Ion literals; `SELECT VALUE`; `AT`; unnesting with a comma |
//! | sent as | `application/sql` | `application/partiql` |
//!
//! The canonical text (`print.rs`) is in the shared subset, so a query switches language by
//! being printed: [`switch`].

use super::{parse, Refusal};

/// The language a query is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Sql,
    Partiql,
}

impl Dialect {
    /// The name the Studio shows.
    pub fn name(self) -> &'static str {
        match self {
            Dialect::Sql => "SQL",
            Dialect::Partiql => "PartiQL",
        }
    }

    /// The `Content-Type` the page posts a statement with (§7.4, "What the page sends").
    pub fn content_type(self) -> &'static str {
        match self {
            Dialect::Sql => "application/sql",
            Dialect::Partiql => "application/partiql",
        }
    }

    /// The language a `Content-Type` names, parameters ignored.
    pub fn from_content_type(value: &str) -> Option<Dialect> {
        let essence = value.split(';').next().unwrap_or_default().trim();
        [Dialect::Sql, Dialect::Partiql].into_iter().find(|d| d.content_type().eq_ignore_ascii_case(essence))
    }

    /// Does `c` open a quoted name?
    pub(super) fn quotes_names_with(self, c: char) -> bool {
        c == '"' || (c == '`' && self == Dialect::Sql)
    }

    /// The symbol that closes an `IN` list opened with `open`, if this language has that list.
    pub(super) fn in_list_close(self, open: &str) -> Option<&'static str> {
        match (open, self) {
            ("(", _) => Some(")"),
            ("[", Dialect::Partiql) => Some("]"),
            _ => None,
        }
    }
}

/// A query written in `from`, as the canonical text, after checking that it reads the same in
/// `to`. The Studio's language switch: the text is the shared subset, so only the spelling
/// changes (`` `name` `` becomes `"name"`, `IN [ … ]` becomes `IN ( … )`, comments go).
pub fn switch(text: &str, from: Dialect, to: Dialect) -> Result<String, Refusal> {
    let query = parse(text, from)?;
    let canonical = query.to_string();
    // Always so by construction; read it back anyway, so a printer change cannot store a text
    // the other language reads differently.
    let back = parse(&canonical, to)?;
    assert_eq!(back, query, "the canonical text is in the shared subset");
    Ok(canonical)
}
