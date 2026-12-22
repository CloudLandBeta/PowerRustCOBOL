// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The official sanctions lists, read from files downloaded from their publishers (spec 118 T13). Ignored: the lists
//! are not in the repository, and never should be. With `SDN_XML.ZIP` and the EU's CSV in a folder:
//!
//! `PRC_SANCTIONS_DIR=<folder> cargo test -p cobolt-project-tools --test sanctions_official -- --ignored --nocapture`

use cobolt_project_tools::sanctions::{table, List};

#[test]
#[ignore = "needs the official lists, downloaded, in PRC_SANCTIONS_DIR"]
fn the_official_files_are_read_whole() {
    let dir = std::path::PathBuf::from(std::env::var("PRC_SANCTIONS_DIR").expect("PRC_SANCTIONS_DIR"));
    for list in List::ALL {
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(if list == List::Ofac { "zip" } else { "csv" })) && !p.ends_with("out.csv"))
            .unwrap_or_else(|| panic!("no file of {}", list.title()));
        let t = table(list, &std::fs::read(&file).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let (_, rows) = cobolt_insight::enrich::read_csv(std::str::from_utf8(&t.csv).unwrap()).unwrap();
        let entries: std::collections::HashSet<&str> = rows.iter().map(|r| r[4].as_str()).collect();
        println!("{}: {} names of {} entries, dated {:?}, {} bytes", list.name(), rows.len(), entries.len(), t.release, t.csv.len());
        assert!(rows.len() > 10_000 && entries.len() > 3_000);
        if let Ok(out) = std::env::var("PRC_SANCTIONS_OUT") {
            std::fs::write(std::path::Path::new(&out).join(format!("{}.csv", list.name())), &t.csv).unwrap();
        }
    }
}
