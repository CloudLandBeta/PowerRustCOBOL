// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the Studio works on (spec 117 T34): the insight as `api/insight` answers it, and the catalog of
//! `api/catalog` (the model and the project's data sources), read into `cobolt-insight`'s own types so the
//! Studio checks a query exactly as Publish and INSIGHT-SERVICE do.

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::{Insight, Visual};
use cobolt_insight::model::semantic::SemanticModel;
use serde::Deserialize;
use serde_json::Value;

/// The default of `[insights] max_rows_per_query` (§3.2).
pub const DEFAULT_MAX_ROWS: u64 = 50_000;

#[derive(Debug, Clone)]
pub struct Doc {
    pub insight: Insight,
    /// Why it cannot be changed, if it cannot.
    pub read_only: Option<String>,
    pub sources: Vec<DataSource>,
    pub model: Option<SemanticModel>,
    /// Files of the catalog that could not be read.
    pub problems: Vec<String>,
    pub max_rows: u64,
}

#[derive(Deserialize)]
struct SourceEntry {
    source: DataSource,
}

impl Doc {
    /// From `{"opened": <api/insight>, "catalog": <api/catalog>}`.
    pub fn from_value(v: &Value) -> Result<Doc, String> {
        let opened = v.get("opened").ok_or("no \"opened\"")?;
        let insight: Insight = serde_json::from_value(opened.get("insight").cloned().unwrap_or(Value::Null)).map_err(|e| format!("the insight: {e}"))?;
        let read_only = opened.get("readOnly").and_then(Value::as_str).map(str::to_string);
        let catalog = v.get("catalog").cloned().unwrap_or(Value::Null);
        let sources: Vec<SourceEntry> = serde_json::from_value(catalog.get("sources").cloned().unwrap_or(Value::Array(Vec::new()))).map_err(|e| format!("the data sources: {e}"))?;
        let model = match catalog.get("model") {
            None | Some(Value::Null) => None,
            Some(m) => Some(serde_json::from_value(m.clone()).map_err(|e| format!("the model: {e}"))?),
        };
        let problems = catalog.get("problems").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let max_rows = catalog.get("maxRows").and_then(Value::as_u64).unwrap_or(DEFAULT_MAX_ROWS);
        Ok(Doc { insight, read_only, sources: sources.into_iter().map(|e| e.source).collect(), model, problems, max_rows })
    }

    pub fn catalog(&self) -> Result<Catalog<'_>, String> {
        Catalog::new(&self.sources, self.model.as_ref()).map_err(|e| e.message)
    }

    /// The visuals that read query `id`, in page order.
    pub fn visuals_of(&self, id: &str) -> Vec<&Visual> {
        self.insight.pages.iter().flat_map(|p| p.visuals.iter()).filter(|v| v.query == id).collect()
    }
}
