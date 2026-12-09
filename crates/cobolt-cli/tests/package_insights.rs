// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T8: `rcrun package` of a Desktop project carries its Visual Insights files — the
//! drafts, data sources and models of `[files]` — as the IDE's project ZIP does.

use std::process::Command;

#[test]
fn package_carries_the_insights_lists() {
    let dir = std::env::temp_dir().join(format!("prc-117-t8-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files = [
        "src/MAIN.cbl",
        "insights/sales/insight.cins",
        "insights/datasources/LEDGER-PG.cdsrc",
        "insights/models/sales.csem",
    ];
    for f in files {
        let path = dir.join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, f).unwrap();
    }
    let manifest = dir.join("Shop.project.toml");
    std::fs::write(
        &manifest,
        "[project]\nname = \"Shop\"\nversion = \"1.0.0\"\nmain = \"src/MAIN.cbl\"\n\n[files]\n\
         sources = [\"src/MAIN.cbl\"]\ninsights = [\"insights/sales/insight.cins\"]\n\
         datasources = [\"insights/datasources/LEDGER-PG.cdsrc\"]\nmodels = [\"insights/models/sales.csem\"]\n\n\
         [insights]\nremoved_retention_days = 30\n",
    )
    .unwrap();
    let out_zip = dir.join("shop.zip");
    let out = Command::new(env!("CARGO_BIN_EXE_rcrun"))
        .args(["package", manifest.to_str().unwrap(), "--output", out_zip.to_str().unwrap()])
        .output()
        .expect("rcrun starts");
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&out_zip).unwrap()).unwrap();
    for f in files {
        let mut entry = zip.by_name(f).unwrap_or_else(|_| panic!("{f} is in the package"));
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
        assert_eq!(text, f);
    }
    let _ = std::fs::remove_dir_all(dir);
}
