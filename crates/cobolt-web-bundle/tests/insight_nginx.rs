// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T60: the nginx site an install script writes for an application with Visual Insights, run by a real
//! nginx on a loopback port. Each `/insights/` location answers as plan §10.6 says, and the application's own page
//! keeps its policy:
//! - a version's file: cached for a year, the page's policy with `frame-ancestors 'self'`, and
//!   `Access-Control-Allow-Origin: *` (the player's sandboxed frame has an opaque origin);
//! - `live.json`: never cached, the application's policy, no CORS;
//! - `/insights/<id>/`: the insight's page, revalidated, or 410 Gone while the insight is archived.
//!
//! With no nginx on the machine (`NGINX` names one) the test says it was skipped, and why.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cobolt_web_bundle::csp::{self, CspOptions, INSIGHT_ARCHIVED_MARK};
use cobolt_web_bundle::install::{Install, Lang, TargetOs};
use cobolt_web_bundle::{Embed, Isolation};

fn nginx() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NGINX") {
        return Some(PathBuf::from(p));
    }
    ["/opt/homebrew/bin/nginx", "/usr/local/bin/nginx", "/usr/sbin/nginx", "/usr/bin/nginx", "/usr/local/sbin/nginx"].iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The `mime.types` an installed nginx ships, which the site includes.
fn mime_types() -> Option<PathBuf> {
    cobolt_web_bundle::install::run::nginx_candidates(TargetOs::host()).into_iter().flat_map(|d| [d.join("mime.types"), d.join("conf").join("mime.types")]).find(|p| p.is_file())
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `(status, headers lowercased, body)` of `GET path`.
fn get(port: u16, path: &str) -> (u16, Vec<(String, String)>, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET {path} HTTP/1.0\r\nHost: insights.test\r\n\r\n").unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).unwrap_or(0);
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned())).collect();
    (status, headers, body.to_owned())
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn insight_nginx_serves_versions_pointers_and_archived_pages_as_planned() {
    let (Some(bin), Some(mime)) = (nginx(), mime_types()) else {
        println!("SKIPPED: no nginx, or no mime.types beside it, was found (set NGINX to an nginx executable to run this test)");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (conf, web) = (dir.path().join("conf"), dir.path().join("www"));
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::copy(&mime, conf.join("mime.types")).unwrap();

    // The application and two insights, as a package lays them out (insight_deploy).
    write(&web, "index.html", "the application");
    write(&web, "insights/sales/v0001/index.html", "version 1 of sales");
    write(&web, "insights/sales/v0001/insight.wasm", "\0asm");
    write(&web, "insights/sales/live.json", "{\"archived\":false,\"version\":1}\n");
    write(&web, "insights/sales/index.html", "the page of sales");
    write(&web, "insights/old/v0001/index.html", "version 1 of old");
    write(&web, "insights/old/live.json", "{\"archived\":true,\"version\":null}\n");
    write(&web, "insights/old/index.html", "the page of old");
    write(&web, &format!("insights/old/{INSIGHT_ARCHIVED_MARK}"), "");

    // The headers of a real Web Build, and the site its install script writes.
    let headers = csp::security_headers(&csp::build(&CspOptions::strict(), &["wss://insights.test/ws".into()], &Embed::Window), Isolation::RequireCorp);
    let app_csp = headers.iter().find(|(k, _)| k == "Content-Security-Policy").map(|(_, v)| v.clone()).unwrap();
    let install = Install {
        project: "Insights",
        stem: "Insights".into(),
        slug: "insights".into(),
        os: TargetOs::host(),
        lang: Lang::En,
        zip_sha256: "0".repeat(64),
        headers: &headers,
        backend: None,
        server_name: "_".into(),
        wss: false,
        insights: true,
        serves: Default::default(),
    };
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let site = install
        .site_template()
        .replace("listen 80;", &format!("listen 127.0.0.1:{port};"))
        .replace("@SERVER_NAME@", "_")
        .replace("@WEB_ROOT@", &web.display().to_string());
    std::fs::write(conf.join("site.conf"), &site).unwrap();
    let tmp = dir.path().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let t = tmp.display();
    std::fs::write(
        conf.join("nginx.conf"),
        format!(
            "worker_processes 1;\nerror_log {t}/error.log;\npid {t}/nginx.pid;\nevents {{}}\nhttp {{\n    access_log off;\n    client_body_temp_path {t}/body;\n    proxy_temp_path {t}/proxy;\n    fastcgi_temp_path {t}/fastcgi;\n    uwsgi_temp_path {t}/uwsgi;\n    scgi_temp_path {t}/scgi;\n    include site.conf;\n}}\n"
        ),
    )
    .unwrap();
    let conf_file = conf.join("nginx.conf");
    let checked = Command::new(&bin).arg("-t").arg("-p").arg(dir.path()).arg("-c").arg(&conf_file).output().unwrap();
    assert!(checked.status.success(), "nginx -t refused the site:\n{}\n{site}", String::from_utf8_lossy(&checked.stderr));

    // One process: stopping a master with its workers leaves the workers behind, listening.
    let _server = Server(Command::new(&bin).arg("-p").arg(dir.path()).arg("-c").arg(&conf_file).arg("-g").arg("daemon off; master_process off;").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10), "nginx did not start: {}", std::fs::read_to_string(tmp.join("error.log")).unwrap_or_default());
        std::thread::sleep(Duration::from_millis(50));
    }

    // A version's file.
    let (status, h, body) = get(port, "/insights/sales/v0001/insight.wasm");
    assert_eq!((status, body.as_str()), (200, "\0asm"));
    assert_eq!(header(&h, "cache-control"), Some(csp::IMMUTABLE_CACHE));
    assert_eq!(header(&h, "access-control-allow-origin"), Some("*"), "the sandboxed frame fetches the version's files cross-origin");
    assert_eq!(header(&h, "content-type"), Some("application/wasm"));
    let version_csp = header(&h, "content-security-policy").unwrap_or_default();
    assert!(version_csp.starts_with(cobolt_web_bundle::insight::page::PAGE_CSP) && version_csp.ends_with("frame-ancestors 'self'"), "{version_csp}");
    for (k, v) in headers.iter().filter(|(k, _)| k != "Content-Security-Policy") {
        assert_eq!(header(&h, &k.to_ascii_lowercase()), Some(v.as_str()), "a version's file keeps {k}");
    }
    assert_eq!(get(port, "/insights/sales/v0009/index.html").0, 404, "a version not deployed");

    // The live pointer.
    let (status, h, body) = get(port, "/insights/sales/live.json");
    assert_eq!((status, body.trim()), (200, "{\"archived\":false,\"version\":1}"));
    assert_eq!(header(&h, "cache-control"), Some("no-store"));
    assert_eq!(header(&h, "access-control-allow-origin"), None);
    assert_eq!(header(&h, "content-security-policy"), Some(app_csp.as_str()));

    // The insight's own page (T62): the application's policy, but its base may be the site's root; and an archived one.
    for path in ["/insights/sales/", "/insights/sales/index.html"] {
        let (status, h, body) = get(port, path);
        assert_eq!((status, body.as_str()), (200, "the page of sales"), "{path}");
        assert_eq!(header(&h, "cache-control"), Some("no-cache"), "{path}");
        assert_eq!(header(&h, "content-security-policy"), Some(csp::with_base_self(&app_csp).as_str()), "{path}");
        assert!(app_csp.contains("base-uri 'none'"), "{app_csp}");
    }
    let (status, h, _) = get(port, "/insights/sales");
    assert_eq!((status, header(&h, "location")), (301, Some("/insights/sales/")), "to where the page's base is right");
    let (status, h, body) = get(port, "/insights/old/");
    assert_eq!((status, body.trim()), (410, csp::ARCHIVED_TEXT), "an archived insight's page is gone, and says so");
    assert_eq!(header(&h, "x-content-type-options"), Some("nosniff"), "the refusal carries the headers");
    assert_eq!(get(port, "/insights/old/v0001/index.html").0, 200, "its versions stay: the Backend refuses their data (target.toml)");

    // The application's own page keeps its policy.
    let (status, h, body) = get(port, "/index.html");
    assert_eq!((status, body.as_str()), (200, "the application"));
    assert_eq!(header(&h, "content-security-policy"), Some(app_csp.as_str()));
    assert!(app_csp.contains("frame-ancestors 'none'"), "{app_csp}");
    assert_eq!(header(&h, "access-control-allow-origin"), None);
    let version = Command::new(&bin).arg("-v").output().map(|o| String::from_utf8_lossy(&o.stderr).trim().to_owned()).unwrap_or_default();
    let warnings: Vec<String> = String::from_utf8_lossy(&checked.stderr).lines().filter(|l| l.contains("[warn]")).map(str::to_owned).collect();
    assert!(warnings.iter().all(|w| w.contains("duplicate extension \"wasm\"")), "nginx -t warned of more than the known duplicate .wasm type: {warnings:#?}");
    println!("T60, T62: {version} served the insights' answers (the page and its redirect, archived, versions, live.json) and the application's page as planned");
}
