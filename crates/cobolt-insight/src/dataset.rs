// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Datasets** (spec 117 T52): a query as a data tool shows it, never as a statement.
//!
//! The grammar of §7.4 is exactly what QuickSight's dataset editor draws: the tables (the first is FROM, each
//! other one joined, inner or left, on pairs of key columns), the fields picked from them with their names, and a
//! fixed filter of values. A [`Dataset`] is that, by name, and maps to the parsed [`sql::Query`] and back with
//! nothing lost ([`Dataset::of`], [`Dataset::query`]).
//!
//! A query is stored as text in `insight.cins`, which only the IDE and the Backend read. The Studio in the browser
//! reads and writes datasets (operator rule, 2026-12-11: no SQL or PartiQL in the frontend): the IDE answers each
//! query's dataset in place of its text, and turns a dataset the Studio sends into text before it is stored
//! ([`Dataset::text`]).

use serde::{Deserialize, Serialize};

use crate::sql::{self, ColumnRef, Columns, Join, JoinKind, Literal, Predicate, SelectItem, TableRef};

/// A query, by name: what it reads, how its tables meet, what it keeps and which rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    /// The tables, in order: the first is the one every other is joined to.
    pub tables: Vec<DatasetTable>,
    /// Every field of every table (`SELECT *`); `fields` is then empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<DatasetField>,
    /// The rows kept: every filter holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<DatasetFilter>,
}

/// One table of a dataset: a logical table of the project's data sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetTable {
    /// The logical table (`ledger`).
    pub table: String,
    /// The short name its fields are named by (`l`); unset, the table's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// How it meets the tables before it; unset for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<DatasetJoin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JoinType {
    /// Only rows that meet.
    Inner,
    /// Every row of the tables before, met or not.
    Left,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetJoin {
    #[serde(rename = "type")]
    pub kind: JoinType,
    /// The columns that must be equal, at least one pair.
    pub on: Vec<[DatasetColumn; 2]>,
}

/// A column, by the table it is of (its alias or name; unset when only one table could have it) and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetColumn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub column: String,
}

/// A field the dataset keeps: a column, with the name the insight knows it by; or every column of one table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetField {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// Unset: every column of `table`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// The field's name, when it is not the column's.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "as")]
    pub name: Option<String>,
}

/// The rows kept: the column holds one of `values` (one value: equal to it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetFilter {
    #[serde(flatten)]
    pub column: DatasetColumn,
    pub values: Vec<DatasetValue>,
    /// Written as `IN (…)` even with one value; kept so a stored query reads back as it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub list: bool,
}

/// A value of a filter: text, or a number as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DatasetValue {
    Text(String),
    Number(String),
}

fn column_of(c: &ColumnRef) -> DatasetColumn {
    DatasetColumn { table: c.qualifier.clone(), column: c.name.clone() }
}

fn column_ref(c: &DatasetColumn) -> ColumnRef {
    ColumnRef { qualifier: c.table.clone(), name: c.column.clone() }
}

fn value_of(l: &Literal) -> DatasetValue {
    match l {
        Literal::Text(s) => DatasetValue::Text(s.clone()),
        Literal::Number(s) => DatasetValue::Number(s.clone()),
    }
}

fn literal(v: &DatasetValue) -> Literal {
    match v {
        DatasetValue::Text(s) => Literal::Text(s.clone()),
        DatasetValue::Number(s) => Literal::Number(s.clone()),
    }
}

impl Dataset {
    /// The dataset a parsed query is.
    pub fn of(q: &sql::Query) -> Dataset {
        let mut tables = vec![DatasetTable { table: q.from.table.clone(), alias: q.from.alias.clone(), join: None }];
        for j in &q.joins {
            let kind = match j.kind {
                JoinKind::Inner => JoinType::Inner,
                JoinKind::Left => JoinType::Left,
            };
            let on = j.on.iter().map(|(a, b)| [column_of(a), column_of(b)]).collect();
            tables.push(DatasetTable { table: j.table.table.clone(), alias: j.table.alias.clone(), join: Some(DatasetJoin { kind, on }) });
        }
        let (all, fields) = match &q.columns {
            Columns::All => (true, Vec::new()),
            Columns::Items(items) => (
                false,
                items
                    .iter()
                    .map(|i| match i {
                        SelectItem::Column { column, name } => DatasetField { table: column.qualifier.clone(), column: Some(column.name.clone()), name: name.clone() },
                        SelectItem::AllOf(alias) => DatasetField { table: Some(alias.clone()), column: None, name: None },
                    })
                    .collect(),
            ),
        };
        let filters = q
            .filter
            .iter()
            .map(|p| match p {
                Predicate::Eq(c, v) => DatasetFilter { column: column_of(c), values: vec![value_of(v)], list: false },
                Predicate::In(c, vs) => DatasetFilter { column: column_of(c), values: vs.iter().map(value_of).collect(), list: true },
                Predicate::AtLeast(..) | Predicate::AtMost(..) => unreachable!("a query's grammar has = and IN only"),
            })
            .collect();
        Dataset { tables, all, fields, filters }
    }

    /// The query this dataset is, or what stops it being one. What it says is about the dataset's own parts (a
    /// table, a join, a field), never about a statement.
    pub fn query(&self) -> Result<sql::Query, String> {
        let Some((first, rest)) = self.tables.split_first() else { return Err("A dataset reads at least one table.".into()) };
        if first.join.is_some() {
            return Err(format!("The first table, {}, is the one the others are joined to: it has no join of its own.", first.table));
        }
        let mut names: Vec<&str> = Vec::new();
        for t in &self.tables {
            let name = t.alias.as_deref().unwrap_or(&t.table);
            if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                return Err(format!("Two tables are named {name}: give one of them another short name."));
            }
            names.push(name);
        }
        let mut joins = Vec::new();
        for t in rest {
            let Some(j) = &t.join else { return Err(format!("{} is not joined: choose the columns it meets the tables before it on.", t.table)) };
            if j.on.is_empty() {
                return Err(format!("{} is joined on no column: choose at least one pair of columns that must be equal.", t.table));
            }
            let kind = match j.kind {
                JoinType::Inner => JoinKind::Inner,
                JoinType::Left => JoinKind::Left,
            };
            joins.push(Join { kind, table: TableRef { table: t.table.clone(), alias: t.alias.clone() }, on: j.on.iter().map(|[a, b]| (column_ref(a), column_ref(b))).collect() });
        }
        let columns = if self.all {
            if !self.fields.is_empty() {
                return Err("A dataset that keeps every field lists none.".into());
            }
            Columns::All
        } else {
            if self.fields.is_empty() {
                return Err("A dataset keeps at least one field.".into());
            }
            let mut items = Vec::new();
            for f in &self.fields {
                items.push(match (&f.column, &f.table) {
                    (Some(c), _) => SelectItem::Column { column: ColumnRef { qualifier: f.table.clone(), name: c.clone() }, name: f.name.clone() },
                    (None, Some(t)) if f.name.is_none() => SelectItem::AllOf(t.clone()),
                    (None, Some(t)) => return Err(format!("Every field of {t} cannot have one name.")),
                    (None, None) => return Err("A field names its column.".into()),
                });
            }
            Columns::Items(items)
        };
        let mut filter = Vec::new();
        for f in &self.filters {
            let column = column_ref(&f.column);
            filter.push(match f.values.as_slice() {
                [] => return Err(format!("The filter on {} keeps no value: give it one, or remove it.", f.column.column)),
                [one] if !f.list => Predicate::Eq(column, literal(one)),
                many => Predicate::In(column, many.iter().map(literal).collect()),
            });
        }
        Ok(sql::Query { columns, from: TableRef { table: first.table.clone(), alias: first.alias.clone() }, joins, filter })
    }

    /// The text the query is stored as, in `dialect`: what the IDE writes in `insight.cins` for a dataset the Studio
    /// sends. It parses back to [`Dataset::query`]'s value, or this answers why not.
    pub fn text(&self, dialect: sql::Dialect) -> Result<String, String> {
        let q = self.query()?;
        let text = q.to_string();
        let text = if dialect == sql::Dialect::Sql { text } else { sql::switch(&text, sql::Dialect::Sql, dialect).map_err(|r| r.message)? };
        match sql::parse(&text, dialect) {
            Ok(back) if back == q => Ok(text),
            Ok(_) => Err("The dataset does not read back as it was written.".into()),
            Err(r) => Err(r.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sql::Dialect;

    const QUERIES: &[&str] = &[
        "SELECT * FROM ledger",
        "SELECT l.month, l.revenue AS rev, c.* FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id",
        "SELECT l.month, t.target FROM ledger l LEFT JOIN targets t ON t.region = l.region AND t.month = l.month WHERE l.channel IN ('web') AND l.year = 2026",
        "SELECT month FROM ledger WHERE channel = 'store'",
    ];

    /// Every query of the grammar is a dataset, and the dataset prints back to the same query, in both languages.
    #[test]
    fn a_query_is_a_dataset_and_back_with_nothing_lost() {
        for text in QUERIES {
            for dialect in [Dialect::Sql, Dialect::Partiql] {
                let q = sql::parse(text, dialect).unwrap();
                let ds = Dataset::of(&q);
                assert_eq!(ds.query().unwrap(), q, "{text}");
                let stored = ds.text(dialect).unwrap();
                assert_eq!(sql::parse(&stored, dialect).unwrap(), q, "{stored}");
                // And through JSON, as the Studio holds it.
                let json = serde_json::to_string(&ds).unwrap();
                assert!(!json.contains("SELECT") && !json.contains("JOIN"), "a dataset carries no statement: {json}");
                assert_eq!(serde_json::from_str::<Dataset>(&json).unwrap(), ds);
            }
        }
    }

    /// What the Studio sends: tables, a join, fields; what stops a dataset says which part.
    #[test]
    fn a_dataset_from_the_studio_becomes_text_or_says_what_is_missing() {
        let ds: Dataset = serde_json::from_value(serde_json::json!({
            "tables": [
                {"table": "ledger", "alias": "l"},
                {"table": "customers", "alias": "c", "join": {"type": "left", "on": [[{"table": "c", "column": "cust_id"}, {"table": "l", "column": "cust_id"}]]}}
            ],
            "fields": [{"table": "l", "column": "revenue"}, {"table": "c", "column": "region", "as": "area"}],
            "filters": [{"table": "c", "column": "segment", "values": [{"text": "SMB"}, {"text": "Enterprise"}]}]
        }))
        .unwrap();
        assert_eq!(
            ds.text(Dialect::Sql).unwrap(),
            sql::parse("SELECT l.revenue, c.region AS area FROM ledger AS l LEFT JOIN customers AS c ON c.cust_id = l.cust_id WHERE c.segment IN ('SMB', 'Enterprise')", Dialect::Sql)
                .unwrap()
                .to_string()
        );
        let mut no_join = ds.clone();
        no_join.tables[1].join = None;
        assert!(no_join.query().unwrap_err().contains("customers is not joined"));
        let mut same = ds.clone();
        same.tables[1].alias = Some("l".into());
        assert!(same.query().unwrap_err().contains("Two tables are named l"));
        let mut none = ds.clone();
        none.fields.clear();
        assert!(none.query().unwrap_err().contains("at least one field"));
        let mut empty = ds;
        empty.filters[0].values.clear();
        assert!(empty.query().unwrap_err().contains("keeps no value"));
    }
}
