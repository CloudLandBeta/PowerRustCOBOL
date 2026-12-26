// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T61: the browser host's side of an insight's frame. A verified version is reported as the
//! desktop reports it; a page's call is checked by the desktop's rule and sent rebuilt, under an id of
//! the insights' range, and its answer finds the frame that asked; a note becomes the Viewer's
//! properties and events; a closed form or a new source leaves nothing behind.

use super::*;
use cobolt_forms::xml::load_form_from_str;
use cobolt_wasm_abi::manifest::{ControlEntry, FormEntry, HandlerEntry, Limits, VariantInfo};
use serde_json::{json, Value};

const EVENTS: [&str; 9] = [
    "onLoaded",
    "onError",
    "onInsightVisualClick",
    "onInsightSelectionChanged",
    "onInsightFilterChanged",
    "onInsightVersionChanged",
    "onInsightArchived",
    "onInsightAsked",
    "onLoadProgress",
];

fn host() -> Host {
    let form = load_form_from_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Form name="main-form" title="Sales" width="960" height="640" index-base="1">
  <Control id="VWR-1" type="Viewer" x="0" y="0" w="900" h="600"><Property name="Source">insight:sales</Property></Control>
</Form>"#,
    )
    .expect("the form loads");
    let manifest = Manifest {
        contract: None,
        remote: Vec::new(),
        capabilities: Vec::new(),
        abi: 1,
        generator: "test".into(),
        project: "sales".into(),
        variant: VariantInfo { multi_memory: true, conformance: false },
        limits: Limits::default(),
        names: Vec::new(),
        events: EVENTS.iter().map(|e| e.to_string()).collect(),
        forms: vec![FormEntry {
            file: None,
            id: 0,
            name: "main-form".into(),
            main: true,
            instances: 1,
            region_size: 64,
            controls: vec![ControlEntry { id: 3, name: "VWR-1".into(), kind: "Viewer".into() }],
            // Every event but onLoadProgress is bound.
            handlers: (0..EVENTS.len() as u32 - 1).map(|event| HandlerEntry { ctrl: 3, event, entry: event }).collect(),
            layers: vec![],
        }],
        builtins: vec![],
        imports: vec![],
        sizes: Default::default(),
    };
    let mut h = Host::new(manifest, HostOptions::default());
    h.add_form(form).unwrap();
    h.create_tree(0, 0, None, Vec::new()).expect("the tree builds");
    h
}

fn queue(h: &Host) -> Vec<String> {
    h.work.iter().filter_map(|w| if let Work::Event(e) = w { Some(h.manifest.events[e.event as usize].clone()) } else { None }).collect()
}

fn record(insight: &str, version: &str, filters: &str) -> Value {
    json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": insight, "IQ-VERSION": version, "IQ-PAGE": "overview", "IQ-VISUAL": "v-donut", "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters })
}

fn frame(record: Value) -> String {
    json!({ "program": "INSIGHT-SERVICE", "args": [{ "mode": "value", "json": record }], "returning": true }).to_string()
}

fn pages() -> Vec<(String, String)> {
    vec![("overview".into(), "Overview".into()), ("regions".into(), "Regions & channels".into())]
}

#[test]
fn a_verified_version_is_reported_as_on_the_desktop() {
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    h.work.clear();
    h.insight_opened(0, v, "insight:sales", 3, &pages(), true, 0);
    let get = |h: &Host, p: &str| h.trees[&0].get(v, p);
    assert_eq!((get(&h, "Format").as_str(), get(&h, "InsightVersion").as_str(), get(&h, "View1InsightVersion").as_str()), ("Insight", "3", "3"));
    assert_eq!((get(&h, "Page").as_str(), get(&h, "_PageCount").as_str(), get(&h, "_LoadedSource").as_str()), ("1", "2", "insight:sales"));
    assert_eq!(get(&h, "_InsightPages"), "overview\tOverview\nregions\tRegions & channels");
    assert_eq!(queue(&h), ["onLoaded"], "onLoaded is bound and queued; onLoadProgress is not bound");
    assert_eq!(h.insight_shown(0, v), Some(&cobolt_forms::viewer_insight::ShownVersion { insight: "sales".into(), version: 3 }));

    h.work.clear();
    h.insight_failed(0, v, "The version's files do not match its manifest.");
    assert_eq!(get(&h, "LastError"), "The version's files do not match its manifest.");
    assert_eq!(queue(&h), ["onError"]);
    assert!(h.insight_shown(0, v).is_none(), "a failed insight is shown no more");
}

#[test]
fn a_pages_call_is_checked_sent_rebuilt_and_answered_to_the_frame_that_asked() {
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    assert_eq!(h.insight_call(0, v, 1, &frame(record("sales", "3", ""))), Err("this Viewer shows no insight".into()), "no call before the version is shown");
    h.insight_opened(0, v, "insight:sales", 3, &pages(), true, 0);
    let _ = h.take_outbox();

    // A good call: sent under an id of the insights' range, as the frame the checked record makes.
    h.insight_call(0, v, 7, &frame(record("sales", "3", r#"{"slicers":[{"field":"region","values":["x' OR '1'='1"]}]}"#))).unwrap();
    let out = h.take_outbox();
    let [Outbound::Request { id, frame: bytes }] = out.as_slice() else { panic!("one request: {out:?}") };
    let id = *id;
    assert!(crate::insight::is_insight_id(id));
    let sent: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(sent["program"], "INSIGHT-SERVICE");
    assert_eq!(sent["args"][0]["json"]["IQ-VISUAL"], "v-donut");
    assert_eq!(sent.as_object().unwrap().len(), 3, "program, args and returning only: {sent}");

    // Refused, and nothing sent: another insight, another version, a statement, another program, an extra field.
    let refused = |h: &mut Host, f: String, says: &str| {
        let e = h.insight_call(0, v, 8, &f).unwrap_err();
        assert!(e.contains(says), "{e} (wanted {says})");
        assert!(h.take_outbox().is_empty(), "a refused call sends nothing");
    };
    refused(&mut h, frame(record("payroll", "3", "")), "the insight payroll");
    refused(&mut h, frame(record("sales", "2", "")), "version 2");
    refused(&mut h, frame(record("sales", "3", r#"{"statement":"SELECT 1"}"#)), "filters were refused");
    refused(&mut h, json!({ "program": "PAYROLL", "args": [], "returning": true }).to_string(), "INSIGHT-SERVICE only");
    refused(&mut h, json!({ "program": "INSIGHT-SERVICE", "args": [{ "mode": "value", "json": record("sales", "3", "") }], "returning": true, "token": "x" }).to_string(), "a field token");

    // The answer goes to the frame and call that asked, once.
    let Some(InsightReply::Page(answered)) = h.insight_answer(id, br#"{"result":{"returning":{"IA-STATUS":"00"}}}"#.to_vec()) else { panic!("the page's answer") };
    assert_eq!((answered.inst, answered.ctl, answered.ask), (0, v, 7));
    assert_eq!(answered.result.map(|t| serde_json::from_str::<Value>(&t).unwrap()), Ok(json!({"IA-STATUS": "00"})));
    assert!(h.insight_answer(id, b"{}".to_vec()).is_none(), "answered once");

    // A Viewer that moved on hears nothing of its old calls.
    h.insight_call(0, v, 9, &frame(record("sales", "3", ""))).unwrap();
    let late = sent_ids(&mut h)[0];
    h.insight_closed(0, v);
    assert!(h.insight_answer(late, br#"{"result":{"returning":{}}}"#.to_vec()).is_none());
}

fn sent_ids(h: &mut Host) -> Vec<u32> {
    h.take_outbox().into_iter().filter_map(|o| if let Outbound::Request { id, .. } = o { Some(id) } else { None }).collect()
}

#[test]
fn at_most_four_of_a_pages_calls_are_out_at_a_time_as_on_the_desktop() {
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    h.insight_opened(0, v, "insight:sales", 3, &pages(), true, 0);
    let _ = h.take_outbox();
    for ask in 1..=6 {
        h.insight_call(0, v, ask, &frame(record("sales", "3", ""))).unwrap();
    }
    let first = sent_ids(&mut h);
    assert_eq!(first.len(), cobolt_forms::viewer_insight::CALLS_AT_ONCE, "four out, two waiting");
    // One answered: the next goes out, in the order the page asked.
    let Some(InsightReply::Page(a)) = h.insight_answer(first[0], br#"{"result":{"returning":{}}}"#.to_vec()) else { panic!("the page's answer") };
    assert_eq!(a.ask, 1);
    let next = sent_ids(&mut h);
    assert_eq!(next.len(), 1);
    assert_eq!(h.insight_waiting.len(), 1, "the sixth still waits");
    // The Viewer moves on: what waited is dropped, the answers find nobody, nothing more is sent.
    h.insight_closed(0, v);
    assert!(h.insight_answer(next[0], b"{}".to_vec()).is_none() && h.insight_answer(first[1], b"{}".to_vec()).is_none());
    assert!(sent_ids(&mut h).is_empty() && h.insight_waiting.is_empty());
}

#[test]
fn a_pages_notes_are_the_viewers_properties_and_events() {
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    h.insight_note(0, v, &json!({"note": "click", "visual": "v-line", "field": "month", "value": "Mar"}));
    assert!(queue(&h).is_empty() && h.trees[&0].get(v, "ClickedVisual").is_empty(), "no note is heard before the version is shown");
    h.insight_opened(0, v, "insight:sales", 3, &pages(), true, 0);
    h.work.clear();

    h.insight_note(0, v, &json!({"note": "click", "visual": "v-line", "field": "month", "value": "Mar"}));
    let get = |h: &Host, p: &str| h.trees[&0].get(v, p);
    assert_eq!((get(&h, "ClickedVisual").as_str(), get(&h, "ClickedField").as_str(), get(&h, "ClickedValue").as_str()), ("v-line", "month", "Mar"));
    assert_eq!(queue(&h), ["onInsightVisualClick"]);

    h.work.clear();
    h.insight_note(0, v, &json!({"note": "selection", "selection": {"field": "month", "values": ["Mar"]}}));
    assert_eq!(serde_json::from_str::<Value>(&get(&h, "InsightSelection")).unwrap(), json!({"field": "month", "values": ["Mar"]}));
    assert_eq!(queue(&h), ["onInsightSelectionChanged"]);

    h.work.clear();
    h.insight_note(0, v, &json!({"note": "page", "page": "regions", "number": 2}));
    assert_eq!((get(&h, "Page").as_str(), get(&h, "View1Page").as_str()), ("2", "2"));
    h.insight_note(0, v, &json!({"note": "ready"}));
    h.insight_note(0, v, &json!({"note": "something later pages say"}));
    assert!(queue(&h).is_empty(), "a page change, ready and an unknown note raise nothing here");

    // The form closes: nothing of its insight stays.
    h.insight_call(0, v, 1, &frame(record("sales", "3", ""))).unwrap();
    h.destroy(0);
    assert!(h.insight_frames.is_empty() && h.insight_calls.is_empty());
}

/// P13: before the page is shown, the Backend is asked to vouch for the manifest. Its answer is the player's, never a
/// page's; a Viewer that moved on hears nothing of it.
#[test]
fn the_backend_is_asked_to_vouch_for_a_manifest_before_the_page_is_shown() {
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    let sha = "ab".repeat(32);
    h.insight_vouch(0, v, "sales", 3, &sha).unwrap();
    let out = h.take_outbox();
    let [Outbound::Request { id, frame: bytes }] = out.as_slice() else { panic!("one request: {out:?}") };
    let id = *id;
    assert!(crate::insight::is_insight_id(id));
    let sent: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!((sent["program"].as_str(), sent["args"][0]["json"]["IQ-VISUAL"].as_str()), (Some("INSIGHT-SERVICE"), Some("@manifest")));

    let reply = |status: &str, message: &str, hash: &str| {
        let table = format!("{{\"columns\":[\"manifest\"],\"rows\":[[\"{hash}\"]]}}");
        json!({ "result": { "returning": { "IA-STATUS": status, "IA-MESSAGE": message, "IA-JSON": if status == "00" { table } else { String::new() } } } }).to_string().into_bytes()
    };
    assert_eq!(h.insight_answer(id, reply("00", "", &sha)), Some(InsightReply::Vouched { inst: 0, ctl: v, result: Ok(()) }));
    assert_eq!(h.insight_answer(id, reply("00", "", &sha)), None, "answered once");
    assert!(queue(&h).is_empty() && h.insight_shown(0, v).is_none(), "the player shows the version; the answer alone shows nothing");

    h.insight_vouch(0, v, "sales", 3, &sha).unwrap();
    let refused = sent_ids(&mut h)[0];
    assert_eq!(h.insight_answer(refused, reply("90", "not the published one.", "")), Some(InsightReply::Vouched { inst: 0, ctl: v, result: Err("not the published one.".into()) }));
    h.insight_vouch(0, v, "sales", 3, &sha).unwrap();
    let other = sent_ids(&mut h)[0];
    assert_eq!(h.insight_answer(other, reply("00", "", &"cd".repeat(32))), Some(InsightReply::Vouched { inst: 0, ctl: v, result: Err("the Backend vouched for another manifest".into()) }));
    // The transport's refusal: not vouched.
    h.insight_vouch(0, v, "sales", 3, &sha).unwrap();
    let down = sent_ids(&mut h)[0];
    assert!(matches!(h.insight_answer(down, br#"{"error":{"message":"unreachable"}}"#.to_vec()), Some(InsightReply::Vouched { result: Err(_), .. })));

    h.insight_vouch(0, v, "sales", 3, &sha).unwrap();
    let late = sent_ids(&mut h)[0];
    h.insight_closed(0, v);
    assert_eq!(h.insight_answer(late, reply("00", "", &sha)), None, "the Viewer moved on");
}

/// T63: the insight methods in the browser are the desktop's rules on the Viewer's properties; `InsightRefresh` is a
/// command to the page, whose reading of `live.json` the host reports as the desktop does.
#[test]
fn the_insight_methods_and_a_refresh_in_the_browser_are_the_desktops() {
    use crate::tree::Change;
    let mut h = host();
    let v = h.trees[&0].by_name("VWR-1").unwrap();
    let get = |h: &Host, p: &str| h.trees[&0].get(v, p);
    let call = |h: &mut Host, m: &str, args: &[&str]| {
        let tree = h.trees.get_mut(&0).unwrap();
        tree.take_changes();
        let out = crate::methods::call(tree, v, m, args).expect("answered");
        let commands: Vec<String> = tree.take_changes().into_iter().filter_map(|c| if let Change::Command { name, .. } = c { Some(name) } else { None }).collect();
        (out.events.iter().map(|e| e.event).collect::<Vec<_>>(), commands)
    };
    // Showing no insight yet.
    assert_eq!(call(&mut h, "InsightGoToPage", &["regions"]).0, ["onError"]);
    assert_eq!(get(&h, "LastError"), cobolt_forms::viewer_insight::NO_INSIGHT);

    h.insight_opened(0, v, "insight:sales", 3, &pages(), true, 0);
    assert_eq!(call(&mut h, "InsightGoToPage", &["Regions & channels"]), (vec![], vec![]));
    assert_eq!((get(&h, "Page").as_str(), get(&h, "View1Page").as_str()), ("2", "2"));
    assert_eq!(call(&mut h, "InsightSetFilter", &["region", "South"]).0, ["onInsightFilterChanged"]);
    assert!(get(&h, "InsightFilters").contains("South"));
    assert_eq!(call(&mut h, "InsightClearFilters", &[]).0, ["onInsightFilterChanged"]);
    assert_eq!(call(&mut h, "InsightRefresh", &[]), (vec![], vec![cobolt_forms::viewer_insight::REFRESH_COMMAND.to_string()]), "the page reads live.json");
    // A program in a browser has no files: an export the form allows says so.
    h.trees.get_mut(&0).unwrap().set(v, "InsightAllowExport", "CSV");
    assert_eq!(call(&mut h, "InsightExport", &["CSV", "sales.csv"]).0, ["onError"]);
    assert_eq!(get(&h, "LastError"), cobolt_forms::viewer_insight::EXPORT_IN_BROWSER);

    // A question goes to the page; how it ended comes back as a note (M10).
    h.trees.get_mut(&0).unwrap().set(v, "InsightAskBar", "true");
    assert_eq!(call(&mut h, "InsightAsk", &["Sales by region?"]), (vec![], vec![]));
    assert_eq!(get(&h, cobolt_forms::viewer_insight::ASK_PROP), "Sales by region?");
    h.work.clear();
    h.insight_note(0, v, &serde_json::json!({ "note": "asked", "question": "Sales by region?", "answer": "Sales by region", "error": "" }));
    assert_eq!((queue(&h), get(&h, "AskedAnswer").as_str(), get(&h, cobolt_forms::viewer_insight::ASK_PROP).as_str()), (vec!["onInsightAsked".to_string()], "Sales by region", ""));
    h.insight_note(0, v, &serde_json::json!({ "note": "asked", "question": "x", "answer": "", "error": "No model." }));
    assert_eq!((queue(&h).last().map(String::as_str), get(&h, "LastError").as_str()), (Some("onError"), "No model."));

    // What the page found. Archived: once, and the page stays.
    h.work.clear();
    h.insight_archived(0, v, true);
    h.insight_archived(0, v, true);
    assert_eq!(queue(&h), ["onInsightArchived"]);
    assert!(h.insight_shown(0, v).is_some());
    h.insight_archived(0, v, false);
    assert_eq!(get(&h, cobolt_forms::viewer_insight::ARCHIVED_PROP), "");

    // Another version live: shown on the page the reader was on, by its id, which is now the third.
    h.work.clear();
    let v4 = vec![("summary".to_string(), "Summary".to_string()), ("overview".to_string(), "Overview".to_string()), ("regions".to_string(), "Regions".to_string())];
    h.insight_version_changed(0, v, "insight:sales", 4, &v4, false);
    assert_eq!((get(&h, "InsightVersion").as_str(), get(&h, "Page").as_str(), get(&h, "_PageCount").as_str()), ("4", "3", "3"));
    assert_eq!(queue(&h), ["onInsightVersionChanged"], "not a load: no onLoaded");
    assert_eq!(h.insight_shown(0, v).map(|s| s.version), Some(4));
    // A page the new version does not have: its first.
    h.insight_version_changed(0, v, "insight:sales", 5, &pages()[..1], false);
    assert_eq!(get(&h, "Page"), "1");

    // A record that cannot be read: why, and the page stays.
    h.work.clear();
    h.insight_refresh_failed(0, v, "The insight \"sales\" is not published on this site (404).");
    assert_eq!(queue(&h), ["onError"]);
    assert_eq!(h.insight_shown(0, v).map(|s| s.version), Some(5));
}
