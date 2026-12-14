// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The origins the page's Content-Security-Policy opens, and only when a feature needs them
//! (WASM-013, WASM-009 R4): the policy of a bundle with no reCAPTCHA site key names no Google
//! origin, one with a key names exactly the reCAPTCHA prefixes, in the directives that need them.

mod support;

use cobolt_web_bundle::{BundleOptions, PlayerInput, PlayerVariantInput};

/// A player that is only present: these tests read the page, not the player.
fn stub_player() -> PlayerInput {
    let files = vec![("player.js".to_owned(), b"export default 0;".to_vec()), ("player_bg.wasm".to_owned(), b"\0asm\x01\0\0\0".to_vec())];
    PlayerInput { plain: Some(PlayerVariantInput { files, entry_js: "player.js".into(), entry_wasm: "player_bg.wasm".into() }), ..Default::default() }
}

/// The value of the policy `<meta>` of `index.html`, split into directives.
fn directives(options: BundleOptions) -> Vec<(String, String)> {
    let out = support::assemble(stub_player(), options);
    let page = out.text("index.html").expect("index.html");
    let at = page.find("http-equiv=\"Content-Security-Policy\"").expect("the page carries its policy");
    let rest = &page[at..];
    let start = rest.find("content=\"").expect("content") + "content=\"".len();
    let value = &rest[start..start + rest[start..].find('"').expect("closing quote")];
    value
        .replace("&#39;", "'")
        .split(';')
        .map(|d| d.trim())
        .filter(|d| !d.is_empty())
        .map(|d| {
            let (k, v) = d.split_once(' ').unwrap_or((d, ""));
            (k.to_owned(), v.to_owned())
        })
        .collect()
}

fn get<'a>(d: &'a [(String, String)], name: &str) -> &'a str {
    d.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
}

#[test]
fn without_a_site_key_no_google_origin_is_opened() {
    let d = directives(BundleOptions::default());
    let all: String = d.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join("; ");
    assert!(!all.contains("google") && !all.contains("gstatic"), "{all}");
    assert_eq!(get(&d, "frame-src"), "'none'");
    assert!(get(&d, "script-src").starts_with("'self' 'wasm-unsafe-eval'"));
}

#[test]
fn with_a_site_key_exactly_the_recaptcha_prefixes_are_opened_where_they_are_needed() {
    let d = directives(BundleOptions { recaptcha_site_key: "site-key".into(), ..Default::default() });
    let script = get(&d, "script-src");
    assert!(script.contains("https://www.google.com/recaptcha/") && script.contains("https://www.gstatic.com/recaptcha/"), "{script}");
    let frame = get(&d, "frame-src");
    assert!(frame.contains("https://www.google.com/recaptcha/") && frame.contains("https://recaptcha.google.com/recaptcha/"), "{frame}");
    // Not the whole of Google, never the connection directive, never an unsafe keyword.
    assert!(!script.contains("https://www.google.com/ ") && !script.ends_with("https://www.google.com"), "{script}");
    assert!(!get(&d, "connect-src").contains("google"), "connect-src stays the origin and the backend");
    assert!(!d.iter().any(|(_, v)| v.contains("'unsafe-inline'") || v.contains("'unsafe-eval'")));
    // The site key is public configuration and reaches the player through the page's own config.
    let out = support::assemble(stub_player(), BundleOptions { recaptcha_site_key: "site-key".into(), ..Default::default() });
    assert_eq!(out.config()["options"]["recaptcha_site_key"], "site-key");
    assert!(out.report.notes.iter().any(|n| n.contains("reCAPTCHA")), "the build says what it opened");
}

/// Spec 117 T61 — an application that deploys insights may frame its own origin (a Viewer shows an insight's page in
/// a sandboxed frame), and nothing more; one with none frames nothing.
#[test]
fn with_insights_the_page_may_frame_its_own_origin_and_nothing_else() {
    let d = directives(BundleOptions { insights: true, ..Default::default() });
    assert_eq!(get(&d, "frame-src"), "'self'");
    assert_eq!(get(&d, "default-src"), "'none'");
    assert!(get(&d, "script-src").starts_with("'self' 'wasm-unsafe-eval'"));
    let out = support::assemble(stub_player(), BundleOptions { insights: true, ..Default::default() });
    assert!(out.report.notes.iter().any(|n| n.contains("frame-src 'self'")), "the build says what it opened");
    let both = directives(BundleOptions { insights: true, recaptcha_site_key: "site-key".into(), ..Default::default() });
    let frame = get(&both, "frame-src");
    assert!(frame.split(' ').any(|s| s == "'self'") && frame.contains("https://www.google.com/recaptcha/"), "{frame}");
}

/// WASM-006 T8 — the project's extra link schemes reach the player as `options.link_schemes`, and a
/// `config.json` written before the control was named Hyperlink (`options.weblink_schemes`) still
/// widens the policy: the loader reads either key.
#[test]
fn the_link_schemes_reach_the_player_under_the_new_key_and_the_old_one_is_still_read() {
    let out = support::assemble(stub_player(), BundleOptions { link_schemes: vec!["ftp".into()], ..Default::default() });
    let cfg = out.config();
    println!("options: {}", cfg["options"]);
    assert_eq!(cfg["options"]["link_schemes"], serde_json::json!(["ftp"]));
    assert!(cfg["options"].get("weblink_schemes").is_none(), "the old key is no longer written");
    let loader = cobolt_web_bundle::hostpage::loader_js();
    assert!(
        loader.contains("link_schemes: (config.options && (config.options.link_schemes || config.options.weblink_schemes)) || []"),
        "the loader passes either key to the player"
    );
}

/// Spec 117 T62 — an insight's own page is the application's page, started on the insight's form and based at the
/// bundle's root: only that page may name a base (`base-uri 'self'`), and both may frame their own origin. A page for a
/// form the bundle lacks, or for an id that is no folder name, stops the build.
#[test]
fn an_insights_own_page_is_the_applications_based_at_the_root() {
    use cobolt_web_bundle::{assemble_bundle, InsightPage};
    let input = |pages: Vec<InsightPage>| support::input_with(stub_player(), BundleOptions { insight_pages: pages, ..Default::default() });
    let form = input(Vec::new()).forms[0].name.clone();
    let page = |id: &str, form: &str| InsightPage { id: id.into(), form: form.into(), title: "Sales & more".into() };
    let out = assemble_bundle(&input(vec![page("sales", &form)])).unwrap_or_else(|e| panic!("{e}"));
    let shell = out.text("insights/sales/index.html").expect("the insight's page");
    let index = out.text("index.html").unwrap();
    assert!(shell.contains("<base href=\"../../\">"), "{shell}");
    assert!(shell.find("Content-Security-Policy") < shell.find("<base "), "the policy comes before the base it allows: {shell}");
    assert!(shell.contains(&format!("data-pr-start=\"{form}\"")), "{shell}");
    assert!(shell.contains("<title>Sales &amp; more"), "the title is the insight's, escaped: {shell}");
    assert!(shell.contains("base-uri &#39;self&#39;") || shell.contains("base-uri 'self'"), "{shell}");
    assert!(!index.contains("<base ") && (index.contains("base-uri &#39;none&#39;") || index.contains("base-uri 'none'")), "{index}");
    assert_eq!(get(&directives(BundleOptions { insight_pages: vec![page("sales", &form)], ..Default::default() }), "frame-src"), "'self'");
    for (bad, why) in [(page("sales", "NO-SUCH-FORM"), "NO-SUCH-FORM"), (page("../x", &form), "../x")] {
        let err = assemble_bundle(&input(vec![bad])).err().unwrap_or_else(|| panic!("a page for {why} was built")).to_string();
        assert!(err.contains(why), "the refusal names {why}: {err}");
    }
}
