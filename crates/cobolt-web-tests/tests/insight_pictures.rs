// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight's pictures are the same in every engine** (spec 117 A4, M15). The shipped insight part draws the
//! golden cases of `cobolt-web-player/parts/insight/tests/golden` in the system's web view — WebKit on macOS, WebView2
//! on Windows, WebKitGTK on Linux, whichever this machine has — and:
//!
//! 1. every picture's markup is its golden file, byte for byte: the numbers behind it came out the same;
//! 2. the web view paints them as Chrome does on the same machine, within [`LIMIT`]: a visual's share of pixels that
//!    find no like pixel in the same place or right beside it. Engines smooth an edge and place a letter by a fraction
//!    of a pixel differently, so equal bytes are not asked; a column a tenth of the chart taller is over the limit, and the
//!    test proves that too.
//!
//! Without the helper or a web view it prints `skipped: ...` and passes, unless `PRC_REQUIRE_WEBVIEW=1`; without Chrome
//! the second part is skipped by name. `PRC_INSIGHT_PICTURES=<folder>` keeps both engines' pictures.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_project_tools::web::preview::{Emulation, PreviewSession};
use cobolt_project_tools::web::runner;
use cobolt_web_tests::{gate, summary, Need};
use serde_json::{json, Value};

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The share of a visual's pixels that may differ between two engines. Set from what WebKit and Chrome measure on one
/// machine; the altered chart below must be over it.
const LIMIT: f64 = 0.01;
/// How far apart two colour channels may be and still be one colour, as smoothing makes them.
const NEAR: i32 = 72;
/// The width of the sheet the pictures are laid on.
const SHEET: u32 = 1000;

/// One picture's place on the sheet.
struct Place {
    file: String,
    markup: String,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

/// The pictures side by side in rows, and the sheet's height.
fn lay_out(pictures: Vec<(String, String, u32, u32)>) -> (Vec<Place>, u32) {
    let (mut x, mut y, mut row, mut out) = (0, 0, 0, Vec::new());
    for (file, markup, w, h) in pictures {
        if x + w > SHEET {
            (x, y, row) = (0, y + row, 0);
        }
        out.push(Place { file, markup, x, y, w, h });
        (x, row) = (x + w, row.max(h));
    }
    (out, y + row)
}

/// The sheet as a page: the pictures' own markup, and the insight's stylesheet, which a table needs.
fn sheet(places: &[Place]) -> String {
    let mut body = String::new();
    for p in places {
        body += &format!("<div class=\"pr-insight-body at\" style=\"left:{}px;top:{}px;width:{}px;height:{}px\">{}</div>\n", p.x, p.y, p.w, p.h, p.markup);
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><style>{}\n\
         html, body {{ margin: 0; background: #0d1117; overflow: hidden; }}\n\
         body {{ --pr-iv-ink: #f6f8fa; --pr-iv-muted: #858a94; --pr-iv-rule: #30363d; --pr-iv-card: #0d1117; color: #f6f8fa; }}\n\
         .at {{ position: absolute; overflow: hidden; font: 13px/1.4 Arial, \"Liberation Sans\", sans-serif; }}\n\
         .at * {{ animation: none !important; transition: none !important; }}</style></head><body>\n{body}</body></html>",
        cobolt_web_bundle::insight::page::insight_css()
    )
}

/// The page that draws the cases with the shipped part and sends what it drew (or why it could not) to `/drawn`.
const DRAWS: &str = r#"<!DOCTYPE html><html><head><meta charset="utf-8"></head><body><script type="module">
const send = (what) => fetch('/drawn', { method: 'POST', body: JSON.stringify(what) });
try {
  const part = await import('/insight.js');
  await part.default({ module_or_path: '/insight_bg.wasm' });
  part.open(await (await fetch('/insight.json')).text());
  const { cases } = await (await fetch('/cases.json')).json();
  send({ agent: navigator.userAgent, drawn: Object.fromEntries(cases.map((c) => [c.file, JSON.parse(part.draw(JSON.stringify(c))).markup])) });
} catch (e) { send({ agent: navigator.userAgent, error: String(e && e.stack || e) }); }
</script></body></html>"#;

type Files = Vec<(&'static str, &'static str, Vec<u8>)>;

/// A loopback server of `files` (address, type, bytes); what a page posts to `/drawn` comes out of the receiver.
fn serve(files: Files) -> (u16, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    let files = std::sync::Arc::new(files);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (files, tx) = (files.clone(), tx.clone());
            // Each on its own thread: an engine opens connections it does not use at once.
            std::thread::spawn(move || answer(stream, &files, &tx));
        }
    });
    (port, rx)
}

fn answer(mut stream: TcpStream, files: &Files, tx: &mpsc::Sender<Value>) {
    let mut read = BufReader::new(stream.try_clone().unwrap());
    let (mut line, mut length) = (String::new(), 0usize);
    if read.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut asked = line.split_whitespace();
    let (method, path) = (asked.next().unwrap_or_default().to_owned(), asked.next().unwrap_or_default().to_owned());
    loop {
        let mut head = String::new();
        if read.read_line(&mut head).unwrap_or(0) == 0 || head.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = head.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let (status, kind, body): (&str, &str, &[u8]) = if method == "POST" && path == "/drawn" {
        let mut body = vec![0; length];
        if read.read_exact(&mut body).is_ok() {
            let _ = tx.send(serde_json::from_slice(&body).unwrap_or(Value::Null));
        }
        ("200 OK", "text/plain", b"")
    } else {
        match files.iter().find(|(at, ..)| *at == path) {
            Some((_, kind, bytes)) => ("200 OK", kind, bytes),
            None => ("404 Not Found", "text/plain", b""),
        }
    };
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(body);
}

/// The example's insight as its bundle carries it (the document the golden cases are drawn from).
fn document() -> String {
    let read = |rel: &str| std::fs::read_to_string(format!("{ROOT}/examples/PowerInsights/insights/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("models/sales.csem")).unwrap();
    let insight = Insight::from_json(&read("sales-performance-2026/insight.cins")).unwrap();
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()
}

/// A picture as RGB, whatever PNG it came as.
struct Picture {
    w: u32,
    h: u32,
    px: Vec<[u8; 3]>,
}

fn read_png(path: &Path) -> Picture {
    let mut decoder = png::Decoder::new(std::fs::File::open(path).unwrap());
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let step = info.color_type.samples();
    assert!(step >= 3, "a picture in {:?}", info.color_type);
    Picture { w: info.width, h: info.height, px: buf[..info.buffer_size()].chunks_exact(step).map(|p| [p[0], p[1], p[2]]).collect() }
}

fn write_png(path: &Path, p: &Picture) {
    let mut e = png::Encoder::new(std::fs::File::create(path).unwrap(), p.w, p.h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&p.px.concat()).unwrap();
}

/// The share of the pixels of `at` that find no like pixel in the other picture, there or right beside: the larger of
/// the two directions, so a mark only one engine painted counts whichever it was.
fn differing(a: &Picture, b: &Picture, at: &Place) -> f64 {
    let near = |p: [u8; 3], q: [u8; 3]| p.iter().zip(q).all(|(&m, n)| (i32::from(m) - i32::from(n)).abs() <= NEAR);
    let one_way = |a: &Picture, b: &Picture| {
        let mut lost = 0u32;
        for y in at.y..at.y + at.h {
            for x in at.x..at.x + at.w {
                let p = a.px[(y * a.w + x) as usize];
                let found = (y.saturating_sub(1)..=(y + 1).min(b.h - 1)).any(|v| (x.saturating_sub(1)..=(x + 1).min(b.w - 1)).any(|u| near(p, b.px[(v * b.w + u) as usize])));
                lost += u32::from(!found);
            }
        }
        f64::from(lost) / f64::from(at.w * at.h)
    };
    one_way(a, b).max(one_way(b, a))
}

/// `page` as the web view paints it.
fn in_the_web_view(helper: &Path, port: u16, page: &str, height: u32, out: &Path) -> Result<Picture, String> {
    let emulation = Emulation { dpr: Some(1.0), ..Emulation::default() };
    let mut view = PreviewSession::start(&format!("http://127.0.0.1:{port}{page}"), SHEET, height, &emulation, helper)?;
    view.ready(Duration::from_secs(60))?;
    let drawn = view.render(out, Duration::from_secs(60));
    view.close();
    drawn?;
    Ok(read_png(out))
}

#[test]
fn every_picture_of_an_insight_is_the_same_in_this_systems_web_view() {
    let test = "every_picture_of_an_insight_is_the_same_in_this_systems_web_view";
    let helper = runner::find_helper();
    if !gate(test, Need::WebView, helper.is_some(), "the helper prc-web-preview is not built (cargo build -p cobolt-web-preview)") {
        return;
    }
    let helper = helper.unwrap();

    let golden = Path::new(ROOT).join("crates/cobolt-web-player/parts/insight/tests/golden");
    let cases_text = std::fs::read_to_string(golden.join("cases.json")).unwrap();
    let cases: Value = serde_json::from_str(&cases_text).unwrap();
    let pictures: Vec<_> = cases["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let file = c["file"].as_str().unwrap().to_owned();
            let markup = std::fs::read_to_string(golden.join(&file)).unwrap().trim_end().to_owned();
            (file, markup, c["width"].as_f64().unwrap() as u32, c["height"].as_f64().unwrap() as u32)
        })
        .collect();
    let (places, height) = lay_out(pictures);

    // The same sheet with one column of the column chart a tenth of the chart taller: what a wrong value looks like.
    let column = places.iter().find(|p| p.file == "column.svg").expect("the column chart is a golden case");
    let altered = Place { markup: taller_bar(&column.markup), file: column.file.clone(), ..*column };
    let wrong: Vec<Place> = places.iter().map(|p| if p.file == altered.file { Place { markup: altered.markup.clone(), file: p.file.clone(), ..*p } } else { Place { markup: p.markup.clone(), file: p.file.clone(), ..*p } }).collect();

    let part = Path::new(ROOT).join("assets/web-player/parts/insight");
    let (port, drawn) = serve(vec![
        ("/draws", "text/html", DRAWS.into()),
        ("/insight.js", "text/javascript", std::fs::read(part.join("insight.js")).unwrap()),
        ("/insight_bg.wasm", "application/wasm", std::fs::read(part.join("insight_bg.wasm")).unwrap()),
        ("/insight.json", "application/json", document().into_bytes()),
        ("/cases.json", "application/json", cases_text.into_bytes()),
        ("/sheet", "text/html", sheet(&places).into_bytes()),
        ("/wrong", "text/html", sheet(&wrong).into_bytes()),
    ]);

    // 1. The part draws every case in this engine, and the markup is the golden file.
    let mut view = PreviewSession::start(&format!("http://127.0.0.1:{port}/draws"), 400, 300, &Emulation::default(), &helper).unwrap();
    if let Err(why) = view.ready(Duration::from_secs(60)) {
        gate(test, Need::WebView, false, &format!("no web view: {why}"));
        return;
    }
    let said = drawn.recv_timeout(Duration::from_secs(120)).expect("the part's drawings within two minutes");
    view.close();
    assert_eq!(said["error"], Value::Null, "the part did not draw in {}", said["agent"]);
    println!("engine: {}", said["agent"].as_str().unwrap_or("unnamed"));
    let mut failed = Vec::new();
    for p in &places {
        if said["drawn"][&p.file] != json!(p.markup) {
            failed.push(format!("{}: the markup this engine computed is not its golden file", p.file));
        }
    }
    println!("{} pictures drawn, {} not their golden file", places.len(), failed.len());

    // 2. The sheet, painted by both engines.
    let keep = std::env::var_os("PRC_INSIGHT_PICTURES").map(PathBuf::from);
    let made = tempfile::tempdir().unwrap();
    let folder = keep.as_deref().unwrap_or(made.path());
    std::fs::create_dir_all(folder).unwrap();
    let mut checks = places.len();
    match cdp::find_chrome() {
        None => println!("skipped: Chrome is not installed, so the paint was not compared ({test})"),
        Some(exe) => {
            let ours = in_the_web_view(&helper, port, "/sheet", height, &folder.join("web-view.png")).unwrap();
            let bad = in_the_web_view(&helper, port, "/wrong", height, &folder.join("web-view-wrong.png")).unwrap();
            let chrome = cdp::Chrome::launch(&exe).unwrap();
            let mut page = chrome.new_page().unwrap();
            page.resize(SHEET, height).unwrap();
            page.navigate(&format!("http://127.0.0.1:{port}/sheet")).unwrap();
            page.wait_for("document.readyState === 'complete'", 30).unwrap();
            let (w, h, px) = page.capture(0.0, 0.0, f64::from(SHEET), f64::from(height)).unwrap();
            let theirs = Picture { w, h, px };
            write_png(&folder.join("chrome.png"), &theirs);
            assert_eq!((ours.w, ours.h, w, h), (SHEET, height, SHEET, height), "both engines paint the whole sheet, a pixel for a pixel");
            for p in &places {
                let share = differing(&ours, &theirs, p);
                println!("{:<20} {:6.3} % differs from Chrome", p.file, share * 100.0);
                if share > LIMIT {
                    failed.push(format!("{}: {:.2} % of it is painted differently from Chrome (at most {:.2} %)", p.file, share * 100.0, LIMIT * 100.0));
                }
            }
            let share = differing(&bad, &theirs, column);
            println!("{:<20} {:6.3} % with one column taller", column.file, share * 100.0);
            if share <= LIMIT {
                failed.push(format!("a column chart with one column taller passes ({:.2} %): the comparison sees nothing", share * 100.0));
            }
            checks += places.len() + 1;
        }
    }
    println!("{}", summary(checks - failed.len().min(checks), failed.len()));
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `column.svg` with its first column 30 units taller: its top segment, the last drawn, since the others are covered by
/// the segment above them.
fn taller_bar(markup: &str) -> String {
    let first = markup.split("<rect data-key=\"").nth(1).and_then(|r| r.split('"').next()).expect("the chart has a bar");
    let mark = markup.rfind(&format!("<rect data-key=\"{first}\"")).unwrap();
    let number = |name: &str| {
        let from = mark + markup[mark..].find(&format!(" {name}=\"")).unwrap_or_else(|| panic!("a bar with {name}")) + name.len() + 3;
        let to = from + markup[from..].find('"').unwrap();
        (from, to, markup[from..to].parse::<f64>().unwrap())
    };
    let (mut y, mut h) = (number("y"), number("height"));
    (y.2, h.2) = (y.2 - 30.0, h.2 + 30.0);
    let mut parts = [y, h];
    parts.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut out = markup.to_owned();
    for (from, to, value) in parts {
        out.replace_range(from..to, &value.to_string());
    }
    out
}
