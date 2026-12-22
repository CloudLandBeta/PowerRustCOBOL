// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! No folder of the machine that builds goes into what is shipped: the compiler writes source paths into a panic's
//! message, so a file would carry the builder's home folder to every reader of a page. With them rewritten, the same
//! source also gives the same file from any folder. Used by `build_player` and by the Studio's `build_studio`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `cargo` with `flags` and the paths rewritten. `root` is the repository.
pub fn without_paths(cargo: &mut Command, root: &Path, flags: &str) {
    let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).expect("a home folder"));
    let of = |var: &str, folder: &str| std::env::var_os(var).map_or_else(|| home.join(folder), PathBuf::from);
    let mut all: Vec<String> = flags.split_whitespace().map(str::to_owned).collect();
    // The last that matches is used.
    for (from, to) in [(home.clone(), "/home"), (of("RUSTUP_HOME", ".rustup"), "/rustup"), (of("CARGO_HOME", ".cargo"), "/cargo"), (root.to_path_buf(), "/powerrustcobol")] {
        all.push(format!("--remap-path-prefix={}={to}", from.display()));
    }
    // Unlike RUSTFLAGS, this takes a path with a space.
    cargo.env_remove("RUSTFLAGS").env("CARGO_ENCODED_RUSTFLAGS", all.join("\u{1f}"));
}
