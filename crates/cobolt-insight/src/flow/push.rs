// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T7 (R13): where a curated field's values come from unchanged, so that a filter on it can be asked of the
//! data program that reads them.
//!
//! The engine applies every filter of a statement again after the flow runs, so a pushed filter only has to be safe:
//! it may remove a source row only when every row of the flow's answer built from it fails the same filter. A filter
//! passes back through a Filter, through a Calculate or an Enrich that does not make the column, through a rename,
//! through an Aggregate's group key, into each branch of a Union that has the column, and into the preserved side of a
//! Join. It stops at a column a step computes or retypes, at an Aggregate's value, and at the side of an outer join
//! that is filled with NULLs (plan §3.3).

use super::check::{join_layout, Side};
use super::{Curated, JoinHow, Node};

impl Curated {
    /// The Source steps and their columns a filter on the curated field `field` can be pushed to: `(step, column)`,
    /// each once, in the order the flow's steps are listed. None when the field is not one of the Output's, or when no
    /// Source gives its values unchanged.
    pub fn origins(&self, field: &str) -> Vec<(String, String)> {
        let (Some(f), Some(out)) = (self.field(field), self.analysis.output.as_deref().and_then(|id| self.flow.node(id))) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        if let Some(input) = out.inputs().first() {
            self.trace(input, &f.column, &mut found);
        }
        let at = |step: &str| self.flow.nodes.iter().position(|n| n.id() == step).unwrap_or(usize::MAX);
        found.sort_by_key(|(step, _)| at(step));
        found.dedup();
        found
    }

    fn trace(&self, step: &str, column: &str, found: &mut Vec<(String, String)>) {
        let Some(node) = self.flow.node(step) else { return };
        let has = |id: &str, c: &str| self.analysis.schema(id).is_some_and(|s| s.iter().any(|x| x.name == c));
        let first = || node.inputs().first().map(String::as_str);
        match node {
            Node::Source { id, .. } => {
                if has(id, column) {
                    found.push((id.clone(), column.to_string()));
                }
            }
            Node::Filter { .. } => {
                if let Some(i) = first() {
                    self.trace(i, column, found);
                }
            }
            Node::Calculate { columns, .. } => {
                if let (false, Some(i)) = (columns.iter().any(|c| c.name == column), first()) {
                    self.trace(i, column, found);
                }
            }
            Node::Enrich { add, .. } => {
                if let (false, Some(i)) = (add.contains_key(column), first()) {
                    self.trace(i, column, found);
                }
            }
            Node::Fields { columns, .. } => {
                // The column as the step's input names it, unless the step changes its type.
                let renamed = columns.iter().find(|c| c.rename.as_deref() == Some(column));
                let change = renamed.or_else(|| columns.iter().find(|c| c.column == column && c.rename.is_none()));
                if change.is_some_and(|c| c.ty.is_some() || c.remove) {
                    return;
                }
                if let Some(i) = first() {
                    self.trace(i, change.map_or(column, |c| c.column.as_str()), found);
                }
            }
            Node::Aggregate { group, .. } => {
                if let (true, Some(i)) = (group.iter().any(|g| g == column), first()) {
                    self.trace(i, column, found);
                }
            }
            Node::Union { inputs, .. } => {
                for i in inputs.iter().filter(|i| has(i, column)) {
                    self.trace(i, column, found);
                }
            }
            Node::Join { inputs, how, on, .. } => {
                let (Some(l), Some(r)) = (self.analysis.schema(&inputs[0]), self.analysis.schema(&inputs[1])) else { return };
                let pairs: Vec<(usize, usize)> =
                    on.iter().filter_map(|(a, b)| Some((l.iter().position(|c| c.name == *a)?, r.iter().position(|c| c.name == *b)?))).collect();
                let left_kept = matches!(how, JoinHow::Inner | JoinHow::Left);
                let right_kept = matches!(how, JoinHow::Inner | JoinHow::Right);
                match join_layout(l, r, &pairs).into_iter().find(|(n, _)| n == column).map(|(_, side)| side) {
                    Some(Side::Left(i)) if left_kept => self.trace(&inputs[0], &l[i].name, found),
                    Some(Side::Right(j)) if right_kept => self.trace(&inputs[1], &r[j].name, found),
                    Some(Side::Key(i, j)) => {
                        if left_kept {
                            self.trace(&inputs[0], &l[i].name, found);
                        }
                        if right_kept {
                            self.trace(&inputs[1], &r[j].name, found);
                        }
                    }
                    _ => {}
                }
            }
            Node::Output { .. } => {}
        }
    }
}
