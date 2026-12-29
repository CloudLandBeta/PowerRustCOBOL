// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The pivot table: the values of [`Visual::dim`] down the side, with the fields of [`Visual::drill`] under each as rows of
//! their own, the values of [`Visual::dim2`] across, and the measures where they meet.
//!
//! Every subtotal and total is the Backend's ([`Totals`]), worked out from the rows behind it as the cells are: an average
//! of the year is of the year's rows, never of the months' averages. No page adds anything up.
//!
//! *Show first* keeps that many values of the top level, in the order the table shows, and the totals are of what is shown.
//! A share is of everything the table could show, as in the other visuals ([`crate::calc`]).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::fields::Slot;
use crate::model::{Calculation, Sort, Visual, VisualKind};

/// The totals of a pivot table over some of its dimensions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals<T> {
    /// The columns of the answer the totals are for each value of; none is the whole table's.
    pub by: Vec<usize>,
    /// A line for each, as wide as the answer's, empty in the dimensions added over.
    pub rows: Vec<Vec<T>>,
}

/// What the Backend works out for a pivot table. Its answer has the levels of the rows first, then the dimension across,
/// then the measures.
#[derive(Clone, Debug, PartialEq)]
pub struct Pivot {
    /// How many levels its rows have.
    pub levels: usize,
    /// A dimension runs across.
    pub across: bool,
    pub sort: Sort,
    /// How many values of the top level it shows; 0 is all.
    pub limit: usize,
    /// The columns shown as shares of the whole.
    pub shares: Vec<usize>,
}

impl Pivot {
    /// `None` when `visual` is no pivot table.
    pub fn of(visual: &Visual) -> Option<Pivot> {
        if visual.kind != VisualKind::Pivot {
            return None;
        }
        let (levels, across) = (rows_of(visual).count(), visual.dim2.is_some());
        let measures = Slot::ALL.into_iter().filter(|s| s.wants_measure() && s.get(visual).is_some());
        let shares = measures.enumerate().filter(|(_, s)| s.calculation(visual) == Some(Calculation::Share)).map(|(i, _)| levels + usize::from(across) + i).collect();
        Some(Pivot { levels, across, sort: visual.sort, limit: visual.limit as usize, shares })
    }

    /// Its dimensions' columns: what its cells are for each value of.
    pub fn cells(&self) -> Vec<usize> {
        (0..self.levels + usize::from(self.across)).collect()
    }

    /// What each of its totals is for each value of: the whole, the rows of each level, and all of them across.
    pub fn totals(&self) -> Vec<Vec<usize>> {
        let across = |levels: usize| (0..levels).chain(self.across.then_some(self.levels)).collect();
        let mut out: Vec<Vec<usize>> = (0..=self.levels).flat_map(|n| [(0..n).collect(), across(n)]).collect();
        out.dedup();
        out.retain(|by| *by != self.cells());
        out
    }
}

/// The fields of the rows of the pivot table `visual`, from the top level.
pub fn rows_of(visual: &Visual) -> impl Iterator<Item = &str> {
    visual.dim.iter().chain(visual.drill.iter().filter(|_| visual.dim.is_some())).map(String::as_str)
}

/// The level of the rows of `visual` that shows `field`: 0 is its axis, which any kind has.
pub fn level_of(visual: &Visual, field: &str) -> Option<usize> {
    let levels = if visual.kind == VisualKind::Pivot { usize::MAX } else { 1 };
    rows_of(visual).take(levels).position(|f| f == field)
}

/// What a reader did to a pivot table. Never in the insight's file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The rows that hide the ones under them, each by its [`place`].
    pub folded: BTreeSet<String>,
    /// The level the selected values are of.
    pub level: usize,
}

/// The name of the row at `path`, its value at each level from the top.
pub fn place(path: &[String]) -> String {
    serde_json::to_string(path).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pivot(more: serde_json::Value) -> Pivot {
        let mut v = serde_json::json!({"id": "v", "type": "pivot", "title": "", "query": "q", "dim": "region", "measure": "revenue", "layout": {}});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Pivot::of(&serde_json::from_value(v).unwrap()).unwrap()
    }

    #[test]
    fn a_total_for_each_level_and_across() {
        let none: Vec<usize> = Vec::new();
        assert_eq!(pivot(serde_json::json!({})).totals(), [none.clone()], "the rows are the cells");
        let two = pivot(serde_json::json!({"drill": ["country"], "dim2": "year", "measure2": "margin", "calc": {"measure2": "share"}}));
        assert_eq!((two.cells(), two.shares.clone()), (vec![0, 1, 2], vec![4]));
        assert_eq!(two.totals(), [none, vec![2], vec![0], vec![0, 2], vec![0, 1]]);
    }
}
