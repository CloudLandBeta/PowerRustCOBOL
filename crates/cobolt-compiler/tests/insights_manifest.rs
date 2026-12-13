// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T8: the compiler's manifest mirrors read `[files] insights`, `datasources` and
//! `models` and the `[insights]` table, with spec §3.2's defaults when it is absent.

use cobolt_compiler::project_kind::{InsightsSettings, InsightsWebSettings, Isolation, WebSettings};
use cobolt_compiler::project_manifest_view;

fn manifest(name: &str, text: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cobolt-t8-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Shop.project.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn insights_the_view_reads_the_three_lists_and_the_table() {
    let path = manifest(
        "with",
        r#"[project]
name = "Shop"
version = "1.0.0"
main = ""

[files]
forms = ["forms/MAIN.cfrm"]
insights = ["insights/sales-performance-2026/insight.cins"]
datasources = ["insights/datasources/LEDGER-PG.cdsrc", "insights/datasources/CUSTMAST.cdsrc"]
models = ["insights/models/sales.csem"]

[insights]
removed_retention_days = 30
publish_requires_role = "Analyst"

[insights.web]
isolation = "off"
call_timeout_ms = 9000
"#,
    );
    let v = project_manifest_view(&path).unwrap();
    assert_eq!(v.insights, ["insights/sales-performance-2026/insight.cins"]);
    assert_eq!(v.datasources.len(), 2);
    assert_eq!(v.models, ["insights/models/sales.csem"]);
    let s = &v.insights_settings;
    assert_eq!((s.removed_retention_days, s.publish_requires_role.as_str()), (30, "Analyst"));
    assert_eq!((s.backend_config.as_str(), s.max_rows_per_query), ("insights", 50_000), "unset keys keep §3.2's defaults");
    let web = s.web.as_ref().unwrap();
    assert_eq!((web.isolation, web.call_timeout_ms), (Isolation::Off, 9000));
    assert_eq!(web.max_payload_bytes, WebSettings::default().max_payload_bytes, "an unset field takes [web]'s default");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn insights_a_manifest_without_them_reads_the_defaults() {
    let path = manifest("without", "[project]\nname = \"Shop\"\nversion = \"1.0.0\"\nmain = \"\"\n\n[files]\nforms = [\"forms/MAIN.cfrm\"]\n");
    let v = project_manifest_view(&path).unwrap();
    assert!(v.insights.is_empty() && v.datasources.is_empty() && v.models.is_empty());
    assert!(v.insights_settings.is_default());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn insights_the_table_is_left_out_while_it_holds_the_defaults() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct M {
        #[serde(default, skip_serializing_if = "InsightsSettings::is_default")]
        insights: InsightsSettings,
    }
    assert_eq!(toml::to_string(&M { insights: InsightsSettings::default() }).unwrap(), "");
    let d = InsightsSettings::default();
    assert_eq!((d.backend_config.as_str(), d.removed_retention_days, d.max_rows_per_query, d.publish_requires_role.as_str()), ("insights", 90, 50_000, "Publisher"));

    // One changed value writes that value only.
    let mut s = InsightsSettings::default();
    s.max_rows_per_query = 1000;
    assert_eq!(toml::to_string(&M { insights: s.clone() }).unwrap(), "[insights]\nmax_rows_per_query = 1000\n");
    let back: M = toml::from_str("[insights]\nmax_rows_per_query = 1000\n").unwrap();
    assert_eq!(back.insights, s);

    // [insights.web] starts from [web]'s values (spec §5.4: "the same defaults").
    let w = InsightsWebSettings::default();
    let web = WebSettings::default();
    assert_eq!((w.isolation, w.max_payload_bytes, w.call_timeout_ms), (web.isolation, web.max_payload_bytes, web.call_timeout_ms));
    assert_eq!(toml::from_str::<InsightsWebSettings>("").unwrap(), w);
}

/// T45: an earlier IDE listed the programs `backend/generated/` holds as Backend files; checked one by one, the calls
/// INSIGHT-SERVICE makes to its data programs looked unknown and Publish failed. The view never lists them.
#[test]
fn insights_the_view_leaves_out_the_generated_backend_programs() {
    let path = manifest(
        "generated",
        r#"[project]
name = "Shop"
version = "1.0.0"
main = ""

[files]
forms = ["forms/MAIN.cfrm"]
insights = ["insights/sales/insight.cins"]
backend = ["backend/src/health.cbl", "backend/generated/insights/insight-service.cbl", "backend/generated/insights/INSIGHT-QUERY.cpy", "backend/COPYBOOKS/WS-STATUS.cpy"]
"#,
    );
    let v = project_manifest_view(&path).unwrap();
    assert_eq!(v.backend, ["backend/src/health.cbl", "backend/COPYBOOKS/WS-STATUS.cpy"]);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
