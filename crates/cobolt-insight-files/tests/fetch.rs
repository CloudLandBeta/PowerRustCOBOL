// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T70: what a service answers, kept in a file. The service is a small server of the test's own.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_insight::files::{Fetch, SignIn};
use cobolt_insight_files::fetch_with;

/// Answers each request with what `reply` makes of its path, and remembers every request's text.
fn service(reply: impl Fn(&str) -> String + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let log = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut text = String::new();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while lines.read_line(&mut text).unwrap_or(0) > 2 {}
            let path = text.split(' ').nth(1).unwrap_or("/").to_string();
            log.lock().unwrap().push(text);
            let _ = stream.write_all(reply(&path).as_bytes());
        }
    });
    (at, heard)
}

fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("prc-fetch-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn no_key(_: &str) -> Option<String> {
    None
}

#[test]
fn an_answer_is_kept_for_its_time_and_asked_again_when_the_request_changes() {
    let (at, heard) = service(|path| ok(&format!("[{{\"path\": \"{path}\"}}]")));
    let dir = folder("keep");
    let file = dir.join("cache/orders.json");
    let mut ask = Fetch::new(format!("{at}/a"));
    ask.headers = vec![("Accept".into(), "application/json".into())];
    fetch_with(&ask, &file, &no_key).unwrap();
    fetch_with(&ask, &file, &no_key).unwrap();
    assert_eq!(heard.lock().unwrap().len(), 1, "the second read the file");
    assert!(heard.lock().unwrap()[0].contains("Accept: application/json"));
    ask.address = format!("{at}/b");
    fetch_with(&ask, &file, &no_key).unwrap();
    assert_eq!((heard.lock().unwrap().len(), std::fs::read_to_string(&file).unwrap()), (2, "[{\"path\": \"/b\"}]".to_string()));
    ask.keep_seconds = 0;
    fetch_with(&ask, &file, &no_key).unwrap();
    fetch_with(&ask, &file, &no_key).unwrap();
    assert_eq!(heard.lock().unwrap().len(), 4, "0 asks every time");
    ask.keep_seconds = 1;
    fetch_with(&ask, &file, &no_key).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    fetch_with(&ask, &file, &no_key).unwrap();
    assert_eq!(heard.lock().unwrap().len(), 6, "older than its time");
    let mut names: Vec<_> = std::fs::read_dir(dir.join("cache")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["orders.json", "orders.json.asked"], "no part is left behind");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn callers_of_one_file_at_the_same_time_send_one_request() {
    let (at, heard) = service(|_| {
        std::thread::sleep(Duration::from_millis(150));
        ok("[]")
    });
    let dir = folder("together");
    let (ask, file) = (Fetch::new(format!("{at}/x")), dir.join("x.json"));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| fetch_with(&ask, &file, &no_key).unwrap());
        }
    });
    assert_eq!(heard.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_key_goes_in_its_header_and_in_nothing_else() {
    let (at, heard) = service(|path| if path == "/no" { "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into() } else { ok("[]") });
    let dir = folder("key");
    let env = |name: &str| (name == "SHOP_KEY").then(|| "ana:s3cret".to_string());
    for (how, sent) in [(SignIn::Bearer, "Authorization: Bearer ana:s3cret"), (SignIn::Basic, "Authorization: Basic YW5hOnMzY3JldA=="), (SignIn::ApiKey, "X-API-Key: ana:s3cret")] {
        let mut ask = Fetch::new(format!("{at}/{}", how.word()));
        ask.sign_in = Some((how, "SHOP_KEY".into()));
        let file = dir.join(how.word());
        fetch_with(&ask, &file, &env).unwrap();
        assert!(heard.lock().unwrap().last().unwrap().contains(sent), "{sent}");
        assert!(!std::fs::read_to_string(dir.join(format!("{}.asked", how.word()))).unwrap().contains("s3cret"));
    }
    let mut ask = Fetch::new(format!("{at}/no"));
    ask.sign_in = Some((SignIn::Bearer, "SHOP_KEY".into()));
    let e = fetch_with(&ask, &dir.join("no"), &env).unwrap_err();
    assert!(e.contains("HTTP 401") && e.contains("check the connection's key") && !e.contains("s3cret"), "{e}");
    let before = heard.lock().unwrap().len();
    let e = fetch_with(&ask, &dir.join("none"), &no_key).unwrap_err();
    assert!(e.contains("environment variable SHOP_KEY"), "{e}");
    assert_eq!(heard.lock().unwrap().len(), before, "with no key nothing is sent");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_redirect_is_followed_on_the_same_server_only() {
    let (other, elsewhere) = service(|_| ok("[]"));
    let to = other.clone();
    let (at, heard) = service(move |path| match path {
        "/moved" => "HTTP/1.1 302 Found\r\nLocation: /here\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        "/away" => format!("HTTP/1.1 302 Found\r\nLocation: {to}/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        "/loop" => "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        _ => ok("[1]"),
    });
    let dir = folder("redirect");
    let env = |_: &str| Some("s3cret".to_string());
    let asking = |path: &str| {
        let mut ask = Fetch::new(format!("{at}{path}"));
        ask.sign_in = Some((SignIn::ApiKey, "SHOP_KEY".into()));
        ask
    };
    fetch_with(&asking("/moved"), &dir.join("m"), &env).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("m")).unwrap(), "[1]");
    assert!(heard.lock().unwrap().last().unwrap().contains("X-API-Key: s3cret"));
    let e = fetch_with(&asking("/away"), &dir.join("a"), &env).unwrap_err();
    assert!(e.contains("another server") && elsewhere.lock().unwrap().is_empty(), "{e}");
    assert!(fetch_with(&asking("/loop"), &dir.join("l"), &env).unwrap_err().contains("without end"));
    let mut ask = asking("/moved");
    ask.redirects = false;
    assert!(fetch_with(&ask, &dir.join("r"), &env).unwrap_err().contains("HTTP 302"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failure_leaves_the_file_as_it_was() {
    let (at, _) = service(|path| match path {
        "/short" => "HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\n[1, 2".into(),
        "/down" => "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        _ => ok("[\"good\"]"),
    });
    let dir = folder("failure");
    let file = dir.join("f.json");
    fetch_with(&Fetch::new(format!("{at}/good")), &file, &no_key).unwrap();
    for (path, says) in [("/short", "cut short"), ("/down", "HTTP 503")] {
        let e = fetch_with(&Fetch::new(format!("{at}{path}")), &file, &no_key).unwrap_err();
        assert!(e.contains(says), "{path}: {e}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[\"good\"]");
    }
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let e = fetch_with(&Fetch::new(format!("http://{nobody}/")), &file, &no_key).unwrap_err();
    assert!(e.contains("cannot be reached"), "{e}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no part is left behind");
    let _ = std::fs::remove_dir_all(&dir);
}
