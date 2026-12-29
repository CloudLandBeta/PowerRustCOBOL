// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The checks of Open, the Code tab's Apply, Check and Publish (spec 117 §7.4): every query parses
//! and reads tables and columns of the project's data sources, every visual's query exists, and
//! every slot names a field of its query, a measure where the slot is added up. Each problem is named by its path in the insight file,
//! for example `pages[1].visuals[0].measure: "nps" is not a field of its query (fields: month, …)`.

use std::collections::BTreeMap;
use std::fmt;

use crate::fields::{query_fields, Catalog, QueryField, Slot};
use crate::model::{ColumnType, FilterDefault, FilterKind, Insight, RowSource};

/// One problem: where it is, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

fn issue(path: String, message: impl Into<String>) -> Issue {
    Issue { path, message: message.into() }
}

/// Every problem of `insight` against the project's data sources and model, in file order. An
/// empty list means it opens, checks and publishes.
pub fn validate(insight: &Insight, catalog: &Catalog) -> Vec<Issue> {
    let mut out = Vec::new();
    // The fields of each query that resolves; a query that does not is one problem, and its
    // visuals are not checked against it.
    let mut fields: BTreeMap<&str, Vec<QueryField>> = BTreeMap::new();
    let mut ids: BTreeMap<&str, usize> = BTreeMap::new();

    for (i, q) in insight.queries.iter().enumerate() {
        if let Some(first) = ids.get(q.id.as_str()) {
            out.push(issue(format!("queries[{i}].id"), format!("\"{}\" is the id of queries[{first}] too. Give each query its own id.", q.id)));
            continue;
        }
        ids.insert(q.id.as_str(), i);
        let at = if q.dataset.is_some() { "dataset" } else { "text" };
        let parsed = match q.parsed() {
            Ok(p) => p,
            Err(r) => {
                out.push(issue(format!("queries[{i}].{at}"), r));
                continue;
            }
        };
        if !parsed.from.table.eq_ignore_ascii_case(&q.source) {
            out.push(issue(
                format!("queries[{i}].source"),
                format!("\"{}\" is not the table this query reads first ({}).", q.source, parsed.from.table),
            ));
        }
        match query_fields(q, catalog) {
            Ok(f) => {
                fields.insert(q.id.as_str(), f);
            }
            Err(e) => out.push(issue(format!("queries[{i}].{at}"), e.message)),
        }
    }

    out.extend(crate::parameters::problems(&insight.parameters).into_iter().map(|(at, m)| issue(format!("parameters{at}"), m)));
    parameters_of_queries(insight, catalog, &mut out);
    filters(insight, &fields, &mut out);
    looks(insight, &mut out);
    for (name, address) in &insight.pictures {
        if let Err(why) = crate::model::picture_file(address) {
            out.push(issue(format!("pictures.{name}"), why));
        }
    }

    for (name, area) in &insight.maps {
        if let Some(why) = area.problem() {
            out.push(issue(format!("maps.{name}"), why));
        }
    }

    for (p, page) in insight.pages.iter().enumerate() {
        if let Some(paper) = &page.paper {
            paper_page(insight, p, paper, &fields, &ids, &mut out);
        }
        for (v, visual) in page.visuals.iter().enumerate() {
            let at = format!("pages[{p}].visuals[{v}]");
            if !ids.contains_key(visual.query.as_str()) {
                let known: Vec<&str> = insight.queries.iter().map(|q| q.id.as_str()).collect();
                out.push(issue(
                    format!("{at}.query"),
                    format!("\"{}\" is not a query of this insight (queries: {}).", visual.query, known.join(", ")),
                ));
                continue;
            }
            let Some(available) = fields.get(visual.query.as_str()) else { continue };
            for slot in Slot::ALL {
                let Some(name) = slot.get(visual) else { continue };
                match available.iter().find(|f| f.name == name) {
                    None => {
                        let names: Vec<&str> = available.iter().map(|f| f.name.as_str()).collect();
                        out.push(issue(
                            format!("{at}.{}", slot.key()),
                            format!("\"{name}\" is not a field of its query (fields: {}).", names.join(", ")),
                        ));
                    }
                    // A measure slot is added up (§7.4), so it takes a measure, or a dimension it counts (T54).
                    Some(f) if slot.wants_measure() && crate::fields::added_up(f.kind, visual.agg.get(slot.key()).copied()).is_none() => {
                        let measures: Vec<&str> = available.iter().filter(|f| f.is_measure()).map(|f| f.name.as_str()).collect();
                        out.push(issue(
                            format!("{at}.{}", slot.key()),
                            format!(
                                "\"{name}\" is a dimension; this slot is added up, so it takes a measure (measures: {}), or counts the dimension (\"agg\": {{\"{}\": \"count\"}}).",
                                measures.join(", "),
                                slot.key()
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
            for (i, name) in visual.drill.iter().enumerate() {
                let why = match available.iter().find(|f| f.name == *name) {
                    None => format!("\"{name}\" is not a field of its query (fields: {}).", available.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")),
                    Some(f) if f.is_measure() => format!("\"{name}\" is a measure; a level to drill down to is a dimension."),
                    Some(_) if visual.dim.is_none() => "There is no axis to drill down from: choose the \"dim\" first.".to_string(),
                    Some(_) if [&visual.dim, &visual.dim2].into_iter().flatten().chain(&visual.drill[..i]).any(|n| n == name) => {
                        format!("\"{name}\" is in the visual already; each level to drill down to is another field.")
                    }
                    Some(_) => continue,
                };
                out.push(issue(format!("{at}.drill[{i}]"), why));
            }
            if visual.kind == crate::model::VisualKind::Map {
                let key = crate::maps::key_of(visual);
                if !insight.maps.contains_key(key) && !crate::maps::pack::list().any(|(k, _, _)| k.eq_ignore_ascii_case(key)) {
                    out.push(issue(format!("{at}.map"), format!("There is no map {key}. It is world, a continent as europe, a country's code as US, or a map of this insight.")));
                }
            }
            // What a narrative's text names; the slots' own fields are told above.
            if visual.kind == crate::model::VisualKind::Narrative && [&visual.dim, &visual.measure].into_iter().flatten().all(|n| available.iter().any(|f| f.name == *n)) {
                if let Err(message) = crate::narrative::asked(visual, available) {
                    out.push(issue(format!("{at}.text"), message));
                }
            }
            if visual.kind == crate::model::VisualKind::Narrative {
                for name in crate::narrative::parameters_of(visual).into_iter().filter(|n| !insight.parameters.iter().any(|p| p.name == *n)) {
                    let known: Vec<&str> = crate::narrative::PARAMS.into_iter().chain(insight.parameters.iter().map(|p| p.name.as_str())).collect();
                    out.push(issue(format!("{at}.text"), format!("[param:{name}] is not a parameter (parameters: {}).", known.join(", "))));
                }
            }
            // T53: an aggregation is chosen for a measure slot that holds a field.
            for key in visual.agg.keys() {
                match Slot::from_key(key) {
                    Some(slot) if slot.wants_measure() && slot.get(visual).is_some() => {}
                    Some(slot) if slot.wants_measure() => out.push(issue(format!("{at}.agg.{key}"), format!("The {key} slot holds no field to add up."))),
                    _ => out.push(issue(format!("{at}.agg.{key}"), "An aggregation is chosen for a measure slot: measure, measure2 or measure3.".to_string())),
                }
            }
            for key in visual.calc.keys() {
                match Slot::from_key(key) {
                    Some(slot) if slot.wants_measure() && slot.get(visual).is_some() => {}
                    Some(slot) if slot.wants_measure() => out.push(issue(format!("{at}.calc.{key}"), format!("The {key} slot holds no field to calculate with."))),
                    _ => out.push(issue(format!("{at}.calc.{key}"), "A calculation is chosen for a measure slot: measure, measure2 or measure3.".to_string())),
                }
            }
            // A caption names the field of a slot that has an aggregation or a calculation, once.
            for (key, caption) in &visual.captions {
                if key == "total" && visual.kind == crate::model::VisualKind::Pivot {
                    continue; // the word its totals are headed by
                }
                if !visual.agg.contains_key(key) && !visual.calc.contains_key(key) {
                    out.push(issue(format!("{at}.captions.{key}"), format!("A caption is kept only beside an aggregation or a calculation: the {key} slot has none in \"agg\" or \"calc\".")));
                } else if caption.matches("{}").count() != 1 {
                    out.push(issue(format!("{at}.captions.{key}"), "A caption holds {} once, where the field's label goes (\"Average of {}\").".to_string()));
                }
            }
        }
    }
    out
}

/// The problems of a paper report page (spec 117 §12.9).
fn paper_page(insight: &Insight, p: usize, paper: &crate::model::Paper, fields: &BTreeMap<&str, Vec<QueryField>>, ids: &BTreeMap<&str, usize>, out: &mut Vec<Issue>) {
    let at = format!("pages[{p}]");
    if !insight.pages[p].visuals.is_empty() {
        out.push(issue(format!("{at}.visuals"), "A paper report page has no visuals: it prints its bands."));
    }
    for (b, band) in paper.bands.iter().enumerate() {
        for (e, element) in band.elements.iter().enumerate() {
            if let crate::model::What::Image(i) = &element.what {
                if !i.asset.trim().is_empty() && !insight.pictures.contains_key(&i.asset) {
                    out.push(issue(format!("{at}.paper.bands[{b}].elements[{e}].what.image.asset"), format!("\"{}\" is not a picture of this insight.", i.asset)));
                }
            }
        }
    }
    let known: Vec<(String, ColumnType)> = match &paper.rows {
        RowSource::Inline(rows) => rows.fields.iter().map(|f| (f.clone(), ColumnType::Text)).collect(),
        RowSource::Query(id) if !ids.contains_key(id.as_str()) => {
            let names: Vec<&str> = ids.keys().copied().collect();
            out.push(issue(format!("{at}.paper.rows.query"), format!("\"{id}\" is not a query of this insight (queries: {}).", names.join(", "))));
            return;
        }
        // A query that does not resolve is one problem already.
        RowSource::Query(id) => match fields.get(id.as_str()) {
            Some(f) => f.iter().map(|f| (f.name.clone(), f.ty)).collect(),
            None => return,
        },
    };
    out.extend(crate::paper::problems(paper, &known).into_iter().map(|(path, message)| issue(format!("{at}.paper.{path}"), message)));
    for (path, name) in crate::paper::parameters_of(paper) {
        if !insight.parameters.iter().any(|p| p.name == name) {
            out.push(issue(format!("{at}.paper.{path}"), format!("{{param:{name}}} is not a parameter of the insight.")));
        }
    }
}

/// The problems of how the insight looks (spec 125): a theme it has not, CSS that is not a theme's, a setting out of
/// range, a visual placed off its page.
fn looks(insight: &Insight, out: &mut Vec<Issue>) {
    use crate::look;
    out.extend(look::problems(&insight.theme).into_iter().map(|(at, m)| issue(format!("theme.{at}"), m)));
    for (p, page) in insight.pages.iter().enumerate() {
        for (v, visual) in page.visuals.iter().enumerate() {
            let at = format!("pages[{p}].visuals[{v}]");
            if let Some(s) = &visual.style {
                if let Some(m) = look::unknown(&insight.theme, s.theme.as_deref()) {
                    out.push(issue(format!("{at}.style.theme"), m));
                }
                out.extend(look::style_problems(s).into_iter().map(|(k, m)| issue(format!("{at}.style.{k}"), m)));
            }
            for (ff, f) in &visual.free {
                if let Some(m) = crate::layout::free_problem(f) {
                    out.push(issue(format!("{at}.free.{}", ff.name()), m));
                }
            }
        }
    }
}

/// The problems of the parameters the insight's queries read beside its own of the same names: one the insight gives must be
/// one the query takes.
fn parameters_of_queries(insight: &Insight, catalog: &Catalog, out: &mut Vec<Issue>) {
    let mut seen = std::collections::BTreeSet::new();
    for q in insight.queries.iter().filter_map(|q| q.parsed().ok()) {
        for table in std::iter::once(&q.from).chain(q.joins.iter().map(|j| &j.table)) {
            let Some(c) = catalog.curated_of(&table.table).filter(|c| seen.insert(c.table.name.clone())) else { continue };
            for theirs in &c.flow.parameters {
                let Some((i, own)) = insight.parameters.iter().enumerate().find(|(_, p)| p.name == theirs.name) else { continue };
                if own.ty != theirs.ty || own.list != theirs.list {
                    let what = |p: &crate::parameters::Parameter| format!("{}{}", if p.list { "a list of " } else { "" }, p.ty.short());
                    out.push(issue(format!("parameters[{i}].type"), format!("The parameter {} is {} here and {} in the query {}. Make them the same.", own.name, what(own), what(theirs), c.table.name)));
                }
            }
        }
    }
}

/// The problems of the insight's filters (spec 124 R10): each has its own id and its own field, the field is one of
/// the insight's queries', its kind fits the field's type in every query that has it, and its default fits its kind.
fn filters(insight: &Insight, fields: &BTreeMap<&str, Vec<QueryField>>, out: &mut Vec<Issue>) {
    // A query with a problem of its own may be the one that has the field: it is said once, on the query.
    let whole = fields.len() == insight.queries.len();
    for (i, f) in insight.filters.iter().enumerate() {
        let at = format!("filters[{i}]");
        let before = &insight.filters[..i];
        if f.id.trim().is_empty() || before.iter().any(|g| g.id == f.id) {
            out.push(issue(format!("{at}.id"), format!("\"{}\" is not an id of its own. Give each filter its own id.", f.id)));
        }
        if let Some(first) = before.iter().position(|g| g.field == f.field) {
            out.push(issue(format!("{at}.field"), format!("\"{}\" has a filter already (filters[{first}]). A field has one filter.", f.field)));
            continue;
        }
        let found: Vec<&QueryField> = fields.values().flatten().filter(|q| q.name == f.field).collect();
        if found.is_empty() {
            if whole {
                let mut names: Vec<&str> = fields.values().flatten().map(|q| q.name.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                out.push(issue(format!("{at}.field"), format!("\"{}\" is not a field of the insight's queries (fields: {}).", f.field, names.join(", "))));
            }
            continue;
        }
        if let Some(q) = found.iter().find(|q| !f.kind.fits(q.ty)) {
            let wants = if f.kind == FilterKind::Range { "a number" } else { "a date" };
            out.push(issue(format!("{at}.kind"), format!("A {} is for {wants}; {} of {} is not one. Use \"values\".", f.kind.name(), f.field, q.table)));
            continue;
        }
        if let Some(problem) = f.default.as_ref().and_then(|d| default_problem(f.kind, d)) {
            out.push(issue(format!("{at}.default"), problem));
        }
        out.extend(crate::parameters::filter_problems(f, &insight.parameters).into_iter().map(|(part, m)| issue(format!("{at}.param.{part}"), m)));
    }
}

/// Why `d` is not a starting value of a filter of `kind`; `None` when it is.
pub fn default_problem(kind: FilterKind, d: &FilterDefault) -> Option<String> {
    use crate::{decimal::Dec, formula::date};
    let ends = [&d.from, &d.to];
    if d.during.is_some() {
        return match (kind, d.values.is_empty() && ends.iter().all(|e| e.is_none())) {
            (FilterKind::Period, true) => None,
            (FilterKind::Period, false) => Some("\"during\" stands alone: it gives both ends.".into()),
            _ => Some(format!("\"during\" is for a period, not for {}.", if kind == FilterKind::Range { "a range" } else { "a list of values" })),
        };
    }
    if kind == FilterKind::Values {
        return match (d.values.is_empty(), ends.iter().any(|e| e.is_some())) {
            (_, true) => Some("A list of values starts with \"values\", not with \"from\" and \"to\".".into()),
            (true, _) => Some("It names no value. Leave \"default\" out to start with every row.".into()),
            _ => None,
        };
    }
    if !d.values.is_empty() {
        return Some(format!("A {} starts with \"from\" and \"to\", not with \"values\".", kind.name()));
    }
    if ends.iter().all(|e| e.is_none()) {
        return Some("It has neither \"from\" nor \"to\". Leave \"default\" out to start with every row.".into());
    }
    let order = if kind == FilterKind::Range {
        if let Some(bad) = ends.into_iter().flatten().find(|e| Dec::parse(e).is_none()) {
            return Some(format!("\"{bad}\" is not a number."));
        }
        ends.map(|e| e.as_deref().and_then(Dec::parse)).into_iter().collect::<Option<Vec<_>>>().map(|v| v[0] <= v[1])
    } else {
        if let Some(bad) = ends.into_iter().flatten().find(|e| date::parse(e).is_none()) {
            return Some(format!("\"{bad}\" is not a date (YYYY-MM-DD)."));
        }
        ends.map(|e| e.as_deref().and_then(date::parse)).into_iter().collect::<Option<Vec<_>>>().map(|v| v[0] <= v[1])
    };
    (order == Some(false)).then(|| "\"from\" is after \"to\", which keeps no row.".to_string())
}

/// The warnings Publish lists but does not stop on (spec §4.4): each card whose custom ink reads below
/// 4.5:1 on its card, with the ratio. An Auto ink never does.
pub fn contrast_warnings(insight: &Insight) -> Vec<Issue> {
    use crate::contrast;
    let mut out = Vec::new();
    let theme = contrast::card_colors(&insight.theme, None);
    if theme.flagged() {
        out.push(issue("theme".into(), format!("The text color on the cards is hard to read: {}.", contrast::describe(theme.ratio))));
    }
    for (pi, page) in insight.pages.iter().enumerate() {
        for (vi, v) in page.visuals.iter().enumerate() {
            let Some(style) = v.style.as_ref() else { continue };
            let c = contrast::card_colors(&insight.theme, Some(style));
            if c.flagged() && c != theme {
                out.push(issue(format!("pages[{pi}].visuals[{vi}] ({})", v.id), format!("The text color on this card is hard to read: {}.", contrast::describe(c.ratio))));
            }
        }
    }
    out
}
