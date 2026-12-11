// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T32, A3: the Studio's server answers only the browser the IDE launched.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use cobolt_project_tools::insight_studio::{start, StudioProject, StudioTexts, COOKIE};

struct Answer {
    status: u16,
    head: String,
    body: String,
}

fn raw(port: u16, text: &str) -> Answer {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Answer { status, head: head.to_owned(), body: body.to_owned() }
}

fn get(port: u16, path: &str, cookie: Option<&str>) -> Answer {
    let cookie = cookie.map(|c| format!("Cookie: {c}\r\n")).unwrap_or_default();
    raw(port, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{cookie}\r\n"))
}

fn header<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
    a.head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn studio_files(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Studio</title>").unwrap();
    std::fs::write(dir.join("index.js"), "init()").unwrap();
    std::fs::write(dir.join("studio-build.json"), "{}").unwrap();
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights")
}

#[test]
fn the_studio_answers_only_the_browser_the_ide_launched() {
    let tmp = std::env::temp_dir().join(format!("studio-srv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
    std::fs::write(tmp.join("secret.txt"), "outside").unwrap();
    let project = StudioProject {
        dir: example(),
        name: "PowerInsights".into(),
        lang: "pt".into(),
        insights: vec!["insights/sales-performance-2026/insight.cins".into()],
    };
    let texts = StudioTexts { not_launched: "Inicie o Visual Insight Studio pelo IDE <PowerRustCOBOL>.".into() };
    let server = start(&tmp.join("studio"), project, texts).unwrap();
    let p = server.port();

    // Without the launch: the page that says to start it from the IDE, escaped, in the IDE's language.
    for path in ["/", "/index.js", "/api/session"] {
        let a = get(p, path, None);
        assert_eq!(a.status, 403, "{path}");
        assert!(a.body.contains("Inicie o Visual Insight Studio pelo IDE &lt;PowerRustCOBOL&gt;.") && a.body.contains("lang=\"pt\""), "{}", a.body);
    }
    // A made-up cookie is no session.
    assert_eq!(get(p, "/", Some(&format!("{COOKIE}=00"))).status, 403);
    // A made-up launch token opens nothing.
    assert_eq!(get(p, &format!("/launch/{}", "0".repeat(64)), None).status, 403);

    // The launch: once, for the cookie, and redirected to the insight.
    let url = server.launch_url(Some("sales-performance-2026")).unwrap();
    let path = url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap().to_owned();
    assert!(path.starts_with("/launch/") && path.ends_with("?insight=sales-performance-2026"), "{path}");
    // From another site's name (DNS rebinding): refused before the token is looked at, so it stays good.
    let rebound = raw(p, &format!("GET {path} HTTP/1.1\r\nHost: evil.example:{p}\r\n\r\n"));
    assert_eq!(rebound.status, 421);
    let first = get(p, &path, None);
    assert_eq!(first.status, 303, "{}", first.head);
    assert_eq!(header(&first, "Location"), Some("/#insight=sales-performance-2026"));
    let set = header(&first, "Set-Cookie").unwrap().to_owned();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict") && set.contains("Path=/"), "{set}");
    let cookie = set.split(';').next().unwrap().to_owned();
    assert_eq!(get(p, &path, None).status, 403, "a launch URL is good once");

    // With the session: the Studio's files, under a strict content policy, and nothing outside its folder.
    let page = get(p, "/", Some(&cookie));
    assert_eq!(page.status, 200);
    assert!(page.body.contains("<title>Studio</title>"));
    let csp = header(&page, "Content-Security-Policy").unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("connect-src 'self'") && csp.contains("frame-ancestors 'none'"), "{csp}");
    assert_eq!(header(&page, "Cache-Control"), Some("no-store"));
    assert_eq!(header(&get(p, "/index.js", Some(&cookie)), "Content-Type"), Some("text/javascript; charset=utf-8"));
    assert_eq!(get(p, "/studio-build.json", Some(&cookie)).status, 404, "the build record is not served");
    for escape in ["/../secret.txt", "/%2e%2e/secret.txt", "/..%2fsecret.txt"] {
        let a = get(p, escape, Some(&cookie));
        assert!(a.status == 403 || a.status == 404, "{escape}: {}", a.status);
        assert!(!a.body.contains("outside"), "{escape}");
    }
    assert_eq!(raw(p, &format!("POST /api/session HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nCookie: {cookie}\r\nContent-Length: 0\r\n\r\n")).status, 405);

    // The session: the project, the language, the insight asked for and the project's insights.
    let s: serde_json::Value = serde_json::from_str(&get(p, "/api/session?insight=sales-performance-2026", Some(&cookie)).body).unwrap();
    assert_eq!(s["project"], "PowerInsights");
    assert_eq!(s["lang"], "pt");
    assert_eq!(s["insight"]["id"], "sales-performance-2026");
    assert!(s["insight"]["state"].is_string(), "{s}");
    assert_eq!(s["insights"].as_array().unwrap().len(), 1);
    let none: serde_json::Value = serde_json::from_str(&get(p, "/api/session?insight=nope", Some(&cookie)).body).unwrap();
    assert!(none["insight"].is_null());
    assert_eq!(get(p, "/api/draft", Some(&cookie)).status, 404);

    // Another project, then the IDE stops the server: nothing answers.
    server.set_project(StudioProject { lang: "fr".into(), ..server.project() });
    let fr: serde_json::Value = serde_json::from_str(&get(p, "/api/session", Some(&cookie)).body).unwrap();
    assert_eq!(fr["lang"], "fr");
    drop(server);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let after = TcpStream::connect(("127.0.0.1", p)).and_then(|mut s| {
        s.write_all(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n").as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out).map(|_| out)
    });
    assert!(after.map(|o| o.is_empty()).unwrap_or(true), "a stopped Studio answers nothing");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// For a look in a real browser: serves the built Studio (`assets/insight-studio`) on the example and
/// prints two launch URLs, for `PRC_STUDIO_LOOK_SECS` seconds. `cargo test --test insight_studio -- --ignored --nocapture`.
#[test]
#[ignore = "serves the built Studio for a person to look at"]
fn serve_the_built_studio_for_a_look() {
    let dir = cobolt_project_tools::insight_studio::studio_dir().unwrap();
    let project = StudioProject {
        dir: example(),
        name: "PowerInsights".into(),
        lang: std::env::var("PRC_STUDIO_LOOK_LANG").unwrap_or_else(|_| "en".into()),
        insights: vec!["insights/sales-performance-2026/insight.cins".into()],
    };
    let server = start(&dir, project, StudioTexts { not_launched: "Start Visual Insight Studio from the PowerRustCOBOL IDE.".into() }).unwrap();
    println!("LAUNCH {}", server.launch_url(Some("sales-performance-2026")).unwrap());
    println!("LAUNCH {}", server.launch_url(None).unwrap());
    let secs = std::env::var("PRC_STUDIO_LOOK_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    std::thread::sleep(std::time::Duration::from_secs(secs));
}
