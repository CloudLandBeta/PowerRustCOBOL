// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T20 and T22: a connector's file, what it sends, what it keeps and what it never says.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::connector::{Call, Connector, Live, Outside, Reply, CACHE_DIR};
use crate::flow::{Provider, Sensitivity, Step};
use crate::formula::Value;

const COMPANIES: &str = r#"
format = 1
name = "companies"
sends_to = "Acme Data"
licence = "CC0-1.0"

[request]
url = "https://api.acme.example/v1/companies?ids={id}"
batch = 2
per_minute = 60
auth = { env = "ACME_DATA_KEY", prefix = "Bearer " }

[[inputs]]
name = "id"

[response]
items = "/data"
about = "/id"

[[outputs]]
name = "legal_name"
from = "/attributes/name"

[[outputs]]
name = "headcount"
type = "integer"
from = "/attributes/size"

[[outputs]]
name = "contact_email"
from = "/attributes/email"
"#;

/// A stand-in service: it knows A1 to A5, and answers as `script` says first.
struct Stand {
    calls: Mutex<Vec<Call>>,
    script: Mutex<Vec<Result<Reply, String>>>,
    waits: Mutex<Vec<Duration>>,
    key: Option<&'static str>,
    now: Mutex<i64>,
}

impl Stand {
    fn new() -> Arc<Stand> {
        Arc::new(Stand { calls: Mutex::default(), script: Mutex::default(), waits: Mutex::default(), key: Some("the-key-123"), now: Mutex::new(1_800_000_000) })
    }
    fn urls(&self) -> Vec<String> {
        self.calls.lock().unwrap().iter().map(|c| c.url.clone()).collect()
    }
}

fn reply(status: u16, body: &str) -> Result<Reply, String> {
    Ok(Reply { status, retry_after: None, body: body.into() })
}

impl Outside for Stand {
    fn send(&self, call: &Call) -> Result<Reply, String> {
        self.calls.lock().unwrap().push(call.clone());
        if let Some(r) = { let mut s = self.script.lock().unwrap(); (!s.is_empty()).then(|| s.remove(0)) } {
            return r;
        }
        let ids = call.url.split("ids=").nth(1).unwrap_or("");
        let known: Vec<_> = ids
            .split(',')
            .filter(|i| ["A1", "A2", "A3", "A4", "A5"].contains(i))
            .map(|i| serde_json::json!({ "id": i, "attributes": { "name": format!("Company {i}"), "size": 40, "email": format!("{i}@acme.example") } }))
            .collect();
        reply(200, &serde_json::json!({ "data": known }).to_string())
    }
    fn key(&self, name: &str) -> Option<String> {
        (name == "ACME_DATA_KEY").then_some(self.key).flatten().map(String::from)
    }
    fn wait(&self, time: Duration) -> Result<(), String> {
        self.waits.lock().unwrap().push(time);
        Ok(())
    }
    fn now(&self) -> i64 {
        *self.now.lock().unwrap()
    }
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("prc-118-t22-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn live(text: &str, stand: &Arc<Stand>, root: &std::path::Path) -> Live {
    Live { connector: Connector::from_toml(text).unwrap(), outside: stand.clone(), root: root.into() }
}

fn rows(ids: &[&str]) -> Vec<Vec<Value>> {
    ids.iter().map(|i| vec![if i.is_empty() { Value::Null } else { Value::Text((*i).into()) }]).collect()
}

fn names(found: &[Vec<Value>]) -> Vec<Option<String>> {
    found.iter().map(|r| r[0].to_text()).collect()
}

#[test]
fn a_connector_file_is_checked_and_holds_no_credential() {
    let c = Connector::from_toml(COMPANIES).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((c.name(), c.tier().number(), c.sends_to()), ("web.companies", 3, Some("Acme Data")));
    assert_eq!(c.outputs()[2].sensitivity, Sensitivity::Personal, "an undeclared column is as sensitive as its name says");
    let bad = |from: &str, to: &str, says: &str| {
        assert!(COMPANIES.contains(from), "{from}");
        let e = Connector::from_toml(&COMPANIES.replace(from, to)).unwrap_err();
        assert!(e.contains(says), "{to}: {e}");
    };
    bad("https://api.acme.example/v1", "http://api.acme.example/v1", "clear text");
    bad("https://api.acme.example/v1", "ftp://api.acme.example/v1", "is not https://");
    bad("https://api.acme.example", "https://{id}.acme.example", "the host is fixed");
    bad("https://api.acme.example", "https://ana@api.acme.example", "the host is fixed");
    bad("ids={id}", "ids={other}", "{other} is not one of the inputs");
    bad("ids={id}", "all=1", "id is sent nowhere");
    bad("items = \"/data\"\n", "", "with a batch");
    bad("batch = 2", "batch = 1", "are for a batch");
    bad("from = \"/attributes/name\"", "from = \"attributes.name\"", "is not a JSON pointer");
    bad("env = \"ACME_DATA_KEY\"", "env = \"acme key\"", "name of an environment variable");
    bad("sends_to = \"Acme Data\"", "sends_to = \" \"", "who receives the values");
    bad("licence = \"CC0-1.0\"", "api_key = \"x\"", "a credential never goes in a project file");
    assert!(Connector::from_toml(&COMPANIES.replace("https://api.acme.example", "http://127.0.0.1:9000")).is_ok(), "this machine may be asked in clear text");
    assert!(Connector::from_toml(&COMPANIES.replace("https://api", "http://api").replace("batch = 2", "batch = 2\nplain_http = true")).is_ok());
}

#[test]
fn each_value_is_sent_once_per_expiry_and_the_key_only_in_its_header() {
    let (root, stand) = (folder("once"), Stand::new());
    let l = live(COMPANIES, &stand, &root);
    let step = Step { expiry_days: Some(10) };
    let found = l.lookup_all(&rows(&["A1", "", "A2", "A3", "ZZ"]), &step).unwrap();
    assert_eq!(names(&found), [Some("Company A1".into()), None, Some("Company A2".into()), Some("Company A3".into()), None]);
    assert_eq!(found[0][1].to_text().as_deref(), Some("40"));
    let url = |ids: &str| format!("https://api.acme.example/v1/companies?ids={ids}");
    assert_eq!(stand.urls(), [url("A1,A2"), url("A3,ZZ")], "two values to a request, the empty one not sent");
    assert_eq!(stand.calls.lock().unwrap()[0].headers, [("Authorization".to_string(), "Bearer the-key-123".to_string())]);
    assert_eq!(*stand.waits.lock().unwrap(), [Duration::from_secs(1)], "60 a minute");

    // Kept: the unknown value too. Only the new one is asked.
    let found = l.lookup_all(&rows(&["A1", "ZZ", "A4"]), &step).unwrap();
    assert_eq!(names(&found), [Some("Company A1".into()), None, Some("Company A4".into())]);
    assert_eq!(stand.urls().len(), 3);
    assert_eq!(stand.urls()[2], url("A4"));

    // The file lists neither what was sent nor the key.
    let file = std::fs::read_to_string(root.join(CACHE_DIR).join("web.companies.json")).unwrap();
    assert!(!file.contains("ZZ") && !file.contains("the-key-123") && file.contains("Company A1"), "{file}");

    // A step that keeps answers for less time asks sooner; after ten days, everybody does.
    *stand.now.lock().unwrap() += 6 * 86_400;
    l.lookup_all(&rows(&["A1"]), &step).unwrap();
    assert_eq!(stand.urls().len(), 3);
    l.lookup_all(&rows(&["A1"]), &Step { expiry_days: Some(5) }).unwrap();
    assert_eq!(stand.urls().len(), 4);
    *stand.now.lock().unwrap() += 11 * 86_400;
    l.lookup_all(&rows(&["A2"]), &step).unwrap();
    assert_eq!(stand.urls().len(), 5);
    let file = std::fs::read_to_string(root.join(CACHE_DIR).join("web.companies.json")).unwrap();
    assert!(!file.contains("Company A3"), "what expired is removed, not only ignored: {file}");

    // Another definition is not answered from this one's answers; its pace is not part of it.
    live(&COMPANIES.replace("per_minute = 60", "per_minute = 30"), &stand, &root).lookup_all(&rows(&["A2"]), &step).unwrap();
    assert_eq!(stand.urls().len(), 5);
    live(&COMPANIES.replace("/attributes/size", "/attributes/staff"), &stand, &root).lookup_all(&rows(&["A2"]), &step).unwrap();
    assert_eq!(stand.urls().len(), 6);

    // The operator's command.
    assert_eq!(super::connector::clear(&root, Some("others")).unwrap(), Vec::<String>::new());
    assert_eq!(super::connector::clear(&root, Some("companies")).unwrap(), ["web.companies"]);
    l.lookup_all(&rows(&["A2"]), &step).unwrap();
    assert_eq!(stand.urls().len(), 7);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_busy_service_is_waited_for_and_a_failure_keeps_what_was_answered() {
    let (root, stand) = (folder("busy"), Stand::new());
    let l = live(COMPANIES, &stand, &root);
    *stand.script.lock().unwrap() = vec![Ok(Reply { status: 429, retry_after: Some(7), body: String::new() }), Err("no connection".into())];
    assert_eq!(names(&l.lookup_all(&rows(&["A1"]), &Step::default()).unwrap()), [Some("Company A1".into())]);
    let s = Duration::from_secs;
    assert_eq!(*stand.waits.lock().unwrap(), [s(7), s(1), s(4), s(1)], "what it asked for, then longer each time, at the connector's pace");

    // The first request is answered, the second never: the refresh fails, and the next one asks only for the second.
    let ok = r#"{"data":[{"id":"A2","attributes":{"name":"Company A2"}},{"id":"A3","attributes":{"name":"Company A3"}}]}"#;
    *stand.script.lock().unwrap() = vec![reply(200, ok), reply(503, "A4 is what you sent"), reply(503, ""), reply(503, ""), reply(503, "")];
    let e = l.lookup_all(&rows(&["A2", "A3", "A4"]), &Step::default()).unwrap_err();
    assert!(e.contains("Acme Data is not answering now (HTTP 503)") && !e.contains("A4"), "{e}");
    let before = stand.urls().len();
    l.lookup_all(&rows(&["A2", "A3", "A4"]), &Step::default()).unwrap();
    assert_eq!(stand.urls()[before..], ["https://api.acme.example/v1/companies?ids=A4"]);

    // Refusals say what to do, never a value, an address or the key.
    for (answer, says) in [(reply(401, "bad the-key-123"), "ACME_DATA_KEY"), (reply(400, "A5?"), "answered HTTP 400"), (reply(200, "<html>A5"), "not JSON")] {
        *stand.script.lock().unwrap() = vec![answer];
        let e = l.lookup_all(&rows(&["A5"]), &Step::default()).unwrap_err();
        assert!(e.contains(says) && !e.contains("A5") && !e.contains("the-key") && !e.contains("https://"), "{e}");
    }
    let none = Arc::new(Stand { key: None, ..Arc::into_inner(Stand::new()).unwrap() });
    let e = live(COMPANIES, &none, &root).lookup_all(&rows(&["A5"]), &Step::default()).unwrap_err();
    assert!(e.contains("set the environment variable ACME_DATA_KEY") && none.urls().is_empty(), "{e}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn values_are_written_so_that_they_stay_values() {
    let (root, stand) = (folder("values"), Stand::new());
    // In an address: a separator, a quote and a brace are part of the value; one with a comma goes alone.
    live(COMPANIES, &stand, &root).lookup_all(&rows(&["A1", "a&b=\"{id}/é", "x,y", "A2"]), &Step::default()).unwrap();
    let ids: Vec<String> = stand.urls().iter().map(|u| u.split("ids=").nth(1).unwrap().to_string()).collect();
    assert_eq!(ids, ["x%2Cy", "A1,a%26b%3D%22%7Bid%7D%2F%C3%A9", "A2"]);

    // In a body: a value with quotes, or that looks like another place, stays one JSON text.
    let post = r#"
format = 1
name = "score"
sends_to = "Acme Score"
[request]
method = "POST"
url = "https://api.acme.example/score"
body = '{"company": {"name": "{name}", "city": "{city}"}}'
[[inputs]]
name = "name"
[[inputs]]
name = "city"
[response]
record = "/result"
[[outputs]]
name = "score"
type = "decimal"
from = "/value"
"#;
    let stand = Stand::new();
    *stand.script.lock().unwrap() = vec![reply(200, r#"{"result":{"value":7.25}}"#)];
    let l = live(post, &stand, &root);
    let asked = vec![vec![Value::Text("Ana \"{city}\" \\ Co".into()), Value::Text("Rio".into())], vec![Value::Text("No city".into()), Value::Null]];
    let found = l.lookup_all(&asked, &Step::default()).unwrap();
    assert_eq!((found[0][0].to_text().as_deref(), found[1][0].to_text()), (Some("7.25"), None));
    let calls = stand.calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "a row without its city is not sent");
    let sent: serde_json::Value = serde_json::from_str(calls[0].body.as_deref().unwrap()).unwrap();
    assert_eq!(sent, serde_json::json!({ "company": { "name": "Ana \"{city}\" \\ Co", "city": "Rio" } }));
    assert!(calls[0].headers.contains(&("Content-Type".into(), "application/json".into())));
    assert_eq!(format!("{:?}", calls[0]), "Call(POST …)", "what is sent is not logged by accident");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_query_that_sends_values_needs_a_purpose_and_a_refresh_and_is_not_previewed() {
    use crate::flow::{self, Flow, FlowContext};
    let c = Connector::from_toml(COMPANIES).unwrap();
    let ds = [crate::model::DataSource::from_toml(
        "format = 1\nname = \"SUPPLIERS\"\nkind = \"csv\"\npath = \"data/s.csv\"\n[table]\nname = \"suppliers\"\n[[table.columns]]\nname = \"id\"\ntype = \"text\"\n",
    )
    .unwrap()];
    let flow = |refresh: &str, more: &str| {
        Flow::from_json(&format!(
            r#"{{ "format": 1, "name": "suppliers_q", {refresh} "nodes": [
  {{ "id": "s", "kind": "source", "source": "SUPPLIERS" }},
  {{ "id": "e", "kind": "enrich", "inputs": ["s"], "provider": "web.companies", "map": {{ "id": "id" }}, "add": {{ "legal_name": "legal_name" }} {more} }},
  {{ "id": "out", "kind": "output", "inputs": ["e"], "fields": [{{ "column": "legal_name", "label": "Company", "role": "dimension" }}] }} ] }}"#
        ))
        .unwrap()
    };
    let providers: [&dyn Provider; 1] = [&c];
    let cx = FlowContext { sources: &ds, providers: &providers };
    let problems = |f: &Flow| f.analyze(&cx).problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>();
    let bare = problems(&flow("", ""));
    assert_eq!(bare.len(), 2, "{bare:?}");
    assert!(bare[0].contains("sends values to Acme Data: write its purpose"), "{bare:?}");
    assert!(bare[1].contains("must be materialized"), "{bare:?}");
    let refresh = r#""refresh": { "mode": "materialized" },"#;
    let good = flow(refresh, r#", "purpose": "Know who we buy from", "expiry_days": 90"#);
    assert_eq!(problems(&good), Vec::<String>::new());
    assert!(problems(&flow(refresh, r#", "purpose": "x", "expiry_days": 0"#))[0].contains("from 1 to 3650 days"));

    // The IDE's preview reads the steps before it, and never sends.
    let a = good.analyze(&cx);
    let mut read = |_: &str, _: &[String]| Ok(vec![vec![Some("A1".to_string())]]);
    let today = crate::formula::EvalContext::now();
    assert_eq!(flow::run(&good, &a, &cx, Some("s"), &mut read, &today).unwrap().rows.len(), 1);
    let e = flow::run(&good, &a, &cx, None, &mut read, &today).unwrap_err().to_string();
    assert!(e.contains("runs only when the query is refreshed"), "{e}");
}
