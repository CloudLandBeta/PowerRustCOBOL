// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `rcrun run src/main.cbl` in a project folder: a program named by a path relative to the working directory finds the
//! project's copybooks (spec 117 T20). Its own test binary, because it changes the process's working directory.

use std::path::Path;

use cobolt_lexer::copybook::{copybook_bases, preprocess_program};
use cobolt_lexer::SourceFormat;

#[test]
fn a_program_named_relative_to_the_project_folder_finds_its_copybooks() {
    let root = std::env::temp_dir().join(format!("prc-copybook-relative-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("COPYBOOKS")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Demo.project.toml"), "").unwrap();
    std::fs::write(root.join("COPYBOOKS").join("cust.FD"), "01 CM-REC PIC X(39).\n").unwrap();
    std::env::set_current_dir(&root).unwrap();

    let program = Path::new("src/main.cbl");
    let bases = copybook_bases(program);
    assert_eq!(bases.len(), 2, "beside the program, then the project: {bases:?}");
    assert_eq!(bases[1].canonicalize().unwrap(), root.canonicalize().unwrap());
    let r = preprocess_program("       COPY \"COPYBOOKS/cust.FD\".\n", program, SourceFormat::Free).expect("a COPY is a directive");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert!(r.text.contains("01 CM-REC PIC X(39)."), "{}", r.text);
    let _ = std::fs::remove_dir_all(&root);
}
