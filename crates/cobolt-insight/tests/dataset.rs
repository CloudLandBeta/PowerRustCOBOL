// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T52: every query an example insight stores is a dataset the Studio can show, and the dataset is stored back
//! as the same query, in the query's own language.

use std::path::Path;

use cobolt_insight::dataset::Dataset;
use cobolt_insight::model::insight::Insight;

/// Every `insight.cins` under `examples/`, project by project.
fn example_insights() -> Vec<std::path::PathBuf> {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut out = Vec::new();
    for project in std::fs::read_dir(&examples).unwrap().flatten() {
        let Ok(insights) = std::fs::read_dir(project.path().join("insights")) else { continue };
        for i in insights.flatten() {
            let draft = i.path().join("insight.cins");
            if draft.is_file() {
                out.push(draft);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn every_example_query_is_a_dataset_and_back() {
    let drafts = example_insights();
    assert!(drafts.iter().any(|d| d.ends_with("PowerInsights/insights/sales-performance-2026/insight.cins")), "{drafts:?}");
    let mut seen = 0;
    for draft in &drafts {
        let insight = Insight::from_json(&std::fs::read_to_string(draft).unwrap()).unwrap();
        for q in &insight.queries {
            let parsed = q.parsed().unwrap_or_else(|e| panic!("{}: {}: {e}", draft.display(), q.id));
            let ds = Dataset::of(&parsed);
            assert_eq!(ds.query().unwrap(), parsed, "{}: {}", draft.display(), q.id);
            // As the Studio is given it, and as the IDE stores what the Studio sends back.
            let (shown, problem) = q.for_studio();
            assert_eq!((problem, shown.text.as_str(), shown.dataset.as_ref()), (None, "", Some(&ds)), "{}: {}", draft.display(), q.id);
            let mut stored = shown.clone();
            stored.settle();
            assert_eq!(stored.dataset, None);
            assert_eq!(stored.parsed().unwrap(), parsed, "{}: {}: {}", draft.display(), q.id, stored.text);
            seen += 1;
        }
    }
    assert!(seen >= 2, "{seen} queries");
}
