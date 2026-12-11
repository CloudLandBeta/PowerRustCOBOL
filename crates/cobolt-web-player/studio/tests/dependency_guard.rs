// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Studio's lock (spec 117 T32), as the player's own guard holds the player's: the glue and the CLI on the
//! same wasm-bindgen, and nothing that needs a C toolchain, a TLS stack or a transport of its own. The Studio
//! talks only to the IDE that served it, with the browser's `fetch`.

fn lock() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).expect("the Studio's Cargo.lock")
}

fn packages(lock: &str) -> Vec<(String, String)> {
    lock.split("[[package]]")
        .skip(1)
        .filter_map(|p| {
            let field = |k: &str| p.lines().find_map(|l| l.strip_prefix(&format!("{k} = \""))?.strip_suffix('"').map(str::to_owned));
            Some((field("name")?, field("version")?))
        })
        .collect()
}

#[test]
fn the_glue_is_the_pinned_wasm_bindgen() {
    let all = packages(&lock());
    let versions: Vec<&str> = all.iter().filter(|(n, _)| n == "wasm-bindgen").map(|(_, v)| v.as_str()).collect();
    assert_eq!(versions, ["0.2.129"], "build_studio's CLI pin");
}

#[test]
fn the_studio_links_no_c_toolchain_no_tls_and_no_transport() {
    let forbidden = ["cc", "cmake", "pkg-config", "openssl", "openssl-sys", "native-tls", "ring", "rustls", "aws-lc-rs", "tokio", "hyper", "reqwest", "ureq", "web-sys", "tungstenite"];
    let all = packages(&lock());
    let bad: Vec<&String> = all.iter().map(|(n, _)| n).filter(|n| forbidden.contains(&n.as_str())).collect();
    assert!(bad.is_empty(), "{bad:?}");
    assert!(all.len() < 60, "{} packages: the Studio's closure grew; review it", all.len());
}
