// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Rows added up by the database (spec 117 §7.3): a statement that groups a large table asks its SQL data program for
//! groups of rows instead of the rows.
//!
//! The database groups by every column the answer needs row by row (the statement's groups, its filters, a join's keys,
//! whatever a query's step computes with), so its groups are at least as fine as the answer's. A column that is only
//! added up comes as what a group holds of it: how many values, their sum, the lowest and the highest. The runner then
//! does what it always does, a group standing for its rows ([`Fold`]): it filters, joins and groups again. So the
//! answer is the one the rows would give, whatever the database left to the runner.
//!
//! One source of a statement is asked this way, the one with the most columns to add up; the others hand their rows.
//! Nothing is asked this way when a value the answer adds up is itself computed from several columns: the groups
//! would be as many as the rows.

use std::collections::BTreeMap;

use crate::decimal::{Dec, MAX_SCALE};
use crate::flow::check::{fields_layout, join_layout, Side};
use crate::flow::{Curated, Node};

/// The values a row of groups has of a number: how many, their sum, the lowest, the highest, and the mark that says how
/// to read the sum ([`Cell::number`]).
pub const NUMBER_CELLS: usize = 5;
/// The most values one row of a data program has: the entries of `INCLUDE SQLDA`.
const MAX_CELLS: usize = 100;
/// `IR-GROUP (1)` of a request whose rows are all one group.
pub const ONE_GROUP: &str = "*";
/// The digits a floating-point number keeps.
const DOUBLE_DIGITS: i32 = 15;

/// How a data program is asked for groups: `IR-GROUP-COUNT` and `IR-GROUP`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grouping {
    /// The columns whose values make a group, of the request's fields. None: every row is of one group.
    pub by: Vec<String>,
    /// For each of the request's fields, whether it is a number.
    pub numbers: Vec<bool>,
}

impl Grouping {
    /// The values of field `i` in a row of groups.
    fn cells(&self, fields: &[String], i: usize) -> usize {
        if !self.by.contains(&fields[i]) && self.numbers[i] {
            NUMBER_CELLS
        } else {
            1
        }
    }

    /// The values of a row of groups: each field's, then how many rows the group has. More than a row's of one value
    /// for each field, so a row says which it is.
    pub fn width(&self, fields: &[String]) -> usize {
        (0..fields.len()).map(|i| self.cells(fields, i)).sum::<usize>() + 1
    }
}

/// What a statement needs of a column, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Use {
    /// How many values it has.
    Counted,
    /// Its sum, average, lowest or highest.
    Added,
    /// Its value in each row.
    Read,
    /// Its value in each row, to compute one that is added up.
    Computed,
}

impl Use {
    /// What is needed of the columns a value is computed from.
    fn behind(self) -> Use {
        match self {
            Use::Counted | Use::Read => Use::Read,
            Use::Added | Use::Computed => Use::Computed,
        }
    }
}

/// What is needed of a table's columns, by name.
pub(crate) type Uses = BTreeMap<String, Use>;

pub(crate) fn note(uses: &mut Uses, column: &str, what: Use) {
    let had = uses.entry(column.to_string()).or_insert(what);
    *had = (*had).max(what);
}

/// The one source of a plan that is asked for groups.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grouped {
    /// Its request.
    pub request: usize,
    /// The table of the statement it feeds.
    pub table: usize,
    /// Its Source step, for a table that is a query.
    pub step: Option<String>,
    /// For each field the statement needs of the table, the request's field that is added up for it. `None`: the field
    /// has its value in every row.
    pub added: Vec<Option<usize>>,
}

/// What a query needs of its Source steps to give some of its fields.
#[derive(Debug, Default)]
pub(crate) struct Needs {
    /// By step, then by column.
    pub steps: BTreeMap<String, Uses>,
    /// The Source step and column each field comes from unchanged, for the fields only counted or added up.
    pub from: BTreeMap<String, (String, String)>,
}

impl Curated {
    /// What the query needs of its Source steps to give `fields`.
    pub(crate) fn needs(&self, fields: &Uses) -> Needs {
        let mut needs = Needs::default();
        let Some(Node::Output { inputs, .. }) = self.analysis.output.as_deref().and_then(|id| self.flow.node(id)) else { return needs };
        // What its steps read whatever is asked of them: a filter's columns, a join's keys.
        let mut stack = vec![inputs[0].as_str()];
        while let Some(id) = stack.pop() {
            let Some(node) = self.flow.node(id) else { continue };
            stack.extend(node.inputs().iter().map(String::as_str));
            match node {
                Node::Filter { inputs, formula, .. } => {
                    for c in self.columns_of(formula) {
                        self.need(&inputs[0], &c, Use::Read, &mut needs);
                    }
                }
                Node::Join { inputs, on, .. } => {
                    for (l, r) in on {
                        self.need(&inputs[0], l, Use::Read, &mut needs);
                        self.need(&inputs[1], r, Use::Read, &mut needs);
                    }
                }
                _ => {}
            }
        }
        for (name, what) in fields {
            let Some(f) = self.field(name) else { continue };
            if let Some(from) = self.need(&inputs[0], &f.column, *what, &mut needs) {
                if *what < Use::Read {
                    needs.from.insert(name.clone(), from);
                }
            }
        }
        needs
    }

    /// The columns a formula of the query reads.
    fn columns_of(&self, formula: &str) -> Vec<String> {
        crate::flow::run::parsed(&self.flow, formula).map(|e| crate::formula::columns_used(&e)).unwrap_or_default()
    }

    /// Notes what the step `id` needs to give `column`, and answers the Source step and column that gives it unchanged.
    fn need(&self, id: &str, column: &str, what: Use, needs: &mut Needs) -> Option<(String, String)> {
        let node = self.flow.node(id)?;
        match node {
            Node::Source { .. } => {
                let name = &self.analysis.schema(id)?.iter().find(|c| c.name.eq_ignore_ascii_case(column))?.name;
                note(needs.steps.entry(id.to_string()).or_default(), name, what);
                Some((id.to_string(), name.clone()))
            }
            Node::Filter { inputs, .. } => self.need(&inputs[0], column, what, needs),
            Node::Calculate { inputs, columns, .. } => self.need_made(&inputs[0], columns, column, what, needs),
            Node::Fields { inputs, columns, .. } => {
                let input = self.analysis.schema(&inputs[0])?;
                let (k, made) = fields_layout(columns, input).into_iter().find(|(_, c)| c.name.eq_ignore_ascii_case(column))?;
                if made.ty == input[k].ty {
                    return self.need(&inputs[0], &input[k].name, what, needs);
                }
                self.need(&inputs[0], &input[k].name, what.behind(), needs);
                None
            }
            Node::Enrich { inputs, map, add, .. } => {
                if !add.keys().any(|k| k.eq_ignore_ascii_case(column)) {
                    return self.need(&inputs[0], column, what, needs);
                }
                for c in map.values() {
                    self.need(&inputs[0], c, what.behind(), needs);
                }
                None
            }
            Node::Join { inputs, on, .. } => {
                let (l, r) = (self.analysis.schema(&inputs[0])?, self.analysis.schema(&inputs[1])?);
                let pairs: Vec<(usize, usize)> = on.iter().filter_map(|(a, b)| Some((l.iter().position(|c| c.name == *a)?, r.iter().position(|c| c.name == *b)?))).collect();
                match join_layout(l, r, &pairs).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(column))?.1 {
                    Side::Left(i) => self.need(&inputs[0], &l[i].name, what, needs),
                    Side::Right(j) => self.need(&inputs[1], &r[j].name, what, needs),
                    Side::Key(i, j) => {
                        self.need(&inputs[0], &l[i].name, Use::Read, needs);
                        self.need(&inputs[1], &r[j].name, Use::Read, needs);
                        None
                    }
                }
            }
            // No source behind these is asked for groups ([`Curated::row_by_row`]).
            Node::Union { .. } | Node::Aggregate { .. } | Node::Output { .. } => None,
        }
    }

    /// [`Curated::need`] of a Calculate step's `column`, as the first of its `columns` leave it.
    fn need_made(&self, input: &str, columns: &[crate::flow::Calculated], column: &str, what: Use, needs: &mut Needs) -> Option<(String, String)> {
        let Some(i) = columns.iter().rposition(|c| c.name.eq_ignore_ascii_case(column)) else { return self.need(input, column, what, needs) };
        for c in self.columns_of(&columns[i].formula) {
            self.need_made(input, &columns[..i], &c, what.behind(), needs);
        }
        None
    }

    /// Whether each row of the Source step `step` goes its own way to the Output: read once, and by no step that puts
    /// rows together. Then a group may go in its rows' place.
    fn row_by_row(&self, step: &str) -> bool {
        let Some(out) = self.analysis.output.as_deref() else { return false };
        let mut at = step;
        // A checked flow has no loop, so it ends.
        while at != out {
            let mut readers = self.flow.nodes.iter().flat_map(|n| n.inputs().iter().filter(|i| *i == at).map(move |_| n));
            let (Some(next), None) = (readers.next(), readers.next()) else { return false };
            if matches!(next, Node::Union { .. } | Node::Aggregate { .. }) {
                return false;
            }
            at = next.id();
        }
        true
    }
}

/// One source that may be asked for groups: its place, and what is needed of its columns.
pub(crate) struct Candidate {
    pub grouped: Grouped,
    pub uses: Uses,
    /// Its columns' order and which are numbers.
    pub columns: Vec<(String, bool)>,
}

impl Candidate {
    /// The Source steps of `curated` that may be asked for groups, for a table of the statement that needs `fields` of
    /// it. `reads` are its requests.
    pub fn of_query(curated: &Curated, table: usize, fields: &[String], uses: &Uses, reads: &[usize], numbers: impl Fn(&str, &str) -> Option<bool>) -> Vec<Candidate> {
        let mut needs = curated.needs(uses);
        let mut out = Vec::new();
        for ((step, source, columns), &request) in curated.reads().into_iter().zip(reads) {
            if !curated.row_by_row(step) {
                continue;
            }
            // Not a SQL source: its program is never asked for groups.
            let Some(columns) = columns.into_iter().map(|c| numbers(source, &c).map(|n| (c, n))).collect::<Option<Vec<_>>>() else { continue };
            let mut uses = needs.steps.remove(step).unwrap_or_default();
            // `COUNT(*)` alone still needs a column to ask for.
            if let (true, Some((first, _))) = (uses.is_empty(), columns.first()) {
                note(&mut uses, first, Use::Counted);
            }
            let asked: Vec<&str> = columns.iter().map(|(c, _)| c.as_str()).filter(|c| uses.contains_key(*c)).collect();
            let added = fields
                .iter()
                .map(|f| needs.from.get(f).filter(|(s, c)| s == step && uses[c] < Use::Read).and_then(|(_, c)| asked.iter().position(|a| a == c)))
                .collect();
            out.push(Candidate { grouped: Grouped { request, table, step: Some(step.to_string()), added }, uses, columns });
        }
        out
    }

    /// How many of its columns are added up.
    fn added(&self) -> usize {
        self.uses.values().filter(|u| **u == Use::Added).count()
    }

    /// The fields it is asked for and how they are grouped, when a data program can answer that and the groups are
    /// worth it.
    pub fn request(&self, max_groups: usize) -> Option<(Vec<String>, Grouping)> {
        if self.uses.values().any(|u| *u == Use::Computed) {
            return None;
        }
        let asked: Vec<&(String, bool)> = self.columns.iter().filter(|(c, _)| self.uses.contains_key(c)).collect();
        let fields: Vec<String> = asked.iter().map(|(c, _)| c.clone()).collect();
        let by: Vec<String> = fields.iter().filter(|f| self.uses[*f] >= Use::Read).cloned().collect();
        let g = Grouping { by, numbers: asked.iter().map(|(_, n)| *n).collect() };
        (g.by.len() <= max_groups && g.width(&fields) <= MAX_CELLS).then_some((fields, g))
    }

    /// The one to ask for groups: the most columns to add up, then the first.
    pub fn best(all: Vec<Candidate>) -> Option<Candidate> {
        all.into_iter().rev().max_by_key(Candidate::added)
    }
}

/// What a group holds of a column that was not one of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// No value.
    Empty,
    /// This many values.
    Many(i64),
    /// The same value, this many times.
    Same(String, i64),
    Number { count: i64, sum: Dec, low: String, high: String },
}

impl Cell {
    /// The five values of a number: how many, their sum, the lowest and the highest, and a mark. `T`: the column holds a
    /// text there, and the group has that text alone. A number above zero: the sum is a floating-point one, and this is
    /// the sum without signs, which says how many of its digits are true.
    fn number(v: &[Option<String>]) -> Result<Cell, String> {
        let text = |i: usize| v[i].as_deref().unwrap_or_default().trim().to_string();
        let count = whole(v[0].as_deref())?;
        if count == 0 {
            return Ok(Cell::Empty);
        }
        if text(4) == "T" {
            return Ok(Cell::Same(text(2), count));
        }
        let sum = match floating(&text(4)) {
            Some(size) if !size.is_zero() => floating(&text(1)).map(|sum| true_digits(sum, size)),
            _ => Dec::parse(&text(1)),
        };
        Ok(match sum {
            Some(sum) => Cell::Number { count, sum, low: text(2), high: text(3) },
            // What is no number is said as the rows' own would be, by whoever adds it up.
            None => Cell::Same(text(1), count),
        })
    }
}

/// A floating-point number as a database writes it: with more places than a value keeps, for the digits it does not have.
fn floating(text: &str) -> Option<Dec> {
    let end = text.find('.').map_or(text.len(), |dot| text.len().min(dot + 1 + MAX_SCALE as usize));
    Dec::parse(text.get(..end)?)
}

/// A floating-point sum without the digits it does not have: fifteen, counted from the first of `size`, what was added
/// without its signs.
fn true_digits(sum: Dec, size: Dec) -> Dec {
    let text = size.to_string();
    let (whole, part) = text.trim_start_matches('-').split_once('.').unwrap_or((text.as_str(), ""));
    let before = match whole.trim_start_matches('0').len() {
        0 => -(part.len() as i32 - part.trim_start_matches('0').len() as i32),
        n => n as i32,
    };
    sum.round(DOUBLE_DIGITS - before).unwrap_or(sum)
}

fn whole(v: Option<&str>) -> Result<i64, String> {
    let v = v.unwrap_or_default().trim();
    v.parse().map_err(|_| format!("a group's count is “{v}”"))
}

/// One row a data program handed back for a request with groups: the rows it stands for, and what they hold of each of
/// the request's fields that did not make the group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fold {
    pub rows: i64,
    /// By the request's field; `None` where the field has its value in the row.
    pub cells: Vec<Option<Cell>>,
}

/// A request's rows as rows of its fields, empty where a field was added up, and what each stands for. A program that
/// handed its rows as they are is read as groups of one.
pub(crate) fn unfold(fields: &[String], g: &Grouping, rows: &[Vec<Option<String>>]) -> Result<(crate::exec::Rows, Vec<Fold>), String> {
    let width = g.width(fields);
    let (mut plain, mut folds) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    for row in rows {
        let grouped = row.len() == width;
        let n = if grouped { whole(row[width - 1].as_deref())? } else { 1 };
        // An aggregate of no rows is a row too, in SQL.
        if n == 0 {
            continue;
        }
        let (mut values, mut cells) = (Vec::with_capacity(fields.len() + 1), Vec::with_capacity(fields.len()));
        let mut at = 0;
        for (i, f) in fields.iter().enumerate() {
            let size = if grouped { g.cells(fields, i) } else { 1 };
            let v = &row[at..at + size];
            at += size;
            if g.by.contains(f) {
                values.push(v[0].clone());
                cells.push(None);
                continue;
            }
            values.push(None);
            cells.push(Some(match (grouped, g.numbers[i]) {
                (false, _) => v[0].clone().map_or(Cell::Empty, |t| Cell::Same(t, 1)),
                (true, true) => Cell::number(v)?,
                (true, false) => Cell::Many(whole(v[0].as_deref())?),
            }));
        }
        plain.push(values);
        folds.push(Fold { rows: n, cells });
    }
    Ok((plain, folds))
}

#[cfg(test)]
mod tests {
    use super::{floating, true_digits, unfold, Cell, Grouping};
    use crate::decimal::Dec;

    fn row(v: &[&str]) -> Vec<Option<String>> {
        v.iter().map(|t| (*t != "-").then(|| t.to_string())).collect()
    }

    /// A row of groups, one of plain rows, a group of a text in a column of numbers, and the row of no rows.
    #[test]
    fn a_row_is_a_group_or_itself_by_how_many_values_it_has() {
        let fields = ["channel", "revenue", "month"].map(String::from);
        let g = Grouping { by: vec!["channel".into()], numbers: vec![false, true, false] };
        assert_eq!(g.width(&fields), 1 + 5 + 1 + 1);
        let rows = [row(&["Web", "2", "30.5", "10", "20.5", "0", "3", "4"]), row(&["Web", "7", "Mar"]), row(&["-", "2", "0", "n/a", "n/a", "T", "0", "2"]), row(&["-", "0", "-", "-", "-", "0", "0", "0"])];
        let (plain, folds) = unfold(&fields, &g, &rows).unwrap();
        assert_eq!(plain, [row(&["Web", "-", "-"]), row(&["Web", "-", "-"]), row(&["-", "-", "-"])]);
        assert_eq!(folds.iter().map(|f| f.rows).collect::<Vec<_>>(), [4, 1, 2]);
        assert_eq!(folds[0].cells, [None, Some(Cell::Number { count: 2, sum: Dec::parse("30.5").unwrap(), low: "10".into(), high: "20.5".into() }), Some(Cell::Many(3))]);
        assert_eq!(folds[1].cells, [None, Some(Cell::Same("7".into(), 1)), Some(Cell::Same("Mar".into(), 1))]);
        assert_eq!(folds[2].cells[1], Some(Cell::Same("n/a".into(), 2)));
    }

    /// The digits a floating-point sum has not are cut where they start, counted from what was added.
    #[test]
    fn a_floating_point_sum_keeps_its_true_digits() {
        for (sum, size, shown) in [
            ("0.30000000000000004", "0.30000000000000004", "0.3"),
            ("1234567.8900000001", "1234567.8900000001", "1234567.89"),
            ("0.09999999997671694", "2000000.1", "0.1"),
            ("0.0012300000000000002", "0.0012300000000000002", "0.00123"),
            ("0.0012299999999999998", "0.0012299999999999998", "0.00123"),
            ("-700.7600000000001", "700.7600000000001", "-700.76"),
            ("42", "42", "42"),
        ] {
            assert_eq!(true_digits(floating(sum).unwrap(), floating(size).unwrap()).to_string(), shown, "{sum}");
        }
    }
}
