// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T25 (R4, A2, A9): a Visual Insights bundle of the PowerInsights example.
//!
//! ```text
//! cargo test -p cobolt-web-bundle --test insight -- --nocapture
//! ```

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_web_bundle::hash;
use cobolt_web_bundle::insight::{assemble_insight_bundle, physical_names, verify_insight_bundle, InsightBundleInput};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn sources() -> Vec<DataSource> {
    ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("examples/PowerInsights/insights/datasources/{n}.cdsrc"))).unwrap()).collect()
}

/// The example's queries.
fn queries() -> Vec<cobolt_insight::model::Query> {
    Insight::from_json(&read("examples/PowerInsights/insights/sales-performance-2026/insight.cins")).unwrap().queries
}

fn doc_with(change: impl FnOnce(&mut Insight)) -> PlayerDoc {
    let sources = sources();
    let model = SemanticModel::from_toml(&read("examples/PowerInsights/insights/models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&read("examples/PowerInsights/insights/sales-performance-2026/insight.cins")).unwrap();
    change(&mut insight);
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap()
}

struct Part {
    js: Vec<u8>,
    wasm: Vec<u8>,
    player: String,
}

fn part() -> Part {
    let dir = format!("{ROOT}/assets/web-player");
    let build: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/player-build.json")).unwrap()).unwrap();
    Part {
        js: std::fs::read(format!("{dir}/parts/insight/insight.js")).unwrap(),
        wasm: std::fs::read(format!("{dir}/parts/insight/insight_bg.wasm")).unwrap(),
        player: build["versions"]["player"].as_str().unwrap_or_default().to_string(),
    }
}

fn input<'a>(doc: &'a PlayerDoc, sources: &'a [DataSource], p: &'a Part) -> InsightBundleInput<'a> {
    // The example's queries, for the scan; leaked once so a test's input can borrow them.
    let queries: &'static [cobolt_insight::model::Query] = Box::leak(queries().into_boxed_slice());
    InsightBundleInput { doc, sources, queries, version: 3, player: &p.player, part_js: &p.js, part_wasm: &p.wasm, entropy_len: 0 }
}

/// A2, R4: the bundle has its files, `manifest.json` lists every other one with its SHA-256, and
/// the check a host makes before it runs one (A20) passes, then refuses a changed file.
#[test]
fn the_example_bundles_with_a_manifest_of_its_hashes() {
    let (doc, sources, p) = (doc_with(|_| {}), sources(), part());
    let b = assemble_insight_bundle(&input(&doc, &sources, &p)).unwrap();
    let paths: Vec<&str> = b.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["index.html", "insight.css", "index.js", "insight.js", "insight.wasm", "insight.json", "manifest.json"]);
    // The mobile shell (its own workspace) answers these files and no others (M12): one it leaves out is a page that
    // does not start.
    let shell = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-mobile-shell/src/lib.rs")).unwrap();
    assert!(shell.contains(&format!("const INSIGHT_PAGE: [&str; {}] = {paths:?};", paths.len())), "INSIGHT_PAGE is not {paths:?}");
    let m = &b.manifest;
    assert_eq!((m["insight"].as_str(), m["version"].as_u64(), m["service"].as_str(), m["contract"].as_u64()), (Some("sales-performance-2026"), Some(3), Some("INSIGHT-SERVICE"), Some(3)));
    assert!(!p.player.is_empty() && m["player"] == p.player.as_str(), "the player it needs: {}", m["player"]);
    let listed = m["files"].as_object().unwrap();
    assert_eq!(listed.len(), 6, "every file but the manifest");
    for f in b.files.iter().filter(|f| f.path != "manifest.json") {
        assert_eq!(listed[&f.path], hash::sha256_hex(&f.bytes), "{}", f.path);
    }
    // The page: a strict CSP, no inline script or style, and SRI on what it loads.
    let html = String::from_utf8(b.file("index.html").unwrap().bytes.clone()).unwrap();
    assert!(html.contains("script-src 'self' 'wasm-unsafe-eval'; style-src 'self'"), "{html}");
    assert!(html.contains(&hash::sri(&b.file("index.js").unwrap().bytes)) && html.contains(&hash::sri(&b.file("insight.css").unwrap().bytes)));
    assert!(!html.contains("{{") && html.contains("<title>Sales performance 2026</title>"), "{html}");
    let odd = doc_with(|i| i.name = "Q1 <b>&</b> \"more\"".into());
    let odd = assemble_insight_bundle(&input(&odd, &sources, &p)).unwrap();
    let odd_html = String::from_utf8(odd.file("index.html").unwrap().bytes.clone()).unwrap();
    assert!(odd_html.contains("<title>Q1 &lt;b&gt;&amp;&lt;/b&gt; &quot;more&quot;</title>"), "the name is text");
    assert!(!html.contains("<script>") && !html.contains("style="), "nothing inline");
    // The document is the player's: it opens.
    let back = PlayerDoc::from_json(std::str::from_utf8(&b.file("insight.json").unwrap().bytes).unwrap()).unwrap();
    assert_eq!(back.insight.id, "sales-performance-2026");
    // T39b: no file holds a query, its text or a statement; the page knows fields by name only.
    for f in b.files.iter().filter(|f| f.path != "insight.wasm") {
        let text = String::from_utf8_lossy(&f.bytes);
        for q in queries() {
            assert!(!text.contains(&q.text), "{} holds the query {}", f.path, q.name);
        }
    }
    let json = String::from_utf8_lossy(&b.file("insight.json").unwrap().bytes).to_string();
    for key in ["\"queries\":", "\"text\":", "\"alias\":", "\"table\":", "\"column\":"] {
        assert!(!json.contains(key), "insight.json holds {key}");
    }

    assert!(verify_insight_bundle(&b.files).is_ok());
    let mut changed = b.files.clone();
    changed.iter_mut().find(|f| f.path == "insight.json").unwrap().bytes.push(b' ');
    assert_eq!(verify_insight_bundle(&changed).unwrap_err(), ["insight.json was changed after it was published."]);
    let mut extra = b.files.clone();
    extra.push(cobolt_web_bundle::BundleFile { path: "evil.js".into(), bytes: b"alert(1)".to_vec() });
    assert_eq!(verify_insight_bundle(&extra).unwrap_err(), ["evil.js is not in the manifest."]);
    // To look at it: PR_INSIGHT_BUNDLE_OUT=<folder> writes the bundle there.
    if let Some(out) = std::env::var_os("PR_INSIGHT_BUNDLE_OUT") {
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for f in &b.files {
            std::fs::write(out.join(&f.path), &f.bytes).unwrap();
        }
    }
    let sizes: Vec<String> = b.files.iter().map(|f| format!("{} {} B", f.path, f.bytes.len())).collect();
    println!("T25: the example's bundle: {}", sizes.join(", "));
}

/// A9: a physical table or column name planted in the definition fails the scan, naming the file and
/// the source; so does a secret.
#[test]
fn a_physical_name_or_a_secret_fails_the_scan_with_its_file() {
    let (sources, p) = (sources(), part());
    let names = physical_names(&sources);
    println!("A9: the example's physical names: {names:?}");
    assert!(names.iter().any(|(s, n)| s == "LEDGER" && n == "period_month"), "{names:?}");
    assert!(!names.iter().any(|(_, n)| n == "ledger" || n == "LEDGER"), "a physical name equal to a logical one is not one to hide");

    let planted = doc_with(|i| i.pages[0].visuals[0].title = "Revenue from period_month".into());
    let err = assemble_insight_bundle(&input(&planted, &sources, &p)).unwrap_err();
    assert_eq!(err.problems.len(), 1, "{err}");
    assert!(err.problems[0].starts_with("insight.json names `period_month`, a physical name of the data source LEDGER (A9)"), "{err}");

    let secret = doc_with(|i| i.pages[0].visuals[0].title = "key AKIAIOSFODNN7EXAMPLE".into());
    let err = assemble_insight_bundle(&input(&secret, &sources, &p)).unwrap_err();
    assert!(err.problems.iter().any(|m| m.contains("insight.json")), "{err}");

    // T39b: a query's text, or a statement, planted in the definition fails the scan too.
    let q = &queries()[0];
    let leaked = doc_with(|i| i.pages[0].visuals[0].title = format!("see  {}", q.text.replace(' ', "\n ")));
    let err = assemble_insight_bundle(&input(&leaked, &sources, &p)).unwrap_err();
    assert!(err.problems.iter().any(|m| m.starts_with(&format!("insight.json holds the text of the query {} (T39b)", q.name))), "{err}");
    let shaped = doc_with(|i| i.pages[0].visuals[0].title = "select x from anywhere".into());
    let err = assemble_insight_bundle(&input(&shaped, &sources, &p)).unwrap_err();
    assert_eq!(err.problems.len(), 1, "{err}");
    assert!(err.problems[0].starts_with("insight.json holds a statement, “select x from anywhere” (T39b)"), "{err}");

    let not_wasm = Part { wasm: b"nope".to_vec(), ..part() };
    let doc = doc_with(|_| {});
    let err = assemble_insight_bundle(&input(&doc, &sources, &not_wasm)).unwrap_err();
    assert!(err.problems[0].contains("not a WebAssembly module"), "{err}");
}

/// The page is generated (WASM-002 Q6): each of its files starts with the banner, two bundles of the
/// same input are the same bytes, and its script is valid JavaScript (checked by Node when installed).
#[test]
fn the_page_is_generated_and_its_script_parses() {
    use cobolt_web_bundle::hostpage::{BANNER_CSS, BANNER_HTML, BANNER_JS};
    use cobolt_web_bundle::insight::page;
    let (doc, sources, p) = (doc_with(|_| {}), sources(), part());
    let a = assemble_insight_bundle(&input(&doc, &sources, &p)).unwrap();
    let b = assemble_insight_bundle(&input(&doc, &sources, &p)).unwrap();
    for (x, y) in a.files.iter().zip(&b.files) {
        assert!(x.path == y.path && x.bytes == y.bytes, "{} differs between two bundles", x.path);
    }
    let text = |path: &str| String::from_utf8(a.file(path).unwrap().bytes.clone()).unwrap();
    assert!(text("index.html").starts_with(&format!("<!DOCTYPE html>\n{BANNER_HTML}")));
    assert!(text("insight.css").starts_with(BANNER_CSS));
    assert!(text("index.js").starts_with(BANNER_JS));

    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("insight-index.js");
    std::fs::write(&path, page::index_js()).unwrap();
    match std::process::Command::new("node").arg("--check").arg(&path).output() {
        Ok(out) => assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr)),
        Err(_) => println!("node is not installed: the page's script was not parsed"),
    }
}
