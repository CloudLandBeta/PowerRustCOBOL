// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! *New Model* (spec 117 §3.1, divergence 23): a starter semantic model, `insights/models/<name>.csem`, over every
//! data source of the project, so the first insight has something to read. It is a start, written to be edited:
//!
//! - each visible column of each logical table is a field: a **measure** added up with `SUM` when it is a
//!   number and not one of the table's keys, otherwise a **dimension**; a hidden column (a key kept for
//!   joining) is not a field;
//! - a field is named after its column; when another table already gave that name, after the table and the
//!   column (`tickets_month`), since a model's names are unique;
//! - a table **joins** another (left join, so no row of the first is lost) when it has a column named after
//!   the other table's one key;
//! - no row or column policy: who may see what is the developer's to write (§10).
//!
//! It is written only when every data source reads and the model passes its own check.

use std::collections::BTreeSet;
use std::path::Path;

use cobolt_insight::model::datasource::{ColumnType, DataSource};
use cobolt_insight::model::semantic::{Aggregation, Better, Dimension, JoinType, Measure, ModelJoin, SemanticModel, ValueFormat, SEMANTIC_FORMAT};

use crate::host::{FileList, ProjectHost};
use crate::insight::{failed, rel, write_atomically, InsightError};
use crate::insight_draft::id_for;
use crate::root::ProjectRoot;

/// *Order date* from `order_date`.
pub fn label_for(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The starter model `name` over `sources` (see the module's rules).
pub fn starter(name: &str, sources: &[DataSource]) -> SemanticModel {
    let mut taken = BTreeSet::new();
    let mut dimensions = Vec::new();
    let mut measures = Vec::new();
    for ds in sources {
        let t = &ds.table;
        for c in t.columns.iter().filter(|c| !c.hidden) {
            let mut field = c.name.clone();
            if taken.contains(&field) {
                field = format!("{}_{}", t.name, c.name);
                let base = field.clone();
                let mut n = 2;
                while taken.contains(&field) {
                    field = format!("{base}_{n}");
                    n += 1;
                }
            }
            taken.insert(field.clone());
            let column = (field != c.name).then(|| c.name.clone());
            let number = matches!(c.kind, ColumnType::Integer | ColumnType::Decimal);
            if number && !t.keys.contains(&c.name) {
                measures.push(Measure {
                    label: label_for(&c.name),
                    name: field,
                    table: t.name.clone(),
                    column,
                    agg: Aggregation::Sum,
                    format: if c.kind == ColumnType::Integer { ValueFormat::Int } else { ValueFormat::Dec },
                    better: Better::Up,
                    synonyms: Vec::new(),
                });
            } else {
                dimensions.push(Dimension { label: label_for(&c.name), name: field, table: t.name.clone(), column, synonyms: Vec::new() });
            }
        }
    }
    let mut joins: Vec<ModelJoin> = Vec::new();
    for a in sources {
        for b in sources {
            let (a, b) = (&a.table, &b.table);
            let [key] = b.keys.as_slice() else { continue };
            if a.name == b.name || !a.columns.iter().any(|c| &c.name == key) {
                continue;
            }
            // One join per pair of tables: the first found, in the project's order.
            if joins.iter().any(|j| (j.left == a.name && j.right == b.name) || (j.left == b.name && j.right == a.name)) {
                continue;
            }
            joins.push(ModelJoin { left: a.name.clone(), right: b.name.clone(), on: vec![(key.clone(), key.clone())], kind: JoinType::Left });
        }
    }
    SemanticModel { format: SEMANTIC_FORMAT, name: name.to_string(), dimensions, measures, joins, row_policies: Vec::new(), column_policies: Vec::new() }
}

/// A file stem from a name, `-2`… when one is taken.
fn free_stem(models: &Path, name: &str) -> String {
    let base = match id_for(name) {
        s if s == "insight" => "model".to_string(),
        s => s,
    };
    let taken = |s: &str| models.join(format!("{s}.csem")).exists();
    if !taken(&base) {
        return base;
    }
    (2..10_000).map(|n| format!("{base}-{n}")).find(|c| !taken(c)).unwrap_or_else(|| format!("{base}-new"))
}

/// What in `model` does not resolve against `sources` (T37): each dimension's and measure's table is a source's
/// logical table and its column one of that table's; each join's tables and columns; each row policy's table and
/// column. [`SemanticModel::from_toml`] checks what the model can alone; this is the check across files, which
/// `model_apply_patch` makes before it writes, and `model_describe` and validation (so Publish) report.
pub fn unresolved(model: &SemanticModel, sources: &[DataSource]) -> Vec<String> {
    let table = |name: &str| sources.iter().find(|s| s.table.name.eq_ignore_ascii_case(name));
    let has = |t: &DataSource, column: &str| t.table.columns.iter().any(|c| c.name.eq_ignore_ascii_case(column));
    let mut out = Vec::new();
    let column_of = |what: &str, name: &str, t: &str, column: &str, out: &mut Vec<String>| match table(t) {
        None => out.push(format!("{what} {name}: no data source has the table {t}")),
        Some(ds) if !has(ds, column) => out.push(format!("{what} {name}: the table {t} ({}) has no column {column}", ds.name)),
        Some(_) => {}
    };
    for d in &model.dimensions {
        column_of("the dimension", &d.name, &d.table, d.column.as_deref().unwrap_or(&d.name), &mut out);
    }
    for m in &model.measures {
        column_of("the measure", &m.name, &m.table, m.column.as_deref().unwrap_or(&m.name), &mut out);
    }
    for j in &model.joins {
        let name = format!("{} → {}", j.left, j.right);
        for (l, r) in &j.on {
            column_of("the join", &name, &j.left, l, &mut out);
            column_of("the join", &name, &j.right, r, &mut out);
        }
        if j.on.is_empty() {
            for t in [&j.left, &j.right] {
                if table(t).is_none() {
                    out.push(format!("the join {name}: no data source has the table {t}"));
                }
            }
        }
    }
    for p in &model.row_policies {
        column_of("the row policy on", &p.claim, &p.table, &p.column, &mut out);
    }
    out.dedup();
    out
}

/// The project's data sources, in the manifest's order, and the problems of those that cannot be read.
pub fn project_sources(root: &ProjectRoot) -> Result<(Vec<DataSource>, Vec<String>), String> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for r in &view.datasources {
        match root.resolve(r).map_err(|e| e.to_string()).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string())).and_then(|t| DataSource::from_toml(&t).map_err(|e| e.to_string())) {
            Ok(ds) => out.push(ds),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    Ok((out, problems))
}

/// The ids of the insights that read the model at `rel`.
pub fn readers(root: &ProjectRoot, rel: &str) -> Result<Vec<String>, String> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in &view.insights {
        let insight = root.resolve(r).ok().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| cobolt_insight::model::Insight::from_json(&t).ok());
        if let Some(i) = insight.filter(|i| i.model.as_deref() == Some(rel)) {
            out.push(i.id);
        }
    }
    Ok(out)
}

/// What the file that held `before` becomes when it holds `model`: its leading comment, which is the
/// developer's, then the model as it writes itself.
pub fn text_over(before: &str, model: &SemanticModel) -> String {
    let head: String = before.lines().take_while(|l| l.trim_start().starts_with('#') || l.trim().is_empty()).map(|l| format!("{l}\n")).collect();
    format!("{head}{}", model.to_toml())
}

/// Why `model` may not be written over `sources`; empty when it may: the model's own check (what every
/// reader makes) and the check across files ([`unresolved`]). `model_apply_patch` refuses a change over them;
/// [`save`] refuses while there are any.
pub fn refusals(model: &SemanticModel, sources: &[DataSource]) -> Vec<String> {
    if let Err(e) = SemanticModel::from_toml(&model.to_toml()) {
        return vec![e.to_string()];
    }
    let mut out = Vec::new();
    if let Err(e) = cobolt_insight::fields::Catalog::new(sources, Some(model)) {
        out.push(e.message);
    }
    out.extend(unresolved(model, sources));
    out
}

/// What [`save`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The model as written, read back.
    pub model: SemanticModel,
    /// `false` when the file already held this model: nothing was written.
    pub changed: bool,
    /// The file, absolute.
    pub path: std::path::PathBuf,
}

/// Writes `model` to the model file `rel` (`insights/models/sales.csem`), the one way both the IDE's model
/// editor and `model_apply_patch` change a model: its name stays the file's, the leading comment is kept, and it
/// is written only when it checks and resolves against the project's data sources ([`refusals`]) and differs
/// from what the file holds.
pub fn save(root: &ProjectRoot, rel: &str, model: &SemanticModel) -> Result<Saved, String> {
    let path = root.resolve(rel).map_err(|e| e.to_string())?;
    let before = std::fs::read_to_string(&path).map_err(|e| format!("{rel}: {e}"))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    if model.name != stem {
        return Err(format!("name: a model's name is its file's, “{stem}”; it cannot be changed"));
    }
    let text = text_over(&before, model);
    let back = SemanticModel::from_toml(&text).map_err(|e| format!("the model does not check: {e}"))?;
    let (sources, _) = project_sources(root)?;
    let refused = refusals(&back, &sources);
    if !refused.is_empty() {
        return Err(format!("the model does not resolve against the data sources:\n- {}", refused.join("\n- ")));
    }
    if SemanticModel::from_toml(&before).is_ok_and(|m| m == back) {
        return Ok(Saved { model: back, changed: false, path });
    }
    write_atomically(&path, text.as_bytes()).map_err(|e| format!("{rel}: {e}"))?;
    Ok(Saved { model: back, changed: true, path })
}

/// *New Model*: writes the starter model named `name` and lists it with the project's models through the
/// host. Answers its project path (`insights/models/sales.csem`).
pub fn create<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str) -> Result<String, InsightError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("A model needs a name."));
    }
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    if view.datasources.is_empty() {
        return Err(failed("A model names the fields of the project's data sources, and this project has none yet. Add a data source first."));
    }
    let mut sources = Vec::new();
    let mut problems = Vec::new();
    for r in &view.datasources {
        let text = root.resolve(r).map_err(|e| e.to_string()).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string()));
        match text.and_then(|t| DataSource::from_toml(&t).map_err(|e| e.to_string())) {
            Ok(ds) => sources.push(ds),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    if !problems.is_empty() {
        return Err(InsightError::Invalid(problems));
    }
    let dir = root.dir().join("insights").join("models");
    let stem = free_stem(&dir, name);
    let model = starter(&stem, &sources);
    let text = model.to_toml();
    // What is written must read back: the same check every reader makes.
    SemanticModel::from_toml(&text).map_err(|e| failed(format!("the starter model does not check: {e}")))?;
    let path = dir.join(format!("{stem}.csem"));
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("{}: {e}", rel(root, &dir))))?;
    write_atomically(&path, text.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    let r = rel(root, &path);
    if let Err(e) = host.record(&r, FileList::Models) {
        let _ = std::fs::remove_file(&path);
        return Err(failed(e));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(toml: &str) -> DataSource {
        DataSource::from_toml(toml).unwrap()
    }

    #[test]
    fn a_starter_model_names_every_visible_column_once_and_joins_on_keys() {
        let ledger = source(
            "format = 1\nname = \"LEDGER\"\nkind = \"csv\"\npath = \"l.csv\"\n[table]\nname = \"ledger\"\ncolumns = [\
             {name = \"month\", type = \"text\"}, {name = \"cust_id\", type = \"integer\", hidden = true}, \
             {name = \"revenue\", type = \"decimal\"}, {name = \"orders\", type = \"integer\"}]\n",
        );
        let customers = source(
            "format = 1\nname = \"CUSTMAST\"\nkind = \"csv\"\npath = \"c.csv\"\n[table]\nname = \"customers\"\nkeys = [\"cust_id\"]\ncolumns = [\
             {name = \"cust_id\", type = \"integer\"}, {name = \"region\", type = \"text\"}, {name = \"month\", type = \"date\"}]\n",
        );
        let m = starter("sales", &[ledger, customers]);
        let dims: Vec<(&str, &str, Option<&str>)> = m.dimensions.iter().map(|d| (d.name.as_str(), d.table.as_str(), d.column.as_deref())).collect();
        assert_eq!(
            dims,
            [("month", "ledger", None), ("cust_id", "customers", None), ("region", "customers", None), ("customers_month", "customers", Some("month"))],
            "a key is a dimension even when it is a number; a name already taken is prefixed with the table"
        );
        let measures: Vec<(&str, ValueFormat)> = m.measures.iter().map(|x| (x.name.as_str(), x.format)).collect();
        assert_eq!(measures, [("revenue", ValueFormat::Dec), ("orders", ValueFormat::Int)], "the hidden key is not a field");
        assert!(m.measures.iter().all(|x| x.agg == Aggregation::Sum));
        assert_eq!(m.dimensions[3].label, "Month");
        assert_eq!(m.joins.len(), 1);
        assert_eq!((m.joins[0].left.as_str(), m.joins[0].right.as_str(), m.joins[0].kind), ("ledger", "customers", JoinType::Left));
        assert_eq!(m.joins[0].on, [("cust_id".to_string(), "cust_id".to_string())]);
        assert!(m.row_policies.is_empty() && m.column_policies.is_empty(), "policies are the developer's to write");
        SemanticModel::from_toml(&m.to_toml()).expect("it passes its own check");
    }

    #[test]
    fn labels_read_as_words() {
        assert_eq!(label_for("order_date"), "Order date");
        assert_eq!(label_for("csat"), "Csat");
    }
}
