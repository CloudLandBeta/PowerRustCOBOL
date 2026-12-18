// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Whether an insight's own page (`/insights/<id>/`, spec 117 T62) must ask who is reading it.
//!
//! "An insight with security policies always does" (§10). The page shows whichever version is live, and an
//! operator moves the live pointer without a new Build (`activate`), so the answer covers every version that could
//! become live: the draft's model and the frozen model of each published version. A model that cannot be read counts
//! as restricted: the page asks for a sign-in rather than show a restricted insight to anyone.
//!
//! Sign-in is the user's experience only. The boundary stays the Backend, which applies the policies to the claims of
//! the token each call carries.

use std::path::Path;

use crate::model::insight::Insight;
use crate::model::semantic::SemanticModel;

/// Whether the insight at `insight_rel` (`insights/<id>/insight.cins`, a project path) of the project at
/// `project_dir` must be read signed in: its draft's model or a published version's frozen model has a row or
/// column policy, or one of them cannot be read.
pub fn page_requires_sign_in(project_dir: &Path, insight_rel: &str) -> bool {
    let restricted = |text: Option<String>| text.map_or(true, |t| SemanticModel::from_toml(&t).map_or(true, |m| m.has_policies()));
    let draft = project_dir.join(insight_rel);
    let model = std::fs::read_to_string(&draft).ok().and_then(|t| Insight::from_json(&t).ok()).map(|i| i.model);
    if restricted(model.and_then(|m| std::fs::read_to_string(project_dir.join(m)).ok())) {
        return true;
    }
    let Some(versions) = draft.parent().map(|d| d.join("versions")) else { return true };
    let Ok(entries) = std::fs::read_dir(&versions) else { return false };
    entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name().to_string_lossy().starts_with('v'))
        .any(|e| restricted(std::fs::read_to_string(e.path().join("model.csem")).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "format = 1\nname = \"sales\"\n";

    /// A scratch project, removed when dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project(draft_model: &str, versions: &[&str]) -> Scratch {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = Scratch(std::env::temp_dir().join(format!("cobolt-insight-sign-in-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))));
        let root = dir.path();
        std::fs::create_dir_all(root.join("insights/models")).unwrap();
        std::fs::create_dir_all(root.join("insights/sales")).unwrap();
        std::fs::write(root.join("insights/models/sales.csem"), draft_model).unwrap();
        let cins = serde_json::json!({ "format": 1, "id": "sales", "name": "Sales", "model": "insights/models/sales.csem", "pages": [{ "id": "p1", "name": "Overview", "visuals": [] }] });
        std::fs::write(root.join("insights/sales/insight.cins"), cins.to_string()).unwrap();
        for (i, m) in versions.iter().enumerate() {
            let v = root.join(format!("insights/sales/versions/v{:04}", i + 1));
            std::fs::create_dir_all(&v).unwrap();
            std::fs::write(v.join("model.csem"), m).unwrap();
        }
        dir
    }

    fn restricted_model() -> String {
        format!(
            "{OPEN}\n[[dimensions]]\nname = \"region\"\nlabel = \"Region\"\ntable = \"customers\"\n\n[[row_policies]]\ntable = \"customers\"\ncolumn = \"region\"\nclaim = \"regions\"\n"
        )
    }

    #[test]
    fn a_page_asks_for_a_sign_in_when_any_version_that_could_be_live_is_restricted() {
        let restricted = restricted_model();
        assert!(SemanticModel::from_toml(&restricted).expect("the test's model reads").has_policies());
        let cases: [(&str, &str, &[&str], bool); 5] = [
            ("no policy anywhere", OPEN, &[OPEN, OPEN], false),
            ("the draft is restricted", &restricted, &[OPEN], true),
            ("an older version is restricted: an operator may make it live", OPEN, &[&restricted, OPEN], true),
            ("a version's model does not read", OPEN, &["not toml ["], true),
            ("never published, an open draft", OPEN, &[], false),
        ];
        for (what, draft, versions, want) in cases {
            let p = project(draft, versions);
            assert_eq!(page_requires_sign_in(p.path(), "insights/sales/insight.cins"), want, "{what}");
        }
        let p = project(OPEN, &[]);
        assert!(page_requires_sign_in(p.path(), "insights/missing/insight.cins"), "a draft that does not read counts as restricted");
    }
}
