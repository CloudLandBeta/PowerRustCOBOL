// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The canonical text of a statement: one clause per line, keywords upper case, `AS` before
//! every alias, `JOIN` for an inner join, text values in single quotes with `''` inside, numbers
//! and `IN` lists as written, and a name in double quotes only when it needs them. The text
//! parses back to the same value in both dialects, so it is what the insight file stores, what
//! the Query tab shows and what INSIGHT-SERVICE compares.

use std::borrow::Cow;
use std::fmt::{self, Display, Formatter, Write};

use super::parser::{NOT_SELECT, RESERVED, SPECIAL};
use super::{ColumnRef, Columns, Join, JoinKind, Literal, OrderKey, Predicate, Query, SelectItem, Sent, SentItem, TableRef};

/// A name as the canonical text writes it: as is when it is a plain word that is not a keyword,
/// otherwise in double quotes with `""` for a quote inside.
pub fn quote_name(name: &str) -> Cow<'_, str> {
    let mut chars = name.chars();
    let plain = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    let upper = name.to_ascii_uppercase();
    let keyword = [&RESERVED[..], &NOT_SELECT[..], &SPECIAL[..]].iter().any(|list| list.contains(&upper.as_str()));
    if plain && !keyword {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("\"{}\"", name.replace('"', "\"\"")))
    }
}

impl Display for ColumnRef {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(q) = &self.qualifier {
            write!(f, "{}.", quote_name(q))?;
        }
        f.write_str(&quote_name(&self.name))
    }
}

impl Display for TableRef {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&quote_name(&self.table))?;
        if let Some(a) = &self.alias {
            write!(f, " AS {}", quote_name(a))?;
        }
        Ok(())
    }
}

impl Display for Literal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Literal::Text(s) => write!(f, "'{}'", s.replace('\'', "''")),
            Literal::Number(n) => f.write_str(n),
        }
    }
}

impl Display for Predicate {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Predicate::Eq(c, v) => write!(f, "{c} = {v}"),
            Predicate::AtLeast(c, v) => write!(f, "{c} >= {v}"),
            Predicate::AtMost(c, v) => write!(f, "{c} <= {v}"),
            Predicate::In(c, vs) => {
                write!(f, "{c} IN (")?;
                list(f, vs)?;
                f.write_char(')')
            }
        }
    }
}

impl Display for Join {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            JoinKind::Inner => "JOIN",
            JoinKind::Left => "LEFT JOIN",
        };
        write!(f, "{kind} {} ON ", self.table)?;
        for (i, (a, b)) in self.on.iter().enumerate() {
            if i > 0 {
                f.write_str(" AND ")?;
            }
            write!(f, "{a} = {b}")?;
        }
        Ok(())
    }
}

impl Display for SelectItem {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            SelectItem::Column { column, name } => item(f, column, name.as_deref()),
            SelectItem::AllOf(alias) => write!(f, "{}.*", quote_name(alias)),
        }
    }
}

impl Display for SentItem {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            SentItem::Column { column, name } => item(f, column, name.as_deref()),
            SentItem::Aggregate { agg, arg, name } => {
                write!(f, "{}(", agg.name())?;
                match arg {
                    Some(c) => write!(f, "{c}")?,
                    None => f.write_char('*')?,
                }
                write!(f, ") AS {}", quote_name(name))
            }
            SentItem::Null { name } => write!(f, "NULL AS {}", quote_name(name)),
        }
    }
}

impl Display for OrderKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.key)?;
        if self.descending {
            f.write_str(" DESC")?;
        }
        Ok(())
    }
}

impl Display for Query {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("SELECT ")?;
        match &self.columns {
            Columns::All => f.write_char('*')?,
            Columns::Items(items) => list(f, items)?,
        }
        body(f, &self.from, &self.joins, &self.filter)
    }
}

impl Display for Sent {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("SELECT ")?;
        list(f, &self.items)?;
        body(f, &self.from, &self.joins, &self.filter)?;
        if !self.group_by.is_empty() {
            f.write_str("\nGROUP BY ")?;
            list(f, &self.group_by)?;
        }
        if !self.order_by.is_empty() {
            f.write_str("\nORDER BY ")?;
            list(f, &self.order_by)?;
        }
        if let Some(n) = self.limit {
            write!(f, "\nLIMIT {n}")?;
        }
        Ok(())
    }
}

fn item(f: &mut Formatter<'_>, column: &ColumnRef, name: Option<&str>) -> fmt::Result {
    write!(f, "{column}")?;
    if let Some(n) = name {
        write!(f, " AS {}", quote_name(n))?;
    }
    Ok(())
}

fn body(f: &mut Formatter<'_>, from: &TableRef, joins: &[Join], filter: &[Predicate]) -> fmt::Result {
    write!(f, "\nFROM {from}")?;
    for j in joins {
        write!(f, "\n{j}")?;
    }
    for (i, p) in filter.iter().enumerate() {
        write!(f, "{}{p}", if i == 0 { "\nWHERE " } else { " AND " })?;
    }
    Ok(())
}

fn list<T: Display>(f: &mut Formatter<'_>, items: &[T]) -> fmt::Result {
    for (i, x) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{x}")?;
    }
    Ok(())
}
