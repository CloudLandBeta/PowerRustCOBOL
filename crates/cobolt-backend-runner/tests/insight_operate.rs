// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T64 (plan §10.2 C5, P12): the installed Backend answers the operator's `insight` commands. The runner is
//! copied into `bin/` of a scratch installation, as an install script puts it, and run there with no `--folder`: it
//! works on the installation it is in, loads no Backend, and names the user who called `sudo` in the audit line.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_operate -- --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

use cobolt_insight::state::PRODUCTION;
use cobolt_insight::target::{TargetFile, TARGET_FORMAT};
use cobolt_insight::version::{folder_name, make_writable, publish_snapshot, VersionInfo};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn layout(root: &Path) {
    let folder = root.join("insights").join("sales");
    let web = root.join("web").join("insights").join("sales");
    for n in [1, 2] {
        let info = VersionInfo {
            format: 1,
            insight: "sales".into(),
            number: n,
            label: format!("v{n}"),
            notes: String::new(),
            author: "ana".into(),
            time: "2026-12-14T12:00:00Z".into(),
            draft_hash: "sha256:00".into(),
            player: "2.1.0".into(),
            contract: 3,
        };
        publish_snapshot(&folder.join("versions"), &info, &[("bundle/index.html".to_string(), format!("<p>v{n}</p>").into_bytes())]).unwrap();
        std::fs::create_dir_all(web.join(folder_name(n))).unwrap();
        std::fs::write(web.join(folder_name(n)).join("index.html"), format!("<p>v{n}</p>")).unwrap();
    }
    let t = TargetFile { format: TARGET_FORMAT, insight: "sales".into(), target: PRODUCTION.into(), live: Some(2), archived: false, versions: vec![1, 2], hash: None };
    std::fs::write(folder.join("target.toml"), t.to_toml()).unwrap();
    std::fs::write(web.join("live.json"), "{\"archived\":false,\"version\":2}\n").unwrap();
}

#[test]
fn insight_operate_the_installed_backend_answers_on_its_own_installation() {
    let root = std::env::temp_dir().join(format!("prc-insight-installed-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let _cleanup = Dir(root.clone());
    let exe = root.join("bin").join(if cfg!(windows) { "app-backend.exe" } else { "app-backend" });
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_prc-backend-runner"), &exe).unwrap();
    layout(&root);
    // Run from elsewhere: the installation is the one the executable is in, not the current folder.
    let elsewhere = std::env::temp_dir();
    let run = |args: &[&str]| {
        let o = Command::new(&exe).args(args).current_dir(&elsewhere).env("SUDO_USER", "ops").output().unwrap();
        (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };

    let (code, out, err) = run(&["insight", "list"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("sales") && out.contains("production"), "{out}");
    let (code, out, err) = run(&["insight", "activate", "sales", "--version", "1"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Version 1 of sales is live on production (was 2)"), "{out}");
    assert_eq!(std::fs::read_to_string(root.join("web/insights/sales/live.json")).unwrap().trim(), r#"{"archived":false,"version":1}"#);
    let audit = std::fs::read_to_string(root.join(cobolt_insight::operate::AUDIT_FILE)).unwrap();
    assert!(audit.contains(r#""actor":"ops""#) && audit.contains(r#""action":"activate""#), "{audit}");
    let (code, _, err) = run(&["insight", "activate", "sales", "--version", "9"]);
    assert_eq!(code, 1);
    assert!(err.contains("Version 9 of sales is not installed here"), "{err}");
    let (code, out, _) = run(&["insight", "--help"]);
    assert!(code == 0 && out.contains("app-backend insight activate <id> --version N [--reason TEXT] [--folder DIR]"), "{out}");
    let (code, out, _) = run(&["--help"]);
    assert!(code == 0 && out.contains("backend insight list|versions"), "the Backend's own usage names the commands: {out}");
    println!("T64: the installed Backend ran list, activate and two refusals on {}", root.display());
}
