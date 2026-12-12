// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T40: `insight_web_view` is set where a Viewer showing an insight runs its page in a
//! child web view: the `insight-view` feature on macOS or Windows. Elsewhere (Linux until a Runner
//! proves WebKitGTK as a child of an eframe window) the feature links nothing, and the Viewer keeps
//! painting the page's summary.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(insight_web_view)");
    let feature = std::env::var_os("CARGO_FEATURE_INSIGHT_VIEW").is_some();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if feature && (os == "macos" || os == "windows") {
        println!("cargo::rustc-cfg=insight_web_view");
    }
}
