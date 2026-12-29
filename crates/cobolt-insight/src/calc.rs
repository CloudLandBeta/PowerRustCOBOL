// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Table calculations: what a visual's value shows of the totals of its groups, worked out from the other groups of the
//! same answer ([`Calculation`]). The Backend does it, on the numbers the statement gave and before *Show first* cuts
//! them, so a share is of everything the visual could show and no page adds anything up.
//!
//! The groups run along the visual's first dimension; with a second one, a running total or a difference runs along the
//! first within each value of the second, as the series of a chart do.

use std::collections::{BTreeMap, HashMap};

use crate::decimal::Dec;
use crate::fields::{answer_name, Slot};
use crate::model::{Calculation, Visual};

/// The places a percentage is given with.
const PLACES: i32 = 4;

/// The rows of an answer.
type Rows = [Vec<Option<String>>];

/// The calculations of one visual, by the names its answer has.
#[derive(Clone, Debug, PartialEq)]
pub struct Calculated {
    /// How many of the answer's first columns are dimensions; the first of them is the axis.
    dims: usize,
    columns: Vec<(String, Calculation)>,
}

impl Calculated {
    /// What `visual` calculates; `None` when it shows its totals as they are.
    pub fn of(visual: &Visual) -> Option<Calculated> {
        let drawn = Slot::drawn(visual.kind);
        let columns: Vec<_> = drawn.iter().filter_map(|s| Some((answer_name(visual, s.get(visual)?), s.calculation(visual)?))).collect();
        let dims = drawn.iter().filter(|s| !s.wants_measure() && s.get(visual).is_some()).count();
        (!columns.is_empty()).then_some(Calculated { dims, columns })
    }

    /// The columns of `names` calculated by one `wanted`.
    fn at<'a>(&'a self, names: &'a [&'a str], wanted: impl Fn(Calculation) -> bool + 'a) -> impl Iterator<Item = (usize, Calculation)> + 'a {
        self.columns.iter().filter(move |(_, how)| wanted(*how)).filter_map(|(name, how)| Some((names.iter().rposition(|n| n.eq_ignore_ascii_case(name))?, *how)))
    }

    /// Before `ORDER BY`, with `rows` in their dimensions' own order: the shares and the differences, by which the
    /// visual may then be sorted.
    pub(crate) fn before_sort(&self, names: &[&str], rows: &mut Rows) -> Result<(), String> {
        for (at, how) in self.at(names, |how| how != Calculation::Running) {
            let values = numbers(rows, at);
            let new: Vec<Option<Dec>> = if how == Calculation::Share {
                let total = values.iter().flatten().try_fold(Dec::from_i64(0), |sum, v| sum.checked_add(*v)).ok_or_else(|| too_large(names[at]))?;
                values.iter().map(|v| percent((*v)?, total)).collect()
            } else {
                let places = self.places(rows);
                let by_place: HashMap<_, _> = places.iter().zip(&values).filter_map(|(p, v)| Some((p.as_ref()?, (*v)?))).collect();
                let before = |i: usize| {
                    let (series, place) = places[i].as_ref()?;
                    by_place.get(&(series.clone(), place.checked_sub(1)?)).copied()
                };
                (0..rows.len())
                    .map(|i| {
                        let (now, was) = (values[i]?, before(i)?);
                        let by = now.checked_sub(was)?;
                        if how == Calculation::Change { Some(by) } else { percent(by, was.abs()?) }
                    })
                    .collect()
            };
            write(rows, at, new);
        }
        Ok(())
    }

    /// After `ORDER BY` and before `LIMIT`: the running totals, which add up in the order the visual shows. A group
    /// without a value repeats the total so far.
    pub(crate) fn after_sort(&self, names: &[&str], rows: &mut Rows) -> Result<(), String> {
        for (at, _) in self.at(names, |how| how == Calculation::Running) {
            let values = numbers(rows, at);
            let mut order: BTreeMap<_, usize> = BTreeMap::new();
            for (i, place) in self.places(rows).into_iter().enumerate() {
                if let Some(place) = place {
                    order.insert(place, i);
                }
            }
            let mut new = vec![None; rows.len()];
            let mut so_far: HashMap<Vec<Option<String>>, Dec> = HashMap::new();
            // By series, and in each along the axis.
            for ((series, _), i) in order {
                if let Some(v) = values[i] {
                    let sum = so_far.get(&series).copied().unwrap_or(Dec::from_i64(0)).checked_add(v).ok_or_else(|| too_large(names[at]))?;
                    so_far.insert(series.clone(), sum);
                }
                new[i] = so_far.get(&series).copied();
            }
            write(rows, at, new);
        }
        Ok(())
    }

    /// Each row's series (its values of the dimensions after the first) and its place along the axis, whose values stand
    /// in the order the rows give them. `None` for all of them when nothing tells the values of the axis apart, as when a
    /// policy hides it: there is no order to run along.
    fn places(&self, rows: &Rows) -> Vec<Option<(Vec<Option<String>>, usize)>> {
        let mut axis: HashMap<Option<&str>, usize> = HashMap::new();
        for row in rows {
            let next = axis.len();
            axis.entry(row[0].as_deref()).or_insert(next);
        }
        if rows.iter().all(|r| r[0].is_none()) {
            return vec![None; rows.len()];
        }
        rows.iter().map(|r| Some((r[1..self.dims].to_vec(), axis[&r[0].as_deref()]))).collect()
    }
}

fn numbers(rows: &Rows, at: usize) -> Vec<Option<Dec>> {
    rows.iter().map(|r| r[at].as_deref().and_then(Dec::parse)).collect()
}

fn write(rows: &mut Rows, at: usize, new: Vec<Option<Dec>>) {
    for (row, v) in rows.iter_mut().zip(new) {
        row[at] = v.map(|v| v.to_string());
    }
}

/// `part` as a percentage of `whole`; `None` when there is no whole.
pub(crate) fn percent(part: Dec, whole: Dec) -> Option<Dec> {
    part.checked_mul(Dec::from_i64(100))?.checked_div(whole)?.round(PLACES)
}

fn too_large(name: &str) -> String {
    format!("The total of {name} is too large to add up.")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of a `kind` by month, with a second dimension when `rows` has three columns, `how` calculated.
    fn told(kind: &str, how: &str, rows: &[&[&str]]) -> Vec<String> {
        let two = rows[0].len() == 3;
        let mut v = serde_json::json!({"id": "v", "type": kind, "query": "q", "title": "", "dim": "month", "measure": "revenue", "calc": {"measure": how}, "layout": {}});
        if two {
            v["dim2"] = "region".into();
        }
        let calc = Calculated::of(&serde_json::from_value(v).unwrap()).unwrap();
        let names: &[&str] = if two { &["month", "region", "revenue"] } else { &["month", "revenue"] };
        let mut rows: Vec<Vec<Option<String>>> = rows.iter().map(|r| r.iter().map(|c| (*c != "-").then(|| c.to_string())).collect()).collect();
        calc.before_sort(names, &mut rows).unwrap();
        calc.after_sort(names, &mut rows).unwrap();
        rows.into_iter().map(|r| r.last().unwrap().clone().unwrap_or("-".into())).collect()
    }

    const YEAR: &[&[&str]] = &[&["Jan", "100"], &["Feb", "150.5"], &["Mar", "-"], &["Apr", "50"]];

    #[test]
    fn each_calculation_along_one_dimension() {
        assert_eq!(told("line", "running", YEAR), ["100", "250.5", "250.5", "300.5"], "a month without a value keeps the total");
        assert_eq!(told("table", "share", YEAR), ["33.2779", "50.0832", "-", "16.6389"]);
        assert_eq!(told("column", "change", YEAR), ["-", "50.5", "-", "-"], "nothing to compare with");
        assert_eq!(told("bar", "growth", YEAR), ["-", "50.5", "-", "-"]);
        assert_eq!(told("bar", "growth", &[&["Jan", "-40"], &["Feb", "-30"], &["Mar", "0"], &["Apr", "9"]]), ["-", "25", "100", "-"], "from below zero up is a rise; from zero there is none");
        assert_eq!(told("map", "share", &[&["US", "0"], &["BR", "0"]]), ["-", "-"], "no whole, no share");
    }

    /// The second dimension's values each have their own total and their own difference, whatever order the rows are in.
    #[test]
    fn a_second_dimension_is_calculated_series_by_series() {
        let rows: &[&[&str]] = &[&["Jan", "East", "10"], &["Feb", "West", "7"], &["Feb", "East", "5"], &["Mar", "West", "1"], &["Jan", "West", "20"], &["Mar", "East", "4"]];
        assert_eq!(told("area", "running", rows), ["10", "27", "15", "28", "20", "19"]);
        assert_eq!(told("table", "change", rows), ["-", "-13", "-5", "-6", "-", "-1"]);
        let gap: &[&[&str]] = &[&["Jan", "East", "10"], &["Jan", "West", "3"], &["Feb", "East", "5"], &["Mar", "East", "4"], &["Mar", "West", "8"]];
        assert_eq!(told("table", "change", gap), ["-", "-", "-5", "-1", "-"], "West has no February to compare March with");
        assert_eq!(told("heatmap", "share", gap), ["33.3333", "10", "16.6667", "13.3333", "26.6667"], "of the whole visual");
    }

    #[test]
    fn a_kind_without_an_axis_and_a_hidden_axis_calculate_nothing() {
        let of = |kind: &str, how: &str| Calculated::of(&serde_json::from_value(serde_json::json!({"id": "v", "type": kind, "query": "q", "title": "", "dim": "month", "measure": "revenue", "calc": {"measure": how}, "layout": {}})).unwrap()).is_some();
        assert!(!of("kpi", "running") && !of("donut", "share") && !of("map", "running") && !of("scatter", "change"));
        assert!(of("map", "share") && of("treemap", "share") && of("line", "growth"));
        assert_eq!(told("table", "running", &[&["-", "10"], &["-", "5"]]), ["-", "-"]);
        assert_eq!(told("table", "share", &[&["-", "10"], &["-", "30"]]), ["25", "75"]);
    }
}
