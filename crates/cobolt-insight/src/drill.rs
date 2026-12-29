// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Drill-down: from the regions to the countries of one, to the cities of that country.
//!
//! A visual's axis ([`Visual::dim`]) is the top level, and [`Visual::drill`] names the ones below it, in order. A reader
//! goes down by picking a value, which the level below then keeps to, and comes back up by the trail on the card.
//!
//! Where a reader is ([`Way`]) is never in the insight's file. The page sends the values picked, from the top
//! ([`crate::cross::FilterValues::path`]); the Backend finds the levels in the version's own visual, so a page can only go
//! where the insight's developer said. The other visuals on the same query are narrowed to the same values, as by a
//! selection ([`ways`]).

use crate::cross::{literal_for, CrossFilter, Selection};
use crate::fields::Named;
use crate::model::{Page, Visual, VisualKind};

/// How far down a visual a reader is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Way {
    /// The axis of the top level, while the visual shows one below it.
    top: Option<String>,
    /// The value picked at each level above the one shown.
    values: Vec<String>,
}

/// Whether a visual of `kind` has levels: one whose marks are the values of its axis. A map's areas are places of one
/// kind, a pivot table shows its levels all at once, and a KPI, a gauge and a narrative have no axis to pick from.
pub fn offered(kind: VisualKind) -> bool {
    !matches!(kind, VisualKind::Kpi | VisualKind::Gauge | VisualKind::Narrative | VisualKind::Map | VisualKind::Pivot)
}

impl Visual {
    /// Its levels, from the top: only the axis when it has none below, or its kind has no use for them.
    pub fn levels(&self) -> Vec<&str> {
        let top = self.way.top.as_deref().or(self.dim.as_deref());
        // The words of a text are not its values.
        let below: &[String] = if offered(self.kind) && !self.split { &self.drill } else { &[] };
        top.into_iter().flat_map(|t| std::iter::once(t).chain(below.iter().map(String::as_str))).collect()
    }

    /// The values the reader picked on the way down, from the top.
    pub fn way(&self) -> &[String] {
        &self.way.values
    }

    /// Whether picking a value opens a level below.
    pub fn goes_down(&self) -> bool {
        self.way.values.len() + 1 < self.levels().len()
    }

    /// Shows the level below `values`, one value for each level above it; none is the top.
    pub fn go(&mut self, values: Vec<String>) -> Result<(), String> {
        let levels: Vec<String> = self.levels().into_iter().map(str::to_string).collect();
        if values.is_empty() {
            self.dim = levels.into_iter().next();
            self.way = Way::default();
            return Ok(());
        }
        let Some(level) = levels.get(values.len()) else {
            return Err(format!("“{}” has {} below its axis: it cannot go down {}.", self.title, match levels.len().saturating_sub(1) {
                0 => "no level".to_string(),
                1 => "one level".to_string(),
                n => format!("{n} levels"),
            }, values.len()));
        };
        self.dim = Some(level.clone());
        self.way = Way { top: levels.first().cloned(), values };
        Ok(())
    }

    /// The field and the value of each level above the one shown.
    pub fn came_by(&self) -> impl Iterator<Item = (&str, &str)> {
        self.levels().into_iter().zip(self.way.values.iter().map(String::as_str))
    }

    /// Where the reader is, as a sheet of paper says it: *Region: North › Country*. None at the top.
    pub fn trail(&self, fields: &[impl Named]) -> Option<String> {
        let label = |name: &str| fields.iter().find(|f| f.name() == name).map_or_else(|| name.to_string(), |f| f.label().to_string());
        let mut said: Vec<String> = self.came_by().map(|(field, value)| format!("{}: {value}", label(field))).collect();
        if said.is_empty() {
            return None;
        }
        said.extend(self.dim.as_deref().map(label));
        Some(said.join(" › "))
    }
}

/// What the ways down the visuals of `page` narrow its other visuals to: a selection for each level a reader went through.
pub fn ways<'f, F: Named + 'f>(page: &Page, fields_of: impl Fn(&Visual) -> &'f [F]) -> Vec<CrossFilter> {
    let mut out = Vec::new();
    for v in &page.visuals {
        for (field, value) in v.came_by() {
            if let Some(f) = fields_of(v).iter().find(|f| f.name() == field) {
                out.push(CrossFilter { visual: v.id.clone(), title: v.title.clone(), query: v.query.clone(), selection: Selection::point(f, literal_for(f, value)) });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn visual(more: serde_json::Value) -> Visual {
        let mut v = json!({"id": "v", "type": "column", "title": "Revenue by Region", "query": "q", "dim": "region", "measure": "revenue", "drill": ["country", "city"], "layout": {}});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_visual_goes_down_its_levels_and_back() {
        let mut v = visual(json!({}));
        assert_eq!((v.levels(), v.goes_down(), v.way().len()), (vec!["region", "country", "city"], true, 0));
        v.go(vec!["North".into()]).unwrap();
        assert_eq!((v.dim.as_deref(), v.goes_down()), (Some("country"), true));
        v.go(vec!["North".into(), "Norway".into()]).unwrap();
        assert_eq!((v.dim.as_deref(), v.goes_down()), (Some("city"), false));
        assert_eq!(v.came_by().collect::<Vec<_>>(), [("region", "North"), ("country", "Norway")]);
        assert_eq!(v.levels(), ["region", "country", "city"], "the levels stay as they were");
        let there = v.clone();
        assert!(v.go(vec!["a".into(), "b".into(), "c".into()]).unwrap_err().contains("has 2 levels below its axis"));
        assert_eq!(v, there, "refused: nothing changed");
        assert!(!serde_json::to_string(&v).unwrap().contains("Norway"), "never in the file");
        v.go(Vec::new()).unwrap();
        assert_eq!(v, visual(json!({})));
    }

    #[test]
    fn a_kind_with_nothing_to_pick_has_its_axis_only() {
        for more in [json!({"type": "map"}), json!({"type": "pivot"}), json!({"type": "kpi"}), json!({"type": "cloud", "split": true}), json!({"drill": []})] {
            let mut v = visual(more.clone());
            assert!(!v.goes_down(), "{more}");
            assert!(v.go(vec!["North".into()]).unwrap_err().contains("no level"), "{more}");
        }
    }
}
