// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What differs between two versions of an insight, or between a version and the draft (spec 117 §3.1, §3.4; M15).
//!
//! Both sides are what Publish freezes: the definition, the model, the data sources, the queries (prep flows) and the
//! reference tables. Pages, visuals, queries, filters and themes are paired by id, so a renamed visual is one that
//! changed and not one removed and another added. A version is checked against its hashes before it is read.

use std::collections::BTreeMap;

use cobolt_insight::model::Insight;
use cobolt_insight::version::{self, VersionInfo};
use serde_json::{json, Value};

use crate::insight::{self, InsightError};
use crate::ProjectRoot;

/// What kind of thing differs, in the order the differences are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    /// The insight's own settings: its name, how often it refreshes, the order of its pages, its player.
    Insight,
    Theme,
    Page,
    Visual,
    /// A query kept in the insight itself (one made before spec 118).
    InsightQuery,
    Filter,
    /// A query of the project (a prep flow).
    Query,
    Model,
    Source,
    Reference,
}

impl Area {
    pub fn word(self) -> &'static str {
        match self {
            Area::Insight => "insight",
            Area::Theme => "theme",
            Area::Page => "page",
            Area::Visual => "visual",
            Area::InsightQuery => "insight query",
            Area::Filter => "filter",
            Area::Query => "query",
            Area::Model => "model",
            Area::Source => "data source",
            Area::Reference => "reference table",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Removed,
    Changed,
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
        }
    }
}

/// One setting that differs: its place in the file (`layout.desktop.x`) and its text on each side; `None` where it is
/// not set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub path: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub area: Area,
    pub change: Change,
    /// What people call it: a visual's title, a page's name; empty for the insight and its theme.
    pub name: String,
    pub id: String,
    /// The page a visual is on.
    pub page: Option<String>,
    /// Empty for what was added or removed, and for a file whose text differs in its layout only.
    pub fields: Vec<Field>,
}

/// Two sides and what differs from `a` to `b`; `None` is the draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub a: Option<u32>,
    pub b: Option<u32>,
    pub differences: Vec<Difference>,
}

impl Comparison {
    pub fn to_json(&self) -> Value {
        let side = |s: Option<u32>| s.map_or(json!("draft"), |n| json!(n));
        let differences: Vec<Value> = self
            .differences
            .iter()
            .map(|d| {
                let mut v = json!({ "what": d.area.word(), "change": d.change.word() });
                for (key, text) in [("name", &d.name), ("id", &d.id)] {
                    if !text.is_empty() {
                        v[key] = json!(text);
                    }
                }
                if let Some(p) = &d.page {
                    v["page"] = json!(p);
                }
                if !d.fields.is_empty() {
                    v["fields"] = d.fields.iter().map(|f| json!({ "field": f.path, "from": f.from, "to": f.to })).collect();
                }
                v
            })
            .collect();
        json!({ "from": side(self.a), "to": side(self.b), "same": differences.is_empty(), "differences": differences })
    }
}

/// One side: the frozen files, and `version.toml` of a version.
struct Side {
    files: BTreeMap<String, Vec<u8>>,
    info: Option<VersionInfo>,
}

/// What differs from `a` to `b` in insight `id`; `None` is the draft.
pub fn compare(root: &ProjectRoot, id: &str, a: Option<u32>, b: Option<u32>) -> Result<Comparison, InsightError> {
    compared(root, id, a, b, |v| v)
}

/// The same for the Studio, a page of the browser: a query kept in the insight is compared as its dataset, so no
/// statement is in the answer (the rule of 2026-12-11). One whose text is no query of the grammar has no dataset; when
/// only such a text differs, the query is listed as changed, with no field.
pub fn compare_for_studio(root: &ProjectRoot, id: &str, a: Option<u32>, b: Option<u32>) -> Result<Comparison, InsightError> {
    let mut shown = compared(root, id, a, b, without_statements)?;
    let full = compare(root, id, a, b)?;
    for d in full.differences.into_iter().filter(|d| d.area == Area::InsightQuery) {
        if !shown.differences.iter().any(|s| s.area == d.area && s.id == d.id) {
            shown.differences.push(Difference { fields: Vec::new(), ..d });
        }
    }
    shown.differences.sort_by_key(|d| d.area);
    Ok(shown)
}

/// The definition with each query's dataset in place of its text.
fn without_statements(mut v: Value) -> Value {
    for q in v["queries"].as_array_mut().into_iter().flatten() {
        if let Ok(query) = serde_json::from_value::<cobolt_insight::model::insight::Query>(q.clone()) {
            *q = serde_json::to_value(query.for_studio().0).unwrap_or(Value::Null);
        }
        if let Some(o) = q.as_object_mut() {
            o.remove("text");
        }
    }
    v
}

fn compared(root: &ProjectRoot, id: &str, a: Option<u32>, b: Option<u32>, as_shown: impl Fn(Value) -> Value) -> Result<Comparison, InsightError> {
    if a == b {
        return Err(InsightError::Failed("Choose two versions that differ, or a version and the draft.".into()));
    }
    let (from, to) = (side(root, id, a)?, side(root, id, b)?);
    let mut out = Vec::new();
    definition(&as_shown(insight_of(&from)?), &as_shown(insight_of(&to)?), &mut out);
    if let (Some(x), Some(y)) = (&from.info, &to.info) {
        if x.player != y.player {
            let player = Field { path: "player".into(), from: Some(x.player.clone()), to: Some(y.player.clone()) };
            match out.iter_mut().find(|d| d.area == Area::Insight) {
                Some(d) => d.fields.push(player),
                None => out.push(Difference { area: Area::Insight, change: Change::Changed, name: String::new(), id: String::new(), page: None, fields: vec![player] }),
            }
        }
    }
    frozen_files(&from.files, &to.files, &mut out);
    out.sort_by_key(|d| d.area);
    Ok(Comparison { a, b, differences: out })
}

fn side(root: &ProjectRoot, id: &str, which: Option<u32>) -> Result<Side, InsightError> {
    let Some(number) = which else {
        let draft = insight::read_draft(root, id).map_err(InsightError::Invalid)?;
        return Ok(Side { files: draft.files.into_iter().collect(), info: None });
    };
    let dir = insight::verified(root, id, number)?;
    let read = |rel: &str| std::fs::read(dir.join(rel)).map_err(|e| insight::failed(format!("version {number}, {rel}: {e}")));
    let sums = read(version::SUMS)?;
    let mut files = BTreeMap::new();
    for path in String::from_utf8_lossy(&sums).lines().filter_map(|l| l.split_once("  ").map(|(_, p)| p.to_string())) {
        if path == insight::DRAFT || path == MODEL || FOLDERS.iter().any(|(folder, _)| path.starts_with(folder)) {
            let bytes = read(&path)?;
            files.insert(path, bytes);
        }
    }
    let info = VersionInfo::from_toml(&String::from_utf8_lossy(&read("version.toml")?)).map_err(insight::failed)?;
    Ok(Side { files, info: Some(info) })
}

const MODEL: &str = "model.csem";
const FOLDERS: [(&str, Area); 3] = [("datasources/", Area::Source), ("flows/", Area::Query), ("reference/", Area::Reference)];

fn insight_of(side: &Side) -> Result<Value, InsightError> {
    let text = side.files.get(insight::DRAFT).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let typed = Insight::from_json(&text).map_err(insight::failed)?;
    serde_json::to_value(typed).map_err(insight::failed)
}

/// The definition's differences. Each side is the typed insight written again, so a default that one file spells out and
/// the other leaves out is no difference.
fn definition(a: &Value, b: &Value, out: &mut Vec<Difference>) {
    let without = |v: &Value, keys: &[&str]| {
        let mut v = v.clone();
        if let Some(o) = v.as_object_mut() {
            keys.iter().for_each(|k| drop(o.remove(*k)));
        }
        v
    };
    let mut own = fields(&without(a, &["format", "id", "pages", "queries", "filters", "theme"]), &without(b, &["format", "id", "pages", "queries", "filters", "theme"]));
    let (pages_a, pages_b) = (by_id(&a["pages"]), by_id(&b["pages"]));
    own.extend(order("pages", &pages_a, &pages_b));
    changed(Area::Insight, "", "", None, own, out);
    changed(Area::Theme, "", "", None, fields(&a["theme"], &b["theme"]), out);
    paired(Area::Page, &pages_a, &pages_b, out, |x, y| {
        let mut f = fields(&without(x, &["id", "visuals"]), &without(y, &["id", "visuals"]));
        f.extend(order("visuals", &by_id(&x["visuals"]), &by_id(&y["visuals"])));
        f
    });
    // A visual is paired wherever it is: moved to another page, it is one that changed.
    let visuals = |pages: &[(String, &Value)]| -> Vec<(String, Value)> {
        let on = |p: &Value, v: &Value| {
            let mut v = v.clone();
            v["page"] = p["name"].clone();
            v
        };
        pages.iter().flat_map(|(_, p)| by_id(&p["visuals"]).into_iter().map(|(id, v)| (id, on(p, v))).collect::<Vec<_>>()).collect()
    };
    let (va, vb) = (visuals(&pages_a), visuals(&pages_b));
    paired(Area::Visual, &refs(&va), &refs(&vb), out, |x, y| fields(&without(x, &["id"]), &without(y, &["id"])));
    for (area, key) in [(Area::InsightQuery, "queries"), (Area::Filter, "filters")] {
        paired(area, &by_id(&a[key]), &by_id(&b[key]), out, |x, y| fields(&without(x, &["id"]), &without(y, &["id"])));
    }
}

/// The files beside the definition: each parsed, so a comment or a blank line is no difference to list.
fn frozen_files(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>, out: &mut Vec<Difference>) {
    let mut paths: Vec<&String> = a.keys().chain(b.keys()).collect();
    paths.sort();
    paths.dedup();
    for path in paths {
        let Some(area) = (path == MODEL).then_some(Area::Model).or_else(|| FOLDERS.iter().find(|(f, _)| path.starts_with(f)).map(|(_, a)| *a)) else { continue };
        let (x, y) = (a.get(path), b.get(path));
        if x == y {
            continue;
        }
        let parsed = |bytes: Option<&Vec<u8>>| bytes.and_then(|b| parse(path, b));
        let (x_value, y_value) = (parsed(x), parsed(y));
        let file = path.rsplit('/').next().unwrap_or(path);
        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
        let name = [&y_value, &x_value].into_iter().flatten().find_map(|v| ["label", "name"].iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()))).unwrap_or(stem).to_string();
        let change = match (x, y) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            _ => Change::Changed,
        };
        let listed = match (change, x_value, y_value) {
            (Change::Changed, Some(x), Some(y)) => {
                let f = fields(&x, &y);
                if f.is_empty() {
                    continue;
                }
                f
            }
            _ => Vec::new(),
        };
        out.push(Difference { area, change, name, id: stem.to_string(), page: None, fields: listed });
    }
}

fn parse(path: &str, bytes: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(bytes).ok()?;
    if path.ends_with(".cflow") || path.ends_with(".json") {
        return serde_json::from_str(text).ok();
    }
    if path.ends_with(".cdsrc") || path.ends_with(".csem") || path.ends_with(".toml") {
        return toml::from_str::<toml::Value>(text).ok().and_then(|v| serde_json::to_value(v).ok());
    }
    None
}

fn refs(v: &[(String, Value)]) -> Vec<(String, &Value)> {
    v.iter().map(|(id, v)| (id.clone(), v)).collect()
}

/// The elements of a list and their ids, in the list's order.
fn by_id(list: &Value) -> Vec<(String, &Value)> {
    list.as_array().into_iter().flatten().filter_map(|v| v["id"].as_str().map(|id| (id.to_string(), v))).collect()
}

/// A field for the order of `what`, when both sides hold the same elements in another order.
fn order(what: &str, a: &[(String, &Value)], b: &[(String, &Value)]) -> Option<Field> {
    let kept = |x: &[(String, &Value)], y: &[(String, &Value)]| x.iter().filter(|(id, _)| y.iter().any(|(o, _)| o == id)).map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let (x, y) = (kept(a, b), kept(b, a));
    (x != y).then(|| Field { path: format!("{what}.order"), from: Some(shown(&x.join(", "))), to: Some(shown(&y.join(", "))) })
}

fn changed(area: Area, name: &str, id: &str, page: Option<String>, fields: Vec<Field>, out: &mut Vec<Difference>) {
    if !fields.is_empty() {
        out.push(Difference { area, change: Change::Changed, name: name.to_string(), id: id.to_string(), page, fields });
    }
}

/// Lists what was removed from `a`, then what was added or changed in `b`, in the order each side has them.
fn paired(area: Area, a: &[(String, &Value)], b: &[(String, &Value)], out: &mut Vec<Difference>, differ: impl Fn(&Value, &Value) -> Vec<Field>) {
    let name = |v: &Value| ["title", "label", "name"].iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty())).unwrap_or_default().to_string();
    let page = |v: &Value| (area == Area::Visual).then(|| v["page"].as_str().unwrap_or_default().to_string());
    for (id, v) in a.iter().filter(|(id, _)| !b.iter().any(|(o, _)| o == id)) {
        out.push(Difference { area, change: Change::Removed, name: name(v), id: id.clone(), page: page(v), fields: Vec::new() });
    }
    for (id, v) in b {
        match a.iter().find(|(o, _)| o == id) {
            None => out.push(Difference { area, change: Change::Added, name: name(v), id: id.clone(), page: page(v), fields: Vec::new() }),
            Some((_, was)) => changed(area, &name(v), id, page(v), differ(was, v), out),
        }
    }
}

/// Every setting that differs between two values, by its place in them.
fn fields(a: &Value, b: &Value) -> Vec<Field> {
    let (mut x, mut y) = (BTreeMap::new(), BTreeMap::new());
    flatten("", a, &mut x);
    flatten("", b, &mut y);
    let mut paths: Vec<&String> = x.keys().chain(y.keys()).collect();
    paths.sort();
    paths.dedup();
    paths.into_iter().filter(|p| x.get(*p) != y.get(*p)).map(|p| Field { path: p.clone(), from: x.get(p).map(|t| shown(t)), to: y.get(p).map(|t| shown(t)) }).collect()
}

/// A list whose elements all have an id, a name or a kind of their own (a paper page's bands) is walked by it, so one inserted at the top does not make every other
/// one differ; any other list is one value.
fn flatten(at: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    let below = |key: &str| if at.is_empty() { key.to_string() } else { format!("{at}.{key}") };
    match v {
        Value::Null => {}
        Value::Object(o) => o.iter().for_each(|(k, v)| flatten(&below(k), v, out)),
        Value::Array(list) => {
            let key = |v: &Value| {
                let named = ["id", "name", "column", "kind"].iter().find_map(|k| v[*k].as_str().map(str::to_string));
                // A group's band: `groupHeader.0`.
                named.or_else(|| v["kind"].as_object().and_then(|o| o.iter().next()).map(|(k, level)| format!("{k}.{level}")))
            };
            let keys: Vec<String> = list.iter().filter_map(key).collect();
            let unique = keys.iter().collect::<std::collections::BTreeSet<_>>().len() == list.len();
            if !list.is_empty() && keys.len() == list.len() && unique {
                keys.iter().zip(list).for_each(|(k, v)| flatten(&below(k), v, out));
            } else if !list.is_empty() {
                out.insert(at.to_string(), v.to_string());
            }
        }
        Value::String(s) => drop(out.insert(at.to_string(), s.clone())),
        other => drop(out.insert(at.to_string(), other.to_string())),
    }
}

/// The longest text a side of a field shows: a picture or a theme's CSS is pages long.
const LONGEST: usize = 120;

fn shown(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.char_indices().nth(LONGEST) {
        Some((i, _)) => format!("{}…", &one_line[..i]),
        None => one_line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_walked_by_its_ids_and_a_long_text_is_cut() {
        let a = json!({"nodes": [{"id": "s", "kind": "source"}, {"id": "o", "kind": "output"}], "sizes": [1, 2]});
        let b = json!({"nodes": [{"id": "f", "kind": "filter"}, {"id": "s", "kind": "source"}, {"id": "o", "kind": "output", "label": "x".repeat(500)}], "sizes": [1, 3]});
        let f = fields(&a, &b);
        assert_eq!(f.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["nodes.f.id", "nodes.f.kind", "nodes.o.label", "sizes"], "nothing about the source, which only moved down");
        assert_eq!((f[3].from.as_deref(), f[3].to.as_deref()), (Some("[1,2]"), Some("[1,3]")));
        assert_eq!(f[2].to.as_ref().unwrap().chars().count(), LONGEST + 1);
        assert!(f[0].from.is_none());
    }

    #[test]
    fn a_paper_page_is_walked_by_its_bands_and_elements() {
        let page = |x: f64, more: Value| {
            json!({ "paper": { "bands": [
                { "kind": { "groupHeader": 0 }, "height": 20.0, "elements": [{ "id": "g", "x": 0.0 }] },
                { "kind": "detail", "height": 20.0, "elements": [{ "id": "m", "x": x }, more] },
            ] } })
        };
        let f = fields(&page(0.0, json!({ "id": "r", "x": 9.0 })), &page(8.0, json!({ "id": "n", "x": 9.0 })));
        let paths: Vec<&str> = f.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["paper.bands.detail.elements.m.x", "paper.bands.detail.elements.n.id", "paper.bands.detail.elements.n.x", "paper.bands.detail.elements.r.id", "paper.bands.detail.elements.r.x"]);
        let g = |h: f64| json!({ "bands": [{ "kind": { "groupFooter": 1 }, "height": h }, { "kind": { "groupFooter": 0 } }] });
        assert_eq!(fields(&g(1.0), &g(2.0))[0].path, "bands.groupFooter.1.height");
    }
}
