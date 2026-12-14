// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Dataset tab** (spec 117 §7.4, R12, R17; T52), in place of the Query tab's text: a query is built as a data
//! and analytics tool builds a dataset. Its tables, each joined to the ones before it on pairs of columns (a table
//! added is joined on the columns it shares with them, keys first); its fields, ticked and shown under a name of the
//! developer's; its filters, a column and the values it keeps; and the first rows of a table, read by the IDE.
//!
//! The browser never holds a statement (operator rule, 2026-12-11): the IDE answers each query as its dataset, and
//! writes the dataset *Apply* sends as the query's text. The dataset is checked here with the grammar's own parts
//! ([`Dataset::query`]) and the catalog's ([`resolve`]), as Publish checks the text.

use std::collections::BTreeMap;

use cobolt_insight::dataset::{Dataset, DatasetColumn, DatasetField, DatasetFilter, DatasetJoin, DatasetTable, DatasetValue, JoinType};
use cobolt_insight::fields::{default_query, resolve, Catalog, FieldKind, QueryField};
use cobolt_insight::model::datasource::{Column, ColumnType};
use cobolt_insight::sql::{self, Columns, TableRef};
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::texts::Texts;
use crate::{esc, icons};

/// What the check of a dataset says.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub ok: bool,
    /// What is missing or wrong, in the dataset's terms; empty when it checks.
    pub message: String,
    pub fields: Vec<QueryField>,
}

/// Checks `ds`: its own parts, then its tables and fields against the catalog.
pub fn check(ds: &Dataset, catalog: &Catalog) -> Check {
    match ds.query().and_then(|q| resolve(&q, catalog).map_err(|e| e.message)) {
        Ok(fields) => Check { ok: true, message: String::new(), fields },
        Err(message) => Check { ok: false, message, fields: Vec::new() },
    }
}

/// The name a table's columns are known by in the dataset: its short name, else its own.
pub fn name_of(t: &DatasetTable) -> &str {
    t.alias.as_deref().unwrap_or(&t.table)
}

fn columns<'a>(catalog: &Catalog<'a>, table: &str) -> Vec<&'a Column> {
    catalog.source_of(table).map(|ds| ds.table.columns.iter().collect()).unwrap_or_default()
}

fn is_key(catalog: &Catalog, table: &str, column: &str) -> bool {
    catalog.source_of(table).is_some_and(|ds| ds.table.keys.iter().any(|k| k.eq_ignore_ascii_case(column)))
}

/// The dataset's table a column without a table is of: the first that has it.
fn owner<'d>(ds: &'d Dataset, catalog: &Catalog, column: &str) -> Option<&'d str> {
    ds.tables.iter().find(|t| columns(catalog, &t.table).iter().any(|c| c.name.eq_ignore_ascii_case(column))).map(name_of)
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether field `f` is column `column` of the table named `table`.
fn field_is(ds: &Dataset, catalog: &Catalog, f: &DatasetField, table: &str, column: &str) -> bool {
    match (&f.column, &f.table) {
        (Some(c), Some(t)) => same(c, column) && same(t, table),
        (Some(c), None) => same(c, column) && owner(ds, catalog, c).is_some_and(|o| same(o, table)),
        (None, Some(t)) => same(t, table),
        (None, None) => false,
    }
}

/// Whether the dataset keeps column `column` of the table named `table`.
pub fn ticked(ds: &Dataset, catalog: &Catalog, table: &str, column: &str) -> bool {
    ds.all || ds.fields.iter().any(|f| field_is(ds, catalog, f, table, column))
}

/// The dataset with every field it keeps listed one by one (no *every field*, no *every field of a table*), in the
/// order a query lists them.
fn expand(ds: &mut Dataset, catalog: &Catalog) {
    let every = |t: &DatasetTable| -> Vec<DatasetField> {
        columns(catalog, &t.table)
            .into_iter()
            .filter(|c| !c.hidden)
            .map(|c| DatasetField { table: Some(name_of(t).to_string()), column: Some(c.name.clone()), name: None })
            .collect()
    };
    let mut out: Vec<DatasetField> = Vec::new();
    if ds.all {
        for t in &ds.tables {
            out.extend(every(t));
        }
    } else {
        for f in &ds.fields {
            match (&f.column, &f.table) {
                (None, Some(name)) => {
                    if let Some(t) = ds.tables.iter().find(|t| same(name_of(t), name)) {
                        out.extend(every(t));
                    }
                }
                _ => out.push(f.clone()),
            }
        }
    }
    // A column kept twice (every field of a table, then one of them) is one field.
    let mut seen: Vec<(String, String)> = Vec::new();
    out.retain(|f| {
        let key = (f.table.clone().unwrap_or_default().to_ascii_lowercase(), f.column.clone().unwrap_or_default().to_ascii_lowercase());
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    ds.all = false;
    ds.fields = out;
}

/// How a table added to `ds` meets the tables before it: on the columns it shares with the first of them that shares
/// any, the keys of either table when there are such, else the first column shared. None shared: no pair yet, and the
/// check says to choose one.
fn suggest_join(ds: &Dataset, catalog: &Catalog, table: &str, name: &str) -> DatasetJoin {
    let mine = columns(catalog, table);
    for t in &ds.tables {
        let theirs = columns(catalog, &t.table);
        let shared: Vec<&str> = theirs.iter().filter(|c| mine.iter().any(|m| same(&m.name, &c.name))).map(|c| c.name.as_str()).collect();
        if shared.is_empty() {
            continue;
        }
        let keys: Vec<&str> = shared.iter().copied().filter(|c| is_key(catalog, &t.table, c) || is_key(catalog, table, c)).collect();
        let chosen = if keys.is_empty() { vec![shared[0]] } else { keys };
        let on = chosen
            .into_iter()
            .map(|c| [DatasetColumn { table: Some(name_of(t).to_string()), column: c.to_string() }, DatasetColumn { table: Some(name.to_string()), column: c.to_string() }])
            .collect();
        return DatasetJoin { kind: JoinType::Inner, on };
    }
    DatasetJoin { kind: JoinType::Inner, on: Vec::new() }
}

/// Each join's pairs with the tables before on the left and the joined table on the right, as the tab shows and
/// changes them (a stored query may name them the other way round: `c.cust_id = l.cust_id`).
fn orient(mut ds: Dataset, catalog: &Catalog) -> Dataset {
    for i in 1..ds.tables.len() {
        let me = name_of(&ds.tables[i]).to_string();
        // A column with no table is the joined table's when no table before it has one of that name.
        let before: Vec<String> = ds.tables[..i].iter().flat_map(|t| columns(catalog, &t.table)).map(|c| c.name.to_ascii_lowercase()).collect();
        let mine = |c: &DatasetColumn| match &c.table {
            Some(t) => same(t, &me),
            None => !before.contains(&c.column.to_ascii_lowercase()),
        };
        if let Some(j) = &mut ds.tables[i].join {
            for pair in &mut j.on {
                if mine(&pair[0]) && !mine(&pair[1]) {
                    pair.swap(0, 1);
                }
            }
        }
    }
    ds
}

/// A short name for another copy of `table` in `ds`: `table_2`, `table_3`…
fn free_name(ds: &Dataset, table: &str) -> Option<String> {
    let taken = |n: &str| ds.tables.iter().any(|t| same(name_of(t), n));
    if !taken(table) {
        return None;
    }
    (2..).map(|n| format!("{table}_{n}")).find(|n| !taken(n))
}

fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.') && digits.matches('.').count() <= 1 && !digits.starts_with('.') && !digits.ends_with('.')
}

/// The values typed for a filter on a column of type `ty`, separated by commas.
fn values_of(text: &str, ty: ColumnType) -> Result<Vec<DatasetValue>, String> {
    let mut out = Vec::new();
    for v in text.split(',').map(str::trim).filter(|v| !v.is_empty()) {
        out.push(match ty {
            ColumnType::Integer | ColumnType::Decimal if is_number(v) => DatasetValue::Number(v.to_string()),
            ColumnType::Integer | ColumnType::Decimal => return Err(format!("{v} is not a number.")),
            _ => DatasetValue::Text(v.to_string()),
        });
    }
    Ok(out)
}

fn values_text(values: &[DatasetValue]) -> String {
    values
        .iter()
        .map(|v| match v {
            DatasetValue::Text(s) | DatasetValue::Number(s) => s.as_str(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `name.column` → the table's name in the dataset and the column.
fn split_column(value: &str) -> Result<(&str, &str), String> {
    value.split_once('.').filter(|(t, c)| !t.is_empty() && !c.is_empty()).ok_or_else(|| format!("{value}: a table and a column"))
}

fn column_type(ds: &Dataset, catalog: &Catalog, table: &str, column: &str) -> Option<ColumnType> {
    let t = ds.tables.iter().find(|t| same(name_of(t), table))?;
    columns(catalog, &t.table).into_iter().find(|c| same(&c.name, column)).map(|c| c.kind)
}

/// One change made in the tab.
#[derive(Debug, Clone, Default)]
pub struct Edit<'a> {
    /// `add_table`, `remove_table`, `join_kind`, `join_col`, `add_pair`, `remove_pair`, `all`, `tick`, `label`,
    /// `add_filter`, `filter_values`, `remove_filter`.
    pub what: &'a str,
    pub value: &'a str,
    /// The table's, or the filter's, place.
    pub at: Option<usize>,
    /// A join's pair, and its side (0: the tables before, 1: the table joined).
    pub pair: Option<usize>,
    pub side: Option<usize>,
    pub checked: bool,
}

/// `ds` changed by `e`. Every change keeps a dataset the tab can show; whether it checks is [`check`]'s to say.
pub fn change(catalog: &Catalog, ds: Dataset, e: &Edit) -> Result<Dataset, String> {
    let mut ds = orient(ds, catalog);
    let at = || e.at.ok_or_else(|| format!("{}: which one", e.what));
    let table_at = |ds: &Dataset, i: usize| -> Result<(), String> {
        if i == 0 || i >= ds.tables.len() {
            Err(format!("{}: no joined table {i}", e.what))
        } else {
            Ok(())
        }
    };
    match e.what {
        "add_table" => {
            let source = catalog.source_of(e.value).ok_or_else(|| format!("{} is not a table of this project's data sources", e.value))?;
            let table = source.table.name.clone();
            let alias = free_name(&ds, &table);
            let name = alias.clone().unwrap_or_else(|| table.clone());
            let join = if ds.tables.is_empty() { None } else { Some(suggest_join(&ds, catalog, &table, &name)) };
            if !ds.all && !ds.fields.is_empty() {
                ds.fields.push(DatasetField { table: Some(name), column: None, name: None });
            } else if ds.tables.is_empty() {
                ds.all = true;
            }
            ds.tables.push(DatasetTable { table, alias, join });
        }
        "remove_table" => {
            let i = at()?;
            table_at(&ds, i)?;
            let name = name_of(&ds.tables[i]).to_string();
            ds.tables.remove(i);
            // What named it goes with it: its fields, its filters, the joins of later tables on it.
            ds.fields.retain(|f| !f.table.as_deref().is_some_and(|t| same(t, &name)));
            ds.filters.retain(|f| !f.column.table.as_deref().is_some_and(|t| same(t, &name)));
            for t in ds.tables.iter_mut().skip(1) {
                if let Some(j) = &mut t.join {
                    j.on.retain(|[a, b]| ![a, b].iter().any(|c| c.table.as_deref().is_some_and(|t| same(t, &name))));
                }
            }
            if !ds.all && ds.fields.is_empty() {
                ds.all = true;
            }
        }
        "join_kind" => {
            let i = at()?;
            table_at(&ds, i)?;
            let kind = match e.value {
                "inner" => JoinType::Inner,
                "left" => JoinType::Left,
                other => return Err(format!("{other}: inner or left")),
            };
            ds.tables[i].join.get_or_insert(DatasetJoin { kind, on: Vec::new() }).kind = kind;
        }
        "add_pair" => {
            let i = at()?;
            table_at(&ds, i)?;
            let first = name_of(&ds.tables[0]).to_string();
            let name = name_of(&ds.tables[i]).to_string();
            let a = columns(catalog, &ds.tables[0].table).first().map(|c| c.name.clone()).unwrap_or_default();
            let b = columns(catalog, &ds.tables[i].table).first().map(|c| c.name.clone()).unwrap_or_default();
            ds.tables[i]
                .join
                .get_or_insert(DatasetJoin { kind: JoinType::Inner, on: Vec::new() })
                .on
                .push([DatasetColumn { table: Some(first), column: a }, DatasetColumn { table: Some(name), column: b }]);
        }
        "remove_pair" | "join_col" => {
            let i = at()?;
            table_at(&ds, i)?;
            let p = e.pair.ok_or("which pair")?;
            let on = &mut ds.tables[i].join.as_mut().ok_or("the table has no join")?.on;
            if p >= on.len() {
                return Err(format!("no pair {p}"));
            }
            if e.what == "remove_pair" {
                on.remove(p);
            } else {
                let (table, column) = split_column(e.value)?;
                let side = e.side.filter(|s| *s < 2).ok_or("side: 0 or 1")?;
                on[p][side] = DatasetColumn { table: Some(table.to_string()), column: column.to_string() };
            }
        }
        "all" => {
            if e.checked {
                ds.all = true;
                ds.fields.clear();
            } else {
                // None kept is no dataset: unticking every field keeps the first.
                expand(&mut ds, catalog);
                ds.fields.truncate(1);
            }
        }
        "tick" => {
            let (table, column) = split_column(e.value)?;
            expand(&mut ds, catalog);
            let i = ds.fields.iter().position(|f| field_is(&ds, catalog, f, table, column));
            match (e.checked, i) {
                (true, None) => ds.fields.push(DatasetField { table: Some(table.to_string()), column: Some(column.to_string()), name: None }),
                (false, Some(i)) if ds.fields.len() > 1 => {
                    ds.fields.remove(i);
                }
                _ => {}
            }
        }
        "add_filter" => {
            let (table, column) = split_column(e.value)?;
            column_type(&ds, catalog, table, column).ok_or_else(|| format!("{table}.{column} is not a column of the dataset"))?;
            ds.filters.push(DatasetFilter { column: DatasetColumn { table: Some(table.to_string()), column: column.to_string() }, values: Vec::new(), list: false });
        }
        "filter_values" => {
            let i = at()?;
            let f = ds.filters.get(i).ok_or_else(|| format!("no filter {i}"))?;
            let table = f.column.table.clone().or_else(|| owner(&ds, catalog, &f.column.column).map(str::to_string)).unwrap_or_default();
            let ty = column_type(&ds, catalog, &table, &f.column.column).unwrap_or(ColumnType::Text);
            let values = values_of(e.value, ty)?;
            let f = &mut ds.filters[i];
            f.list = f.list && values.len() == 1;
            f.values = values;
        }
        "remove_filter" => {
            let i = at()?;
            if i >= ds.filters.len() {
                return Err(format!("no filter {i}"));
            }
            ds.filters.remove(i);
        }
        other => return Err(format!("the Dataset tab changes no {other}")),
    }
    Ok(ds)
}

/// The label a kept field is shown under, `label` (empty: the column's own, or the model's).
pub fn relabel(catalog: &Catalog, mut ds: Dataset, column: &str, label: &str) -> Result<Dataset, String> {
    let (table, column) = split_column(column)?;
    expand(&mut ds, catalog);
    let i = ds.fields.iter().position(|f| field_is(&ds, catalog, f, table, column)).ok_or_else(|| format!("{table}.{column} is not kept"))?;
    let label = label.trim();
    ds.fields[i].name = (!label.is_empty()).then(|| label.to_string());
    Ok(ds)
}

/// The dataset query `id` holds, or why the Studio cannot show it as one.
pub fn of_query<'a>(doc: &'a Doc, id: &str) -> Result<&'a Dataset, String> {
    if let Some(problem) = doc.query_problems.get(id) {
        return Err(problem.clone());
    }
    let q = doc.insight.queries.iter().find(|q| q.id == id).ok_or_else(|| format!("the insight has no query {id}"))?;
    q.dataset.as_ref().ok_or_else(|| format!("the query {} came with no dataset", q.name))
}

/// Each column of the table named `name` (a `table` of the catalog), as a field the model types: by its column.
fn typed(catalog: &Catalog, table: &str, name: &str) -> BTreeMap<String, QueryField> {
    let q = sql::Query { columns: Columns::All, from: TableRef { table: table.to_string(), alias: Some(name.to_string()) }, joins: Vec::new(), filter: Vec::new() };
    resolve(&q, catalog).map(|fs| fs.into_iter().map(|f| (f.column.to_ascii_lowercase(), f)).collect()).unwrap_or_default()
}

fn kind_of(f: Option<&QueryField>, key: bool, t: &Texts) -> (&'static str, &'static str, &'static str) {
    match f.map(|f| f.kind) {
        _ if key => ("keyf", "key", t.key),
        Some(FieldKind::Measure(_)) => ("meaf", "measure", t.measure),
        _ => ("dimf", "dim", t.dimension),
    }
}

/// A `<select>` of columns, `tables` the dataset's tables to offer, `chosen` the one selected (`name.column`).
fn column_select(catalog: &Catalog, tables: &[DatasetTable], attrs: &str, chosen: Option<&str>, first: Option<&str>, disabled: &str) -> String {
    let mut out = format!("<select {attrs}{disabled}>");
    if let Some(f) = first {
        out.push_str(&format!("<option value=\"\">{}</option>", esc(f)));
    }
    for t in tables {
        let name = name_of(t);
        for c in columns(catalog, &t.table) {
            let v = format!("{name}.{}", c.name);
            let on = chosen.is_some_and(|ch| same(ch, &v));
            out.push_str(&format!("<option value=\"{}\"{}>{}</option>", esc(&v), if on { " selected" } else { "" }, esc(&v)));
        }
    }
    out.push_str("</select>");
    out
}

fn column_value(ds: &Dataset, catalog: &Catalog, c: &DatasetColumn) -> String {
    let table = c.table.clone().or_else(|| owner(ds, catalog, &c.column).map(str::to_string)).unwrap_or_default();
    format!("{table}.{}", c.column)
}

fn x_button(what: &str, at: usize, pair: Option<usize>, t: &Texts, disabled: &str) -> String {
    let pair = pair.map(|p| format!(" data-pair=\"{p}\"")).unwrap_or_default();
    let label = esc(t.remove);
    let icon = icons::icon("close");
    format!("<button type=\"button\" class=\"ib ds-x\" data-ds=\"{what}\" data-at=\"{at}\"{pair} title=\"{label}\" aria-label=\"{label}\"{disabled}>{icon}</button>")
}

/// The tab for query `query_id` (the first when it is not found): `draft` the dataset being changed, else the
/// query's own; `preview` the table whose first rows show (the first table when unset), `sample` those rows as the
/// IDE answered them, by table (`{"columns", "rows"}` or `{"error"}`; unset or null while they are read).
pub fn tab(doc: &Doc, query_id: Option<&str>, draft: Option<&Dataset>, preview: Option<&str>, samples: Option<&Value>, t: &Texts) -> String {
    let Some(q) = query_id.and_then(|id| doc.insight.queries.iter().find(|q| q.id == id)).or_else(|| doc.insight.queries.first()) else {
        return format!("<p class=\"empty\">{}</p>", esc(t.no_queries));
    };
    let mut out = String::from("<div class=\"query-head\"><label>");
    out.push_str(&esc(t.query));
    out.push_str(" <select data-role=\"query\">");
    for other in &doc.insight.queries {
        out.push_str(&format!("<option value=\"{}\"{}>{}</option>", esc(&other.id), if other.id == q.id { " selected" } else { "" }, esc(&other.name)));
    }
    out.push_str("</select></label></div>");
    let saved = match of_query(doc, &q.id) {
        Ok(ds) => ds,
        Err(problem) => return out + &format!("<p class=\"problem\">{}</p>", esc(&t.unreadable.replacen("{}", &problem, 1))),
    };
    let catalog = match doc.catalog() {
        Ok(c) => c,
        Err(e) => return out + &format!("<p class=\"problem\">{}</p>", esc(&e)),
    };
    let ds = draft.unwrap_or(saved);
    let changed = ds != saved;
    let disabled = if doc.read_only.is_some() { " disabled" } else { "" };

    // The tables, each with how it meets the ones before it.
    out.push_str(&format!("<h3>{}</h3><ol class=\"ds-tables\">", esc(t.ds_tables)));
    let oriented = orient(ds.clone(), &catalog);
    let shown = preview.and_then(|p| ds.tables.iter().find(|x| same(&x.table, p))).or(ds.tables.first()).map(|x| x.table.clone());
    for (i, table) in ds.tables.iter().enumerate() {
        let name = name_of(table);
        let on = shown.as_deref() == Some(table.table.as_str());
        let tag = if name == table.table { String::new() } else { format!(" <small>{}</small>", esc(name)) };
        out.push_str(&format!(
            "<li class=\"ds-table{}\"><div class=\"ds-trow\"><button type=\"button\" class=\"ds-tname\" data-preview=\"{}\" aria-pressed=\"{on}\" title=\"{}\">{}<span>{}</span>{tag}</button>",
            if on { " on" } else { "" },
            esc(&table.table),
            esc(&t.ds_preview.replacen("{}", &table.table, 1)),
            icons::icon("data"),
            esc(&table.table),
        ));
        if i > 0 {
            out.push_str(&x_button("remove_table", i, None, t, disabled));
        }
        out.push_str("</div>");
        if i > 0 {
            let join = oriented.tables[i].join.clone().unwrap_or(DatasetJoin { kind: JoinType::Inner, on: Vec::new() });
            out.push_str(&format!(
                "<div class=\"ds-join\"><select data-ds=\"join_kind\" data-at=\"{i}\" aria-label=\"{}\"{disabled}><option value=\"inner\"{}>{}</option><option value=\"left\"{}>{}</option></select> <span class=\"muted\">{}</span>",
                esc(t.join_inner),
                if join.kind == JoinType::Inner { " selected" } else { "" },
                esc(t.join_inner),
                if join.kind == JoinType::Left { " selected" } else { "" },
                esc(t.join_left),
                esc(t.join_on),
            ));
            for (p, [a, b]) in join.on.iter().enumerate() {
                out.push_str("<div class=\"ds-pair\">");
                out.push_str(&column_select(&catalog, &ds.tables[..i], &format!("data-ds=\"join_col\" data-at=\"{i}\" data-pair=\"{p}\" data-side=\"0\""), Some(&column_value(ds, &catalog, a)), None, disabled));
                out.push_str("<span class=\"eq\">=</span>");
                out.push_str(&column_select(&catalog, &ds.tables[i..=i], &format!("data-ds=\"join_col\" data-at=\"{i}\" data-pair=\"{p}\" data-side=\"1\""), Some(&column_value(ds, &catalog, b)), None, disabled));
                out.push_str(&x_button("remove_pair", i, Some(p), t, disabled));
                out.push_str("</div>");
            }
            out.push_str(&format!("<button type=\"button\" class=\"btn sm\" data-ds=\"add_pair\" data-at=\"{i}\"{disabled}>{}{}</button></div>", icons::icon("plus"), esc(t.add_pair)));
        }
        out.push_str("</li>");
    }
    out.push_str("</ol>");
    out.push_str(&format!("<select class=\"ds-add\" data-ds=\"add_table\" aria-label=\"{0}\"{disabled}><option value=\"\">{0}</option>", esc(t.add_table)));
    for s in catalog.sources() {
        out.push_str(&format!("<option value=\"{}\">{} · {}</option>", esc(&s.table.name), esc(&s.table.name), esc(&s.name)));
    }
    out.push_str("</select>");

    // The fields: every column of every table, the kept ones ticked, each under the name it is shown by.
    out.push_str(&format!(
        "<h3>{}</h3><label class=\"ds-all\"><input type=\"checkbox\" data-ds=\"all\"{}{disabled}> {}</label><ul class=\"flds ds-fields\">",
        esc(t.ds_fields),
        if ds.all { " checked" } else { "" },
        esc(t.every_field)
    ));
    for table in &ds.tables {
        let name = name_of(table);
        let typed = typed(&catalog, &table.table, name);
        for c in columns(&catalog, &table.table).into_iter().filter(|c| !c.hidden) {
            let f = typed.get(&c.name.to_ascii_lowercase());
            let (class, icon, kind) = kind_of(f, is_key(&catalog, &table.table, &c.name), t);
            let on = ticked(ds, &catalog, name, &c.name);
            let v = format!("{name}.{}", c.name);
            let label = ds.fields.iter().find(|x| field_is(ds, &catalog, x, name, &c.name)).and_then(|x| x.name.clone()).unwrap_or_default();
            let default = f.map_or(c.name.clone(), |f| f.label.clone());
            out.push_str(&format!(
                "<li class=\"fld {class}{}\" title=\"{}\"><label class=\"ds-tick\"><input type=\"checkbox\" data-ds=\"tick\" data-col=\"{}\"{}{disabled}>{}<span class=\"fl\">{}</span><small>{}</small></label>",
                if on { "" } else { " off" },
                esc(&format!("{kind} · {v}")),
                esc(&v),
                if on { " checked" } else { "" },
                icons::icon(icon),
                esc(&c.name),
                esc(name),
            ));
            if on {
                out.push_str(&format!(
                    "<input type=\"text\" class=\"ds-label\" data-ds=\"label\" data-col=\"{}\" value=\"{}\" placeholder=\"{}\" aria-label=\"{}\" title=\"{}\"{disabled}>",
                    esc(&v),
                    esc(&label),
                    esc(&default),
                    esc(t.rename),
                    esc(t.rename)
                ));
            }
            out.push_str("</li>");
        }
    }
    out.push_str("</ul>");

    // The filters.
    out.push_str(&format!("<h3>{}</h3><ul class=\"ds-filters\">", esc(t.ds_filters)));
    for (i, f) in ds.filters.iter().enumerate() {
        let column = esc(&column_value(ds, &catalog, &f.column));
        let values = esc(&values_text(&f.values));
        let hint = esc(t.filter_values);
        let x = x_button("remove_filter", i, None, t, disabled);
        out.push_str(&format!(
            "<li><span class=\"ds-fcol\">{column}</span><span class=\"eq\">=</span><input type=\"text\" data-ds=\"filter_values\" data-at=\"{i}\" value=\"{values}\" placeholder=\"{hint}\" aria-label=\"{hint}\"{disabled}>{x}</li>"
        ));
    }
    out.push_str("</ul>");
    out.push_str(&column_select(&catalog, &ds.tables, "class=\"ds-add\" data-ds=\"add_filter\"", None, Some(t.add_filter), disabled));

    // The check, Apply, and what it gives.
    let c = check(ds, &catalog);
    out.push_str(&format!(
        "<p class=\"diag {}\" role=\"status\">{}</p>",
        if c.ok { "ok" } else { "bad" },
        esc(&if c.ok { t.query_ok.replacen("{}", &c.fields.len().to_string(), 1) } else { c.message.clone() })
    ));
    if doc.read_only.is_none() {
        out.push_str(&format!(
            "<p class=\"ds-actions\"><button type=\"button\" data-action=\"apply\"{}>{}</button> <button type=\"button\" class=\"btn sm\" data-action=\"discard\"{}>{}</button></p>",
            if c.ok && changed { "" } else { " disabled" },
            esc(t.apply),
            if changed { "" } else { " disabled" },
            esc(t.discard)
        ));
    }
    if changed {
        out.push_str(&format!("<p class=\"muted pending\">{}</p>", esc(t.apply_to_see)));
    }
    if c.ok {
        out.push_str("<div class=\"chips\">");
        for f in &c.fields {
            let (class, kind) = match f.kind {
                FieldKind::Measure(_) => ("measure", t.measure),
                FieldKind::Dimension => ("dimension", t.dimension),
            };
            out.push_str(&format!("<span class=\"chip {class}\" title=\"{}\">{}</span>", esc(&format!("{kind} · {}", f.name)), esc(&f.label)));
        }
        out.push_str("</div>");
    }

    // The first rows of the table shown.
    if let Some(table) = shown {
        out.push_str(&format!("<h3>{}</h3><div class=\"ds-preview\" data-sample=\"{}\">", esc(&t.ds_preview.replacen("{}", &table, 1)), esc(&table)));
        match samples.and_then(|m| m.get(&table)).filter(|s| !s.is_null()) {
            None => out.push_str(&format!("<p class=\"muted\">{}</p>", esc(t.preview_loading))),
            Some(s) if s.get("error").is_some() => out.push_str(&format!("<p class=\"problem\">{}</p>", esc(s["error"].as_str().unwrap_or_default()))),
            Some(s) => out.push_str(&grid(s)),
        }
        out.push_str("</div>");
    }
    out
}

/// The sample's rows as a table.
fn grid(s: &Value) -> String {
    let cell = |v: &Value| -> String {
        match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }
    };
    let mut out = String::from("<div class=\"ds-grid\"><table><thead><tr>");
    for c in s["columns"].as_array().into_iter().flatten() {
        out.push_str(&format!("<th>{}</th>", esc(&cell(c))));
    }
    out.push_str("</tr></thead><tbody>");
    for r in s["rows"].as_array().into_iter().flatten() {
        out.push_str("<tr>");
        for v in r.as_array().into_iter().flatten() {
            out.push_str(&format!("<td>{}</td>", esc(&cell(v))));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    out
}

/// The patch that saves `ds` as query `id`'s dataset. The IDE writes it as the query's text.
pub fn patch(doc: &Doc, id: &str, ds: &Dataset) -> Result<Value, String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let i = doc.insight.queries.iter().position(|q| q.id == id).ok_or("no such query")?;
    let value = serde_json::to_value(ds).map_err(|e| e.to_string())?;
    Ok(json!([
        {"op": "test", "path": format!("/queries/{i}/id"), "value": id},
        {"op": "add", "path": format!("/queries/{i}/dataset"), "value": value},
    ]))
}

/// A new dataset on `table`: every field of it. A dataset that is just that already is the one answered, as visuals
/// dropped on one source share it. Answers the patch (empty when it is there already) and the dataset's query id.
pub fn new_dataset(doc: &Doc, table: &str) -> Result<(Value, String), String> {
    if let Some(why) = &doc.read_only {
        return Err(why.clone());
    }
    let catalog = doc.catalog()?;
    let source = catalog.source_of(table).ok_or_else(|| format!("{table} is not a table of this project's data sources"))?;
    let mut insight = doc.insight.clone();
    let before = insight.queries.len();
    let id = default_query(&mut insight, source);
    let patch = match (insight.queries.len() > before, before) {
        (false, _) => json!([]),
        (true, 0) => json!([{"op": "add", "path": "/queries", "value": [insight.queries[before]]}]),
        (true, _) => json!([{"op": "add", "path": "/queries/-", "value": insight.queries[before]}]),
    };
    Ok((patch, id))
}
