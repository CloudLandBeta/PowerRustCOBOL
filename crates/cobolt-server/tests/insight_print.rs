// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T82, T83 (R11, A13): `insight print`, and a COBOL program that calls INSIGHT-PRINT, over a copy of `examples/PowerInsights` with a paper report page, its rows
//! read from the example's own data through the generated INSIGHT-SERVICE, on the interpreter and on the Backend as a
//! module. The files are read back: the identity printed as sees its regions, and so do the totals.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use cobolt_server::refresh::Opened;
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["bin", "debug", "temp", "dist", "agentic_ai"].contains(&name.as_str()) || name.ends_with(".lck") {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&name));
        } else {
            std::fs::copy(e.path(), dst.join(&name)).unwrap();
        }
    }
}

/// A listing of the ledger by region, each region on its own sheets, with its total and the report's.
fn paper() -> Value {
    let el = |id: &str, x: f64, what: Value| json!({ "id": id, "x": x, "y": 0.0, "w": 150.0, "h": 20.0, "what": what });
    let sum = |over: &str| json!({ "summary": { "field": "revenue", "agg": "sum", "over": over, "format": "cents" } });
    json!({ "id": "listing", "name": "Sales listing", "visuals": [], "paper": {
        "rows": { "query": "q-print" },
        "groups": [{ "field": "region", "newPage": true }],
        "sort": [{ "field": "month" }],
        "bands": [
            { "kind": { "groupHeader": 0 }, "height": 20.0, "elements": [el("g", 0.0, json!({ "text": { "text": "Region {region}" } }))] },
            { "kind": "detail", "height": 20.0, "elements": [el("m", 0.0, json!({ "field": { "field": "month" } })), el("r", 200.0, json!({ "field": { "field": "revenue", "format": "cents" } }))] },
            { "kind": { "groupFooter": 0 }, "height": 20.0, "elements": [el("s", 200.0, sum("group"))] },
            { "kind": "reportFooter", "height": 40.0, "elements": [el("t", 200.0, sum("report")),
                json!({ "id": "who", "x": 0.0, "y": 20.0, "w": 500.0, "h": 20.0, "what": { "text": { "text": "By {user}, {access}" } } })] },
        ]
    } })
}

/// A program of the developer's that prints a page with INSIGHT-PRINT (T83).
const REPORT: &str = r#"       IDENTIFICATION DIVISION.
       PROGRAM-ID. PRINT-REPORT.
       DATA DIVISION.
       LINKAGE SECTION.
       01 LK-PAGE PIC X(64).
       COPY "backend/generated/insights/INSIGHT-PRINT-REQUEST.cpy".
       COPY "backend/generated/insights/INSIGHT-PRINT-RESULT.cpy".
       PROCEDURE DIVISION USING LK-PAGE INSIGHT-PRINT-REQUEST INSIGHT-PRINT-RESULT.
       MAIN-PARA.
           CALL "INSIGHT-PRINT" USING
               BY CONTENT "sales-performance-2026"
               BY CONTENT LK-PAGE
               BY CONTENT "PDF"
               BY REFERENCE INSIGHT-PRINT-REQUEST
               BY REFERENCE INSIGHT-PRINT-RESULT
           GOBACK.
"#;

/// The texts of a PDF's sheets, in the order drawn, and how many sheets it has.
fn texts(pdf: &Path) -> (Vec<String>, usize) {
    let bytes = std::fs::read(pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "{}", pdf.display());
    let find = |from: usize, what: &[u8]| bytes[from..].windows(what.len()).position(|w| w == what).map(|p| from + p);
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(start) = find(at, b"stream\n").map(|p| p + 7) {
        let end = find(start, b"\nendstream").unwrap();
        let mut text = String::new();
        if flate2::read::ZlibDecoder::new(&bytes[start..end]).read_to_string(&mut text).is_ok() {
            out.extend(text.split("Tm <").skip(1).filter_map(|t| {
                let hex = t.split_once("> Tj")?.0;
                (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok().map(char::from)).collect::<Option<String>>()
            }));
        }
        at = end + 10;
    }
    let ascii: String = bytes.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    (out, ascii.matches("/Type/Page/").count())
}

#[test]
fn a_paper_page_is_printed_as_the_identity_named_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-t82-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let cins = dir.join(format!("insights/{ID}/insight.cins"));
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&cins).unwrap()).unwrap();
    doc["queries"].as_array_mut().unwrap().push(json!({ "id": "q-print", "name": "Lines", "source": "LEDGER", "lang": "sql",
        "text": "SELECT l.month, l.channel, l.revenue, c.region\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id" }));
    let titles: Vec<String> = doc["pages"][0]["visuals"].as_array().unwrap().iter().map(|v| v["title"].as_str().unwrap().to_owned()).collect();
    doc["pages"].as_array_mut().unwrap().push(paper());
    doc["parameters"] = json!([{ "name": "period", "type": "text", "list": true }]);
    if doc["filters"].is_null() {
        doc["filters"] = json!([]);
    }
    doc["filters"].as_array_mut().unwrap().push(json!({ "id": "f-period", "field": "month", "label": "Month", "kind": "values", "param": { "value": "period" } }));
    std::fs::write(&cins, doc.to_string()).unwrap();
    std::fs::write(dir.join("backend/src/print-report.cbl"), REPORT).unwrap();
    let exports = dir.join("backend/exports.toml");
    let own = std::fs::read_to_string(&exports).unwrap();
    std::fs::write(&exports, format!("{own}\n[[export]]\nprogram = \"PRINT-REPORT\"\n")).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let manifest = dir.join("PowerInsights.project.toml");
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let load = || Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&load(), &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module: Arc<dyn Engine> = Arc::new(cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap());

    let engines: [(&str, Arc<dyn Engine>); 2] = [("interpreter", Arc::new(cobolt_server::exec::InterpreterEngine)), ("module", module)];
    for (which, engine) in engines {
        let out_dir = dir.join("printed").join(which);
        // `insight print` with `args`, on a development run's Backend or a release one's: the exit code and what it said.
        let print = |args: &[&str], drafts: bool| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let open = |_: &Path| Ok(Opened { backend: load(), engine: engine.clone(), drafts });
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let code = cobolt_server::print::command("rcrun", Some(&dir), &args, "operator", &|_| "en-US".into(), &open, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        };
        let to = |name: &str| out_dir.join(name).display().to_string();

        // Everybody's rows, into one file.
        let all = to("all.pdf");
        let (code, said, err) = print(&[ID, "--page", "sales LISTING", "--version", "draft", "--as", "lee", "--claim", "regions=*", "--out", &all], true);
        assert_eq!(code, 0, "{which}: {said}{err}");
        let (every, sheets) = texts(Path::new(&all));
        let regions: Vec<&str> = every.iter().filter_map(|t| t.strip_prefix("Region ")).collect();
        assert!(regions.len() > 1 && regions.contains(&"South"), "{which}: {regions:?}");
        assert_eq!(sheets, regions.len(), "{which}: a sheet for each region: {said}");
        assert!(said.contains(&format!("{sheets} sheets, 1 file, as lee")), "{which}: {said}");

        // A service identity that has one region prints that region: its rows, its total, its sheets (A13).
        let south = to("south.pdf");
        let (code, said, err) = print(&[ID, "--page", "listing", "--version", "draft", "--as", "svc-billing", "--claim", "regions=South", "--out", &south], true);
        assert_eq!(code, 0, "{which}: {said}{err}");
        let (seen, sheets) = texts(Path::new(&south));
        assert_eq!((seen.iter().filter_map(|t| t.strip_prefix("Region ")).collect::<Vec<_>>(), sheets), (vec!["South"], 1), "{which}");
        let start = every.iter().position(|t| t == "Region South").unwrap();
        let end = every[start + 1..].iter().position(|t| t.starts_with("Region ")).map_or(every.len(), |e| start + 1 + e);
        let its_own = &every[start..end];
        let lines = seen.len() - 2;
        assert_eq!(seen[..lines], its_own[..lines], "{which}: South's rows and total, as they are in everybody's report");
        assert_eq!(seen[lines], seen[lines - 1], "{which}: the report's total is South's");
        assert_eq!(seen[lines + 1], "By svc-billing, region = South", "{which}");

        // A file for each month.
        let months = to("months");
        let (code, said, err) = print(&[ID, "--page", "listing", "--version", "draft", "--as", "svc-billing", "--claim", "regions=South", "--split-by", "month", "--out", &months], true);
        assert_eq!(code, 0, "{which}: {said}{err}");
        let mut files: Vec<String> = std::fs::read_dir(&months).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        let of_month = its_own.iter().filter(|t| files.contains(&format!("listing-{t}.pdf"))).collect::<std::collections::BTreeSet<_>>();
        assert!(files.len() > 1 && of_month.len() == files.len(), "{which}: {files:?} {its_own:?}");
        for f in &files {
            let month = f.strip_prefix("listing-").and_then(|f| f.strip_suffix(".pdf")).unwrap();
            let (t, _) = texts(&Path::new(&months).join(f));
            assert!(t.iter().any(|t| t == month) && of_month.iter().all(|m| *m == month || !t.contains(m)), "{which}: {f}: {t:?}");
        }

        // A filter keeps what it names.
        let first = files[0].strip_prefix("listing-").unwrap().strip_suffix(".pdf").unwrap();
        let one = to("one.pdf");
        let (code, said, err) = print(&[ID, "--page", "listing", "--version", "draft", "--as", "lee", "--claim", "regions=South", "--filter", &format!("month={first}"), "--out", &one], true);
        assert_eq!(code, 0, "{which}: {said}{err}");
        let whole = texts(&Path::new(&months).join(&files[0])).0;
        assert_eq!(texts(Path::new(&one)).0[..3], whole[..3], "{which}: the filter and the split give the same rows");
        // So does the parameter that filter is linked to.
        let linked = to("linked.pdf");
        let (code, said, err) = print(&[ID, "--page", "listing", "--version", "draft", "--as", "lee", "--claim", "regions=South", "--param", &format!("period={first}"), "--out", &linked], true);
        assert_eq!(code, 0, "{which}: {said}{err}");
        assert_eq!(texts(Path::new(&linked)).0, texts(Path::new(&one)).0, "{which}: the parameter and the filter give the same sheets");

        // An identity whose claims name no region sees no row, and its split writes no file.
        let none = to("none");
        let (code, said, _) = print(&[ID, "--page", "listing", "--version", "draft", "--as", "nobody", "--split-by", "month", "--out", &none], true);
        assert!(code == 0 && said.contains("no rows for nobody") && !Path::new(&none).exists(), "{which}: {code} {said}");

        // A dashboard page (§12): the sheets it prints on, each visual with the values its identity may see.
        let board = |who: &str, regions: &str| {
            let file = to(&format!("overview-{who}.pdf"));
            let (code, said, err) = print(&[ID, "--page", "Overview", "--version", "draft", "--as", who, "--claim", &format!("regions={regions}"), "--out", &file], true);
            let (t, sheets) = texts(Path::new(&file));
            assert!(code == 0 && said.contains(&format!("{sheets} sheet")) && said.contains(&format!("1 file, as {who}")), "{which}: {code} {said}{err}");
            assert!(titles.iter().all(|title| t.contains(title)), "{which}: {titles:?} in {t:?}");
            t
        };
        let (theirs, souths) = (board("lee", "*"), board("svc-billing", "South"));
        assert_ne!(theirs, souths, "{which}: South's values are not everybody's");

        // Refused, each with its reason and no file.
        for (more, drafts, why) in [
            (vec!["--page", "overview", "--version", "draft", "--split-by", "month"], true, "cannot be split"),
            (vec!["--page", "Bill", "--version", "draft"], true, ", Sales listing."),
            (vec!["--page", "listing", "--version", "draft"], false, "published versions only"),
            (vec!["--page", "listing"], true, "no live version"),
            (vec!["--page", "listing", "--version", "draft", "--split-by", "channel"], true, "does not print the field channel"),
            (vec!["--page", "listing", "--version", "draft", "--filter", "colour=red"], true, "A filter names colour"),
            (vec!["--page", "listing", "--version", "draft", "--filter", "month="], true, "has no value"),
            (vec!["--page", "listing", "--version", "draft", "--param", "colour=red"], true, "has no parameter colour"),
        ] {
            let mut args = vec![ID, "--as", "lee", "--claim", "regions=*", "--out", &none];
            args.extend(more);
            let (code, said, err) = print(&args, drafts);
            assert!(code == 1 && err.contains(why) && !Path::new(&none).exists(), "{which}: {why}: {code} {said}{err}");
        }

        // T83: the same page from a COBOL program, as its caller.
        let reports: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let call = |page: &str, request: Value, claims: &[(&str, &str)], drafts: bool| -> Value {
            let backend = load();
            let mut opts = cobolt_server::engine::ExecOptions::plain(Arc::default(), std::time::Duration::from_secs(5));
            opts.claims = claims.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            opts.drafts = drafts;
            let to = reports.clone();
            opts.refused = Some(Box::new(move |code, note, about| to.lock().unwrap().push(format!("{code} {note}: {} {} {}", about.insight, about.version, about.page))));
            let mut filters = vec![json!({ "IP-F-FIELD": "", "IP-F-VALUES": "" }); 16];
            let mut count = 0;
            for (field, values) in request["filters"].as_object().into_iter().flatten() {
                filters[count] = json!({ "IP-F-FIELD": field, "IP-F-VALUES": values });
                count += 1;
            }
            let mut params = vec![json!({ "IP-P-NAME": "", "IP-P-VALUES": "" }); 16];
            let mut given = 0;
            for (name, values) in request["params"].as_object().into_iter().flatten() {
                params[given] = json!({ "IP-P-NAME": name, "IP-P-VALUES": values });
                given += 1;
            }
            let text = |k: &str| request[k].as_str().unwrap_or_default();
            let group = json!({ "IP-VERSION": text("version"), "IP-FOLDER": text("folder"), "IP-SPLIT-BY": text("split"), "IP-LANGUAGE": "", "IP-FILTER-COUNT": count, "IP-FILTER": filters, "IP-PARAM-COUNT": given, "IP-PARAM": params });
            let result = json!({ "IT-STATUS": "", "IT-MESSAGE": "", "IT-SHEETS": 0, "IT-FILES": 0, "IT-PATH": "" });
            let r = engine.execute(backend.program("PRINT-REPORT").unwrap(), &[json!(page).to_string(), group.to_string(), result.to_string()], opts).unwrap_or_else(|e| panic!("{which}: {e:?}"));
            let mut v: Value = serde_json::from_str(&r.args[2]).unwrap();
            for k in ["IT-STATUS", "IT-MESSAGE", "IT-PATH"] {
                v[k] = json!(v[k].as_str().unwrap().trim_end());
            }
            v
        };
        let as_south = [("sub", "svc-billing"), ("regions", "South")];
        let folder = format!("data/prints-{which}");
        let v = call("listing", json!({ "version": "draft", "folder": folder }), &as_south, true);
        assert_eq!((&v["IT-STATUS"], &v["IT-SHEETS"], &v["IT-FILES"], &v["IT-PATH"], &v["IT-MESSAGE"]), (&json!("00"), &json!(1), &json!(1), &json!(format!("{folder}/listing.pdf")), &json!("")), "{which}");
        assert_eq!(texts(&dir.join(v["IT-PATH"].as_str().unwrap())).0, seen, "{which}: what the command printed as the same identity");
        let v = call("Sales listing", json!({ "version": "draft", "folder": format!("{folder}/months"), "split": "month", "filters": { "month": first, "region": "South,São Paulo" } }), &as_south, true);
        assert_eq!((&v["IT-STATUS"], &v["IT-FILES"], &v["IT-PATH"]), (&json!("00"), &json!(1), &json!(format!("{folder}/months"))), "{which}: {v}");
        assert_eq!(texts(&dir.join(format!("{folder}/months/listing-{first}.pdf"))).0, whole, "{which}");
        let v = call("listing", json!({ "version": "draft", "folder": format!("{folder}/one.pdf"), "filters": { "month": first } }), &as_south, true);
        assert_eq!(v["IT-PATH"], json!(format!("{folder}/one.pdf")), "{which}: {v}");
        let v = call("listing", json!({ "version": "draft", "folder": format!("{folder}/linked.pdf"), "params": { "period": first } }), &as_south, true);
        assert_eq!(v["IT-PATH"], json!(format!("{folder}/linked.pdf")), "{which}: {v}");
        assert_eq!(texts(&dir.join(format!("{folder}/linked.pdf"))).0, texts(&dir.join(format!("{folder}/one.pdf"))).0, "{which}");
        assert!(reports.lock().unwrap().iter().all(|r| *r == format!("0 insight report printed: {ID} draft listing")), "{which}: {reports:?}");
        // No claims: no rows, and a split writes nothing.
        let v = call("listing", json!({ "version": "draft", "folder": format!("{folder}/none"), "split": "month" }), &[("sub", "nobody")], true);
        assert_eq!((&v["IT-STATUS"], &v["IT-FILES"]), (&json!("20"), &json!(0)), "{which}: {v}");
        for (page, request, drafts, why) in [
            ("overview", json!({ "version": "draft", "split": "month" }), true, "cannot be split"),
            ("listing", json!({ "version": "draft" }), false, "published versions only"),
            ("listing", json!({}), true, "no live version"),
            ("listing", json!({ "version": "draft", "folder": "../out" }), true, "data folder"),
            ("listing", json!({ "version": "draft", "folder": "insights" }), true, "data folder"),
            ("listing", json!({ "version": "draft", "split": "channel" }), true, "does not print the field channel"),
            ("listing", json!({ "version": "draft", "params": { "colour": "red" } }), true, "has no parameter colour"),
        ] {
            let v = call(page, request, &as_south, drafts);
            assert!(v["IT-STATUS"] == "90" && v["IT-FILES"] == 0 && v["IT-MESSAGE"].as_str().unwrap().contains(why), "{which}: {why}: {v}");
            assert!(reports.lock().unwrap().last().unwrap().starts_with(&format!("90 insight report not printed: {ID} ")), "{which}: {reports:?}");
        }
        assert!(!dir.join(format!("{folder}/none")).exists() && !dir.join("data/prints").exists(), "{which}");
        // The dashboard page from the program: what the command printed as the same identity, but for the time.
        let v = call("overview", json!({ "version": "draft", "folder": folder }), &as_south, true);
        assert_eq!((&v["IT-STATUS"], &v["IT-FILES"], &v["IT-PATH"]), (&json!("00"), &json!(1), &json!(format!("{folder}/overview.pdf"))), "{which}: {v}");
        let untimed = |t: Vec<String>| t.into_iter().filter(|t| !t.contains("/20")).collect::<Vec<_>>();
        assert_eq!(untimed(texts(&dir.join(v["IT-PATH"].as_str().unwrap())).0), untimed(souths), "{which}");
        // No folder named: each print has one of its own, so no caller is handed another's file.
        let own: Vec<String> = (0..2)
            .map(|_| call("listing", json!({ "version": "draft" }), &as_south, true)["IT-PATH"].as_str().unwrap().to_string())
            .collect();
        assert!(own[0] != own[1] && own.iter().all(|p| p.starts_with("data/prints/") && p.ends_with("/listing.pdf") && dir.join(p).is_file()), "{which}: {own:?}");
        std::fs::remove_dir_all(dir.join("data/prints")).unwrap();

        // Who ran it and whom it was printed as: a line for each, the claims by their names only.
        let audit = std::fs::read_to_string(dir.join("insights-audit.log")).unwrap();
        std::fs::remove_file(dir.join("insights-audit.log")).unwrap();
        let lines: Vec<Value> = audit.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 16, "{which}: {audit}");
        let l = &lines[1];
        assert_eq!((&l["action"], &l["actor"], &l["as"], &l["claims"], &l["sheets"], &l["files"], &l["error"]), (&json!("print"), &json!("operator"), &json!("svc-billing"), &json!(["regions"]), &json!(1), &json!(1), &Value::Null), "{which}");
        assert!(lines[8..].iter().all(|l| l["error"].is_string() && l["files"] == 0), "{which}: {audit}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
