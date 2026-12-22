// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A recursive-descent parser for the §7.4 grammar. It reads what the grammar
//! allows. At the first token it does not allow, it names the construct the
//! token starts ([`Reason`]) and says what to write instead.

use super::lexer::{refuse, Tok, Token};
use super::{
    Aggregate, ColumnRef, Columns, Dialect, Join, JoinKind, Literal, OrderKey, Predicate, Query, Reason, Refusal,
    SelectItem, Sent, SentItem, TableRef,
};

/// Words that end a name and can never be an implicit alias.
pub(super) const RESERVED: [&str; 34] = [
    "SELECT", "FROM", "WHERE", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "CROSS", "NATURAL", "OUTER", "ON", "USING",
    "AND", "OR", "NOT", "IN", "AS", "GROUP", "ORDER", "BY", "HAVING", "LIMIT", "OFFSET", "FETCH", "UNION",
    "INTERSECT", "EXCEPT", "INTO", "WINDOW", "QUALIFY", "AT", "LIKE", "BETWEEN",
];

/// Statements that are not a SELECT.
pub(super) const NOT_SELECT: [&str; 23] = [
    "INSERT", "UPDATE", "DELETE", "MERGE", "UPSERT", "REPLACE", "CREATE", "DROP", "ALTER", "TRUNCATE", "GRANT",
    "REVOKE", "EXEC", "EXECUTE", "CALL", "WITH", "VALUES", "PIVOT", "UNPIVOT", "SET", "BEGIN", "COMMIT", "EXISTS",
];

/// Words read specially in some place of a statement. With [`RESERVED`] and [`NOT_SELECT`], a
/// name spelled like one of them is printed in quotes.
pub(super) const SPECIAL: [&str; 17] = [
    "DISTINCT", "TOP", "ALL", "VALUE", "CASE", "NULL", "TRUE", "FALSE", "COLLATE", "ILIKE", "IS", "ASC", "DESC",
    "NULLS", "OUTER", "SOME", "ANY",
];

const GROUP_MSG: &str = "The visual groups, sorts and limits the rows itself.";
const CLAUSE_ORDER_MSG: &str = "Write GROUP BY, ORDER BY and LIMIT after WHERE, in that order.";

pub(super) struct Parser {
    toks: Vec<Token>,
    at: usize,
    dialect: Dialect,
    /// Reading the statement the page sends, not a stored query.
    sent: bool,
}

impl Parser {
    pub fn new(toks: Vec<Token>, dialect: Dialect) -> Self {
        Parser { toks, at: 0, dialect, sent: false }
    }

    fn peek(&self) -> &Token {
        &self.toks[self.at.min(self.toks.len() - 1)]
    }

    fn peek2(&self) -> &Token {
        &self.toks[(self.at + 1).min(self.toks.len() - 1)]
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.at < self.toks.len() - 1 {
            self.at += 1;
        }
        t
    }

    fn fail<T>(&self, t: &Token, reason: Reason, message: impl Into<String>) -> Result<T, Refusal> {
        Err(refuse(reason, message, t.line, t.column))
    }

    fn shown(t: &Token) -> String {
        match &t.tok {
            Tok::Ident { text, quoted: true } => format!("\"{text}\""),
            Tok::Ident { text, .. } => text.clone(),
            Tok::Text(s) => format!("'{s}'"),
            Tok::Number(n) => n.clone(),
            Tok::Sym(s) => (*s).to_string(),
            Tok::End => "the end".to_string(),
        }
    }

    /// The refusal for a token where the grammar cannot go on, named by what the
    /// token starts.
    fn refuse_here<T>(&self, expected: &str) -> Result<T, Refusal> {
        let t = self.peek();
        if let Some(kw) = t.keyword() {
            if self.sent {
                let sent = match kw.as_str() {
                    "GROUP" | "ORDER" | "LIMIT" => Some((Reason::Syntax, CLAUSE_ORDER_MSG.to_string())),
                    "HAVING" => Some((Reason::Having, "Leave HAVING out. Filter with = or IN in WHERE.".to_string())),
                    "OFFSET" | "FETCH" => Some((Reason::Limit, format!("Leave {kw} out. The page reads the first rows, with LIMIT."))),
                    "TOP" => Some((Reason::Limit, "Write LIMIT n at the end instead of TOP.".to_string())),
                    _ => None,
                };
                if let Some((reason, msg)) = sent {
                    return self.fail(t, reason, msg);
                }
            }
            let (reason, msg) = match kw.as_str() {
                "GROUP" => (Reason::GroupBy, format!("Leave GROUP BY out. {GROUP_MSG}")),
                "ORDER" => (Reason::OrderBy, format!("Leave ORDER BY out. {GROUP_MSG}")),
                "HAVING" => (Reason::Having, format!("Leave HAVING out. {GROUP_MSG}")),
                "LIMIT" | "OFFSET" | "FETCH" | "TOP" => (Reason::Limit, format!("Leave {kw} out. {GROUP_MSG}")),
                "UNION" | "INTERSECT" | "EXCEPT" => {
                    (Reason::SetOperation, format!("{kw} is refused: a query is one SELECT. Join the tables instead."))
                }
                "OR" => (Reason::Or, or_message()),
                "RIGHT" | "FULL" | "CROSS" | "NATURAL" => {
                    (Reason::Join, format!("{kw} JOIN is refused. Write JOIN or LEFT JOIN … ON a.key = b.key."))
                }
                "INTO" => (Reason::NotSelect, "SELECT … INTO writes; a query only reads.".to_string()),
                "LET" | "EXCLUDE" | "WINDOW" | "QUALIFY" => (
                    Reason::Syntax,
                    format!("{kw} is refused: a query lists plain columns over joined tables."),
                ),
                _ => (Reason::Syntax, format!("Expected {expected}, found {}.", Self::shown(t))),
            };
            return self.fail(t, reason, msg);
        }
        if t.is(";") {
            return self.fail(t, Reason::Syntax, format!("Expected {expected} before ;."));
        }
        self.fail(t, Reason::Syntax, format!("Expected {expected}, found {}.", Self::shown(t)))
    }

    pub fn query(&mut self) -> Result<Query, Refusal> {
        self.select_keyword()?;
        let t = self.peek().clone();
        let columns = if t.is("*") {
            self.bump();
            if self.peek().is(",") {
                let c = self.peek().clone();
                return self.fail(&c, Reason::Syntax, "Write * alone, or list the columns.");
            }
            Columns::All
        } else {
            let mut items = vec![self.select_item()?];
            while self.peek().is(",") {
                self.bump();
                items.push(self.select_item()?);
            }
            Columns::Items(items)
        };
        let (from, joins, filter) = self.body()?;
        self.end()?;
        Ok(Query { columns, from, joins, filter })
    }

    /// The statement the page sends for one visual (§7.4).
    pub fn sent(&mut self) -> Result<Sent, Refusal> {
        self.sent = true;
        self.select_keyword()?;
        let mut items = vec![self.sent_item()?];
        while self.peek().is(",") {
            self.bump();
            items.push(self.sent_item()?);
        }
        let (from, joins, filter) = self.body()?;

        let mut group_by = Vec::new();
        if self.peek().is_kw("GROUP") {
            self.clause_by()?;
            group_by.push(self.group_key()?);
            while self.peek().is(",") {
                self.bump();
                group_by.push(self.group_key()?);
            }
        }
        let mut order_by = Vec::new();
        if self.peek().is_kw("ORDER") {
            self.clause_by()?;
            order_by.push(self.order_key()?);
            while self.peek().is(",") {
                self.bump();
                order_by.push(self.order_key()?);
            }
        }
        let mut limit = None;
        if self.peek().is_kw("LIMIT") {
            self.bump();
            let n = self.peek().clone();
            let rows = match &n.tok {
                Tok::Number(text) => text.parse::<u64>().ok().filter(|r| *r > 0),
                _ => None,
            };
            let Some(rows) = rows else {
                return self.fail(&n, Reason::Syntax, "LIMIT takes a whole number of rows, 1 or more.");
            };
            self.bump();
            limit = Some(rows);
        }
        self.end()?;
        Ok(Sent { items, from, joins, filter, group_by, order_by, limit })
    }

    /// `SELECT`, refusing what may not start the statement or follow the word.
    fn select_keyword(&mut self) -> Result<(), Refusal> {
        let first = self.peek().clone();
        if first.is("(") {
            if self.peek2().is_kw("SELECT") {
                return self.fail(&first, Reason::Subquery, "Write the SELECT without parentheses.");
            }
            return self.fail(&first, Reason::Syntax, "A query starts with SELECT.");
        }
        match first.keyword().as_deref() {
            Some("SELECT") => {}
            Some("WITH") => return self.fail(&first, Reason::NotSelect, "Write one SELECT without WITH."),
            Some(kw) if NOT_SELECT.contains(&kw) => {
                return self.fail(&first, Reason::NotSelect, format!("Only a SELECT can be a query; {kw} is refused."))
            }
            _ => return self.fail(&first, Reason::Syntax, "A query starts with SELECT."),
        }
        self.bump();

        let t = self.peek().clone();
        match t.keyword().as_deref() {
            Some("DISTINCT") if self.sent => {
                return self.fail(&t, Reason::Distinct, "Leave DISTINCT out. GROUP BY gives each value once.");
            }
            Some("DISTINCT") => {
                return self.fail(&t, Reason::Distinct, format!("Leave DISTINCT out. {GROUP_MSG}"));
            }
            Some("TOP") if self.sent => return self.fail(&t, Reason::Limit, "Write LIMIT n at the end instead of TOP."),
            Some("TOP") => return self.fail(&t, Reason::Limit, format!("Leave TOP out. {GROUP_MSG}")),
            Some("ALL") => return self.fail(&t, Reason::Syntax, "Leave ALL out."),
            Some("VALUE") if self.dialect == Dialect::Partiql => {
                return self.fail(&t, Reason::Expression, "SELECT VALUE is refused. List the columns.");
            }
            _ => {}
        }
        Ok(())
    }

    /// `FROM table [joins] [WHERE …]`: the part a query and a sent statement share.
    fn body(&mut self) -> Result<(TableRef, Vec<Join>, Vec<Predicate>), Refusal> {
        if !self.peek().is_kw("FROM") {
            return self.refuse_here("FROM and a table");
        }
        self.bump();
        let from = self.table_ref()?;
        if self.peek().is(",") {
            let c = self.peek().clone();
            let msg = match self.dialect {
                Dialect::Sql => "Join tables with JOIN … ON a.key = b.key, not with a comma.",
                Dialect::Partiql => {
                    "Unnesting and comma joins (FROM t, t.items) are refused. Join tables with JOIN … ON a.key = b.key."
                }
            };
            return self.fail(&c, Reason::Join, msg);
        }

        let mut joins = Vec::new();
        while let Some(kind) = self.join_kind()? {
            let table = self.table_ref()?;
            if self.peek().is_kw("USING") {
                let u = self.peek().clone();
                return self.fail(&u, Reason::Join, "Write ON a.key = b.key instead of USING.");
            }
            if !self.peek().is_kw("ON") {
                return self.refuse_here("ON a.key = b.key");
            }
            self.bump();
            let mut on = vec![self.key_pair()?];
            loop {
                if self.peek().is_kw("AND") {
                    self.bump();
                    on.push(self.key_pair()?);
                } else if self.peek().is_kw("OR") {
                    let o = self.peek().clone();
                    return self.fail(&o, Reason::Or, "OR is refused in ON. Join on keys with AND.");
                } else {
                    break;
                }
            }
            joins.push(Join { kind, table, on });
        }

        let mut filter = Vec::new();
        if self.peek().is_kw("WHERE") {
            self.bump();
            filter.push(self.predicate()?);
            loop {
                if self.peek().is_kw("AND") {
                    self.bump();
                    filter.push(self.predicate()?);
                } else if self.peek().is_kw("OR") {
                    let o = self.peek().clone();
                    return self.fail(&o, Reason::Or, or_message());
                } else {
                    break;
                }
            }
        }
        Ok((from, joins, filter))
    }

    /// An optional `;`, then the end of the text.
    fn end(&mut self) -> Result<(), Refusal> {
        if self.peek().is(";") {
            self.bump();
        }
        if !matches!(self.peek().tok, Tok::End) {
            let t = self.peek().clone();
            if self.at > 0 && self.toks[self.at - 1].is(";") {
                return self.fail(&t, Reason::MoreThanOne, "A query is one statement. Remove what follows the ;.");
            }
            return self.refuse_here("the end of the query");
        }
        Ok(())
    }

    /// `GROUP BY` or `ORDER BY`: the two words.
    fn clause_by(&mut self) -> Result<(), Refusal> {
        self.bump();
        if !self.peek().is_kw("BY") {
            return self.refuse_here("BY");
        }
        self.bump();
        Ok(())
    }

    fn group_key(&mut self) -> Result<ColumnRef, Refusal> {
        let t = self.peek().clone();
        if matches!(t.tok, Tok::Number(_)) {
            return self.fail(&t, Reason::Syntax, "Group by a column, not a position.");
        }
        self.column_ref()
    }

    fn order_key(&mut self) -> Result<OrderKey, Refusal> {
        let t = self.peek().clone();
        if matches!(t.tok, Tok::Number(_)) {
            return self.fail(&t, Reason::Syntax, "Order by a column or a name, not a position.");
        }
        let key = self.column_ref()?;
        let descending = if self.peek().is_kw("DESC") {
            self.bump();
            true
        } else {
            if self.peek().is_kw("ASC") {
                self.bump();
            }
            false
        };
        if self.peek().is_kw("NULLS") {
            let n = self.peek().clone();
            return self.fail(&n, Reason::Syntax, "Leave NULLS FIRST or NULLS LAST out.");
        }
        Ok(OrderKey { key, descending })
    }

    /// A dimension, `[alias.]column [AS name]`, or a measure, `SUM(col) AS name`.
    fn sent_item(&mut self) -> Result<SentItem, Refusal> {
        let t = self.peek().clone();
        if t.is("*") {
            return self.fail(&t, Reason::Syntax, "The page names its columns; * belongs in a query.");
        }
        if matches!(t.tok, Tok::Ident { quoted: false, .. }) && self.peek2().is("(") {
            let word = Self::shown(&t);
            let Some(agg) = Aggregate::from_name(&word) else {
                return self.fail(
                    &t,
                    Reason::Function,
                    format!(
                        "{}(…) is refused. A measure is SUM, AVG, MIN, MAX or COUNT of a column, as the model says.",
                        word.to_ascii_uppercase()
                    ),
                );
            };
            return self.aggregate(agg);
        }
        match self.select_item()? {
            SelectItem::Column { column, name } => Ok(SentItem::Column { column, name }),
            SelectItem::AllOf(_) => self.fail(&t, Reason::Syntax, "The page names its columns; alias.* belongs in a query."),
        }
    }

    /// `AGG( [alias.]column | * ) [AS] name`; the name is required.
    fn aggregate(&mut self, agg: Aggregate) -> Result<SentItem, Refusal> {
        let func = self.bump();
        self.bump(); // (
        let a = self.peek().clone();
        let arg = if a.is("*") {
            if agg != Aggregate::Count {
                return self.fail(&a, Reason::Syntax, format!("{}(*) is refused. Name the column.", agg.name()));
            }
            self.bump();
            None
        } else if a.is_kw("DISTINCT") {
            return self.fail(&a, Reason::Distinct, format!("{}(DISTINCT …) is refused. Name the column.", agg.name()));
        } else {
            if a.is("(") || matches!(a.tok, Tok::Text(_) | Tok::Number(_)) {
                return self.fail(&a, Reason::Expression, expression_message());
            }
            if matches!(a.tok, Tok::Ident { .. }) && self.peek2().is("(") {
                return self.fail(&a, Reason::Function, format!("{}(…) takes a column, not a call.", agg.name()));
            }
            let column = self.column_ref()?;
            self.no_operator()?;
            Some(column)
        };
        if !self.peek().is(")") {
            return self.refuse_here(&format!(") to close {}(", agg.name()));
        }
        self.bump();
        self.no_operator()?;
        match self.alias("a name after AS")? {
            Some(name) => Ok(SentItem::Aggregate { agg, arg, name }),
            None => {
                let shown = arg.as_ref().map_or("*".to_string(), |c| c.name.clone());
                self.fail(
                    &func,
                    Reason::Syntax,
                    format!("Name the measure: {}({}) AS {}.", agg.name(), shown, arg.as_ref().map_or("rows", |c| &c.name)),
                )
            }
        }
    }

    fn select_item(&mut self) -> Result<SelectItem, Refusal> {
        let t = self.peek().clone();
        match &t.tok {
            Tok::Sym("(") => {
                if self.peek2().is_kw("SELECT") {
                    return self.fail(&t, Reason::Subquery, "A column cannot be a SELECT. Join the table instead.");
                }
                return self.fail(&t, Reason::Expression, expression_message());
            }
            Tok::Text(_) | Tok::Number(_) => {
                return self.fail(&t, Reason::Expression, "A query lists columns only, not values.");
            }
            Tok::Sym("<<") => return self.fail(&t, Reason::BagLiteral, bag_message()),
            Tok::Sym("{") if self.dialect == Dialect::Partiql => return self.fail(&t, Reason::BagLiteral, struct_message()),
            Tok::Sym("{") | Tok::Sym("[") => return self.fail(&t, Reason::Expression, expression_message()),
            Tok::Sym("@") => return self.fail(&t, Reason::PathStep, at_message()),
            Tok::Sym("*") => return self.fail(&t, Reason::Syntax, "Write * alone, or list the columns."),
            Tok::Ident { .. } => {}
            _ => return self.refuse_here("a column"),
        }
        if self.peek2().is("(") {
            let name = Self::shown(&t).to_ascii_uppercase();
            return self.fail(
                &t,
                Reason::Function,
                format!("Leave {name}(…) out. The visual adds SUM or AVG from the model; the query lists plain columns."),
            );
        }
        if let Some(kw) = t.keyword() {
            if matches!(kw.as_str(), "CASE" | "NOT" | "NULL" | "TRUE" | "FALSE") {
                return self.fail(&t, Reason::Expression, expression_message());
            }
            if RESERVED.contains(&kw.as_str()) {
                return self.refuse_here("a column");
            }
        }
        // alias.* or [alias.]column
        let first = self.ident()?;
        let item = if self.peek().is(".") {
            self.bump();
            if self.peek().is("*") {
                self.bump();
                SelectItem::AllOf(first)
            } else {
                let name = self.ident()?;
                self.no_path_step(&format!("{first}.{name}"))?;
                SelectItem::Column { column: ColumnRef { qualifier: Some(first), name }, name: None }
            }
        } else {
            self.no_path_step(&first)?;
            SelectItem::Column { column: ColumnRef { qualifier: None, name: first }, name: None }
        };
        self.no_operator()?;
        let renamed = self.alias("a name after AS")?;
        Ok(match item {
            SelectItem::Column { column, .. } => SelectItem::Column { column, name: renamed },
            all @ SelectItem::AllOf(_) => {
                if renamed.is_some() {
                    let t = self.toks[self.at - 1].clone();
                    return self.fail(&t, Reason::Syntax, "alias.* cannot be renamed.");
                }
                all
            }
        })
    }

    /// `[AS] name`, or nothing.
    fn alias(&mut self, expected: &str) -> Result<Option<String>, Refusal> {
        if self.peek().is_kw("AS") {
            self.bump();
            return Ok(Some(self.ident_named(expected)?));
        }
        let t = self.peek();
        let implicit = match &t.tok {
            Tok::Ident { quoted: true, .. } => true,
            Tok::Ident { text, quoted: false } => !RESERVED.contains(&text.to_ascii_uppercase().as_str()),
            _ => false,
        };
        if implicit {
            return Ok(Some(self.ident()?));
        }
        Ok(None)
    }

    fn table_ref(&mut self) -> Result<TableRef, Refusal> {
        let t = self.peek().clone();
        if t.is("(") {
            if self.peek2().is_kw("SELECT") {
                return self.fail(&t, Reason::Subquery, "FROM names a table, not a SELECT.");
            }
            return self.fail(&t, Reason::Syntax, "FROM names a table.");
        }
        if t.is("<<") {
            return self.fail(&t, Reason::BagLiteral, bag_message());
        }
        if t.keyword().is_some_and(|k| RESERVED.contains(&k.as_str())) {
            return self.refuse_here("a table");
        }
        let table = self.ident_named("a table")?;
        if self.peek().is(".") || self.peek().is("[") {
            let p = self.peek().clone();
            let msg = match self.dialect {
                Dialect::Sql => format!(
                    "Name the logical table only, not {table}.…: physical names belong in the data program."
                ),
                Dialect::Partiql => format!("Path steps are refused: name the logical table only, not {table}.…"),
            };
            return self.fail(&p, Reason::PathStep, msg);
        }
        let alias = self.alias("an alias after AS")?;
        if self.peek().is_kw("AT") {
            let a = self.peek().clone();
            return self.fail(&a, Reason::Syntax, "AT is refused: a query reads rows, not positions.");
        }
        Ok(TableRef { table, alias })
    }

    fn join_kind(&mut self) -> Result<Option<JoinKind>, Refusal> {
        let t = self.peek().clone();
        let kind = match t.keyword().as_deref() {
            Some("JOIN") => {
                self.bump();
                return Ok(Some(JoinKind::Inner));
            }
            Some("INNER") => JoinKind::Inner,
            Some("LEFT") => JoinKind::Left,
            Some(kw @ ("RIGHT" | "FULL" | "CROSS" | "NATURAL")) => {
                return self.fail(&t, Reason::Join, format!("{kw} JOIN is refused. Write JOIN or LEFT JOIN … ON a.key = b.key."))
            }
            _ => return Ok(None),
        };
        self.bump();
        if kind == JoinKind::Left && self.peek().is_kw("OUTER") {
            self.bump();
        }
        if !self.peek().is_kw("JOIN") {
            return self.refuse_here("JOIN");
        }
        self.bump();
        Ok(Some(kind))
    }

    /// `a.key = b.key`
    fn key_pair(&mut self) -> Result<(ColumnRef, ColumnRef), Refusal> {
        let left = self.column_ref()?;
        let eq = self.peek().clone();
        if !eq.is("=") {
            return self.fail(&eq, Reason::Join, "ON joins keys: write a.key = b.key.");
        }
        self.bump();
        let v = self.peek().clone();
        if matches!(v.tok, Tok::Text(_) | Tok::Number(_)) {
            return self.fail(&v, Reason::Join, "ON joins keys: a.key = b.key. Put a fixed value in WHERE.");
        }
        let right = self.column_ref()?;
        Ok((left, right))
    }

    /// `[alias.]column = value` or `[alias.]column IN (values)`
    fn predicate(&mut self) -> Result<Predicate, Refusal> {
        let t = self.peek().clone();
        if t.is("(") {
            if self.peek2().is_kw("SELECT") {
                return self.fail(&t, Reason::Subquery, "A condition cannot be a SELECT. Join the table instead.");
            }
            return self.fail(&t, Reason::Syntax, "Leave the parentheses out; conditions are joined by AND.");
        }
        match t.keyword().as_deref() {
            Some("NOT") => return self.fail(&t, Reason::Expression, "NOT is refused. Write = or IN."),
            Some("EXISTS") => return self.fail(&t, Reason::Subquery, "EXISTS is refused. Join the table instead."),
            _ => {}
        }
        if matches!(t.tok, Tok::Ident { .. }) && self.peek2().is("(") {
            let name = Self::shown(&t).to_ascii_uppercase();
            return self.fail(&t, Reason::Function, format!("Leave {name}(…) out. Compare a column with = or IN."));
        }
        if matches!(t.tok, Tok::Text(_) | Tok::Number(_)) {
            return self.fail(&t, Reason::Expression, "Write the column first: column = 'value'.");
        }
        let column = self.column_ref()?;
        let op = self.peek().clone();
        if op.is("=") {
            self.bump();
            let v = self.peek().clone();
            if v.is("(") && self.peek2().is_kw("SELECT") {
                return self.fail(&v, Reason::Subquery, "A value cannot be a SELECT. Join the table instead.");
            }
            if matches!(v.tok, Tok::Ident { .. }) {
                return self.fail(&v, Reason::Expression, "Compare a column with a value. Columns are joined in ON.");
            }
            let value = self.literal()?;
            self.no_operator()?;
            return Ok(Predicate::Eq(column, value));
        }
        if op.is_kw("IN") {
            self.bump();
            let open = self.peek().clone();
            let close = match &open.tok {
                Tok::Sym(sym @ ("(" | "[")) => match self.dialect.in_list_close(sym) {
                    Some(close) => close,
                    None => {
                        return self.fail(&open, Reason::Syntax, "Square brackets are PartiQL. Write IN ('a', 'b').")
                    }
                },
                Tok::Sym("<<") => return self.fail(&open, Reason::BagLiteral, bag_message()),
                _ => return self.refuse_here("( after IN"),
            };
            self.bump();
            if self.peek().is_kw("SELECT") {
                let s = self.peek().clone();
                return self.fail(&s, Reason::Subquery, "IN takes values, not a SELECT. Join the table instead.");
            }
            let mut values = vec![self.literal()?];
            while self.peek().is(",") {
                self.bump();
                values.push(self.literal()?);
            }
            if !self.peek().is(close) {
                return self.refuse_here(&format!("{close} to close the list"));
            }
            self.bump();
            return Ok(Predicate::In(column, values));
        }
        // A statement the Backend built may bound a column (a filter's range or period, spec 124 R10); a query may not.
        if self.sent && (op.is(">=") || op.is("<=")) {
            self.bump();
            let value = self.literal()?;
            self.no_operator()?;
            return Ok(if op.is(">=") { Predicate::AtLeast(column, value) } else { Predicate::AtMost(column, value) });
        }
        let shown = Self::shown(&op);
        if op.keyword().is_some_and(|k| matches!(k.as_str(), "NOT" | "LIKE" | "ILIKE" | "BETWEEN" | "IS"))
            || matches!(op.tok, Tok::Sym("<" | ">" | "<=" | ">=" | "<>" | "!=" | "+" | "-" | "*" | "/" | "||"))
        {
            return self.fail(&op, Reason::Expression, format!("{shown} is refused. Write = or IN."));
        }
        self.refuse_here("= or IN")
    }

    fn literal(&mut self) -> Result<Literal, Refusal> {
        let t = self.peek().clone();
        let lit = match &t.tok {
            Tok::Text(s) => Literal::Text(s.clone()),
            Tok::Number(n) => Literal::Number(n.clone()),
            Tok::Sym("-") if matches!(self.peek2().tok, Tok::Number(_)) => {
                self.bump();
                let Tok::Number(n) = self.peek().tok.clone() else { unreachable!() };
                Literal::Number(format!("-{n}"))
            }
            Tok::Sym("?") => return self.fail(&t, Reason::Syntax, "Write the value itself; ? is refused."),
            Tok::Sym("{") if self.dialect == Dialect::Partiql => return self.fail(&t, Reason::BagLiteral, struct_message()),
            Tok::Sym("<<") => return self.fail(&t, Reason::BagLiteral, bag_message()),
            Tok::Sym("(") if self.peek2().is_kw("SELECT") => {
                return self.fail(&t, Reason::Subquery, "A value cannot be a SELECT. Join the table instead.")
            }
            Tok::Ident { .. } if self.peek2().is("(") => {
                let name = Self::shown(&t).to_ascii_uppercase();
                return self.fail(&t, Reason::Function, format!("Leave {name}(…) out. Write the value itself."));
            }
            _ => return self.refuse_here("a value in quotes"),
        };
        self.bump();
        Ok(lit)
    }

    fn column_ref(&mut self) -> Result<ColumnRef, Refusal> {
        let t = self.peek().clone();
        if t.is("@") {
            return self.fail(&t, Reason::PathStep, at_message());
        }
        if matches!(t.tok, Tok::Ident { .. }) && self.peek2().is("(") {
            let name = Self::shown(&t).to_ascii_uppercase();
            return self.fail(&t, Reason::Function, format!("Leave {name}(…) out. Name a plain column."));
        }
        let first = self.ident_named("a column")?;
        if self.peek().is(".") {
            self.bump();
            let name = self.ident_named("a column after the dot")?;
            self.no_path_step(&format!("{first}.{name}"))?;
            return Ok(ColumnRef { qualifier: Some(first), name });
        }
        self.no_path_step(&first)?;
        Ok(ColumnRef { qualifier: None, name: first })
    }

    /// Refuses `a.b.c` and `x['a']` / `x[0]` after a name.
    fn no_path_step(&self, so_far: &str) -> Result<(), Refusal> {
        let t = self.peek();
        if t.is(".") || t.is("[") {
            let msg = match self.dialect {
                Dialect::Sql => {
                    format!("Name a column as alias.column, not {so_far}.…: physical names belong in the data program.")
                }
                Dialect::Partiql => format!("Path steps are refused. Name a column as alias.column, not {so_far}…"),
            };
            return self.fail(t, Reason::PathStep, msg);
        }
        Ok(())
    }

    /// Refuses arithmetic or a comparison after a column or value.
    fn no_operator(&self) -> Result<(), Refusal> {
        let t = self.peek();
        if matches!(t.tok, Tok::Sym("+" | "-" | "*" | "/" | "||" | "=" | "<" | ">" | "<=" | ">=" | "<>" | "!="))
            || t.is_kw("COLLATE")
        {
            return self.fail(t, Reason::Expression, expression_message());
        }
        Ok(())
    }

    fn ident(&mut self) -> Result<String, Refusal> {
        self.ident_named("a name")
    }

    fn ident_named(&mut self, expected: &str) -> Result<String, Refusal> {
        match self.peek().tok.clone() {
            Tok::Ident { text, quoted } => {
                if !quoted && RESERVED.contains(&text.to_ascii_uppercase().as_str()) {
                    return self.refuse_here(expected);
                }
                self.bump();
                Ok(text)
            }
            _ => self.refuse_here(expected),
        }
    }
}

fn or_message() -> String {
    "OR is refused. Write one condition per column with IN, for example region IN ('North', 'East').".to_string()
}

fn expression_message() -> String {
    "Write plain columns only. A computed value, such as qty * unit_price, is a measure of the semantic model; \
     the visual adds SUM or AVG from there."
        .to_string()
}

fn bag_message() -> String {
    "Bag literals (<< … >>) are refused. Write IN ('a', 'b').".to_string()
}

fn struct_message() -> String {
    "Struct literals ({ … }) are refused. Name plain columns and compare them with values in quotes.".to_string()
}

fn at_message() -> String {
    "@ is refused. Name a column as alias.column.".to_string()
}
