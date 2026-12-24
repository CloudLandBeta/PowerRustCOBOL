// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T71: a file of an S3 bucket, kept in a file. The store is a small server of the test's own, named as the AWS
//! tools name one: by `AWS_ENDPOINT_URL_S3`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cobolt_insight::files::{Fetch, SignIn};
use cobolt_insight_files::fetch_with;

type Heard = Arc<Mutex<Vec<String>>>;

/// Answers each request with what `reply` makes of its method and path, and remembers every request's text.
fn service(reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> (String, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let heard = Heard::default();
    let log = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut text = String::new();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while lines.read_line(&mut text).unwrap_or(0) > 2 {}
            let mut words = text.split(' ').map(str::to_string);
            let (method, path) = (words.next().unwrap(), words.next().unwrap());
            log.lock().unwrap().push(text);
            let (status, body) = reply(&method, &path);
            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (at, heard)
}

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("prc-s3-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn asking(address: &str) -> Fetch {
    let mut ask = Fetch::new(address);
    ask.sign_in = Some((SignIn::Aws, "STORE_KEYS".into()));
    ask.region = Some("sa-east-1".into());
    ask.keep_seconds = 0;
    ask
}

fn last(heard: &Heard) -> String {
    heard.lock().unwrap().last().unwrap().clone()
}

#[test]
fn a_file_is_asked_with_a_signature_and_the_secret_is_never_sent() {
    let (at, heard) = service(|_, _| (200, "no,total\n1,2\n".into()));
    let dir = folder("signed");
    let file = dir.join("orders.csv");
    let with = |keys: &'static str| {
        let at = at.clone();
        move |name: &str| match name {
            "STORE_KEYS" => Some(keys.to_string()),
            "AWS_ENDPOINT_URL_S3" => Some(at.clone()),
            _ => None,
        }
    };
    let ask = asking("s3://sales-2026/eu/my orders.csv");
    fetch_with(&ask, &file, &with("KEYID:s3cret/+x")).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "no,total\n1,2\n");
    let sent = last(&heard);
    assert!(sent.starts_with("GET /sales-2026/eu/my%20orders.csv HTTP/1.1"), "{sent}");
    assert!(sent.contains("Authorization: AWS4-HMAC-SHA256 Credential=KEYID/") && sent.contains("/sa-east-1/s3/aws4_request,SignedHeaders=host;x-amz-content-sha256;x-amz-date,Signature="), "{sent}");
    assert!(!sent.contains("s3cret") && !sent.contains("security-token"), "{sent}");
    fetch_with(&ask, &file, &with("KEYID:s3cret:t0ken==")).unwrap();
    assert!(last(&heard).contains("x-amz-security-token: t0ken==") && last(&heard).contains(";x-amz-security-token,"));
    let kept = std::fs::read_to_string(dir.join("orders.csv.asked")).unwrap();
    assert!(kept.contains("STORE_KEYS") && !kept.contains("s3cret") && !kept.contains("t0ken"), "{kept}");
    for wrong in ["KEYID", "KEYID:", "KEY ID:s3cret"] {
        let e = fetch_with(&ask, &file, &with(wrong)).unwrap_err();
        assert!(e.contains("the keys in STORE_KEYS are written") && !e.contains("s3cret"), "{e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_says_what_to_correct_and_names_neither_bucket_nor_file() {
    let (at, _) = service(|_, path| match path.rsplit('/').next().unwrap() {
        "gone" => (404, "<Error><Code>NoSuchKey</Code><Key>gone</Key></Error>".into()),
        "moved" => (301, "<Error><Code>PermanentRedirect</Code></Error>".into()),
        "wrong" => (403, "<Error><Code>SignatureDoesNotMatch</Code></Error>".into()),
        "ended" => (400, "<Error><Code>ExpiredToken</Code></Error>".into()),
        "denied" => (403, "<Error><Code>AccessDenied</Code></Error>".into()),
        _ => (503, String::new()),
    });
    let dir = folder("refused");
    let env = |name: &str| match name {
        "AWS_ACCESS_KEY_ID" => Some("KEYID".to_string()),
        "AWS_SECRET_ACCESS_KEY" => Some("s3cret".into()),
        "AWS_ENDPOINT_URL_S3" => Some(at.clone()),
        _ => None,
    };
    for (key, says) in [("gone", "no such file"), ("moved", "another region"), ("wrong", "keys are wrong"), ("ended", "sign in again"), ("denied", "s3:GetObject"), ("busy", "HTTP 503")] {
        let e = fetch_with(&asking(&format!("s3://sales-2026/{key}")), &dir.join("f"), &env).unwrap_err();
        assert!(e.starts_with("S3: ") && e.contains(says) && !e.contains("sales-2026") && !e.contains("s3cret"), "{key}: {e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no keys in the environment, the container's role signs, else the machine's; its keys are kept until they end.
#[test]
fn a_role_gives_its_keys_when_the_environment_has_none() {
    let (store, stored) = service(|_, _| (200, "[]".into()));
    let (roles, asked) = service(|method, path| match (method, path) {
        ("GET", "/task") => (200, r#"{"AccessKeyId": "TASK", "SecretAccessKey": "s3cret", "Token": "t1", "Expiration": "2099-01-01T00:00:00Z"}"#.into()),
        ("PUT", "/latest/api/token") => (200, "session".into()),
        ("GET", "/latest/meta-data/iam/security-credentials/") => (200, "web\n".into()),
        ("GET", "/latest/meta-data/iam/security-credentials/web") => (200, r#"{"AccessKeyId": "MACHINE", "SecretAccessKey": "s3cret", "Token": "t2", "Expiration": "2001-01-01T00:00:00Z"}"#.into()),
        _ => (404, String::new()),
    });
    let dir = folder("role");
    let ask = asking("s3://sales-2026/a.json");
    let env = |set: Vec<(&'static str, String)>| {
        let store = store.clone();
        move |name: &str| if name == "AWS_ENDPOINT_URL_S3" { Some(store.clone()) } else { set.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone()) }
    };
    let task = env(vec![("AWS_CONTAINER_CREDENTIALS_FULL_URI", format!("{roles}/task")), ("AWS_CONTAINER_AUTHORIZATION_TOKEN", "pod".into())]);
    for _ in 0..2 {
        fetch_with(&ask, &dir.join("a"), &task).unwrap();
    }
    assert!(last(&stored).contains("Credential=TASK/") && last(&stored).contains("x-amz-security-token: t1"));
    assert!(last(&asked).contains("Authorization: pod"));
    assert_eq!(asked.lock().unwrap().len(), 1, "kept until they end");
    let machine = env(vec![("AWS_EC2_METADATA_SERVICE_ENDPOINT", roles.clone())]);
    for _ in 0..2 {
        fetch_with(&ask, &dir.join("b"), &machine).unwrap();
    }
    assert!(last(&stored).contains("Credential=MACHINE/"));
    assert!(last(&asked).contains("X-aws-ec2-metadata-token: session"));
    assert_eq!(asked.lock().unwrap().len(), 7, "ended ones are asked for again");
    let away = env(vec![("AWS_CONTAINER_CREDENTIALS_FULL_URI", "http://roles.example.com/".into())]);
    assert!(fetch_with(&ask, &dir.join("c"), &away).unwrap_err().contains("must start with https://"));
    let none = env(vec![("AWS_EC2_METADATA_DISABLED", "true".into())]);
    assert!(fetch_with(&ask, &dir.join("d"), &none).unwrap_err().contains("set STORE_KEYS to <key id>:<secret>"));
    let _ = std::fs::remove_dir_all(&dir);
}
