// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **`insight_render`** (spec 117 §3.4, T37): a picture of an insight page as the real player draws it,
//! for a coding agent to look at its work.
//!
//! The page pictured is the insight's **bundle** (T25): for the draft, the bundle Publish would make
//! (with the same scans, numbered 0 and written nowhere); for a version, its own bundle, verified
//! against its hashes first (A8). It is served on loopback for the one call, under a random path, and
//! opened in the headless web view helper (`prc-web-preview`) at the form factor's width, as
//! `render_form` draws a web form.
//!
//! The bundle reaches its data through the application that shows it (`globalThis.prInsightHost`);
//! here that is a small script the server adds before the page's own, which:
//! - asks each visual's data through the server's `call` route, which hands the frame to the host's
//!   [`DataCaller`] (the IDE's development Backend, the one the Studio's canvas reads) as the identity
//!   asked for: the developer's claims (every row each policy allows), or the `as` claims;
//! - tells the page motion is reduced, so a picture is each visual's last frame, not a frame of its
//!   animation;
//! - opens the page asked for, then marks the page ready (`data-name="insight-ready"`) once no visual
//!   is waiting for data. The helper waits for that mark, then takes the picture.
//!
//! Without a data caller the page is still laid out: each visual says why it has no data, and the
//! answer says so too.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cobolt_insight::model::FormFactor;
use cobolt_web_bundle::BundleFile;
use serde_json::{json, Value};

use crate::insight_studio::{DataCall, DataCaller};

/// The size of the window each form factor is pictured in, in CSS pixels: a common screen of each, inside
/// [`FormFactor::for_width`]'s bands. A page taller than the window is pictured whole (see [`window_for`]).
pub fn viewport(ff: FormFactor) -> (u32, u32) {
    match ff {
        FormFactor::Desktop => (1440, 900),
        FormFactor::Tablet => (834, 1112),
        FormFactor::Phone => (390, 844),
    }
}

/// The window a page of `rows` grid rows is pictured whole in: the bundle's stylesheet gives each row 64 px with
/// 12 px between rows, 4 px of padding round the grid and 12 px round the page, and the page tabs 44 px when there
/// is more than one page.
pub fn window_for(ff: FormFactor, rows: u32, tabs: bool) -> (u32, u32) {
    let (w, h) = viewport(ff);
    let grid = if rows == 0 { 0 } else { rows * 64 + (rows - 1) * 12 + 8 };
    let needed = 24 + if tabs { 44 } else { 0 } + grid + 16;
    (w, h.max(needed))
}

/// What the page is to show.
#[derive(Debug, Clone)]
pub struct RenderPage {
    /// The bundle's files.
    pub files: Vec<BundleFile>,
    /// `"draft"`, or a version's number: what the page asks its data for.
    pub version: String,
    /// The insight: the only one whose frames the `call` route passes on.
    pub insight: String,
    /// The page to open (its id).
    pub page: String,
    /// The identity the data is read as.
    pub claims: BTreeMap<String, String>,
    /// Said for each visual when there is no data caller.
    pub no_data: String,
}

/// A bundle served for one picture. Dropping it stops the server.
pub struct Served {
    port: u16,
    prefix: String,
    stop: Arc<AtomicBool>,
}

impl Served {
    /// The page's address: `http://127.0.0.1:<port>/<random>/index.html`.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/{}/index.html", self.port, self.prefix)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so it sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

struct State {
    prefix: String,
    files: Vec<BundleFile>,
    insight: String,
    claims: BTreeMap<String, String>,
    caller: Option<DataCaller>,
    no_data: String,
    stop: Arc<AtomicBool>,
}

/// The script added before the page's own, for `page`. It holds no secret: the route it calls is under the
/// server's random path, and the claims stay on the server.
pub fn host_script(page: &str) -> String {
    format!(
        r#"// insight_render (spec 117 T37): the application that shows this insight, for one picture.
(function () {{
  var wanted = {page};
  var pending = 0, started = false, marked = false;
  var media = window.matchMedia.bind(window);
  window.matchMedia = function (q) {{
    if (String(q).indexOf('prefers-reduced-motion') >= 0) {{
      return {{ matches: true, media: q, addEventListener: function () {{}}, removeEventListener: function () {{}}, addListener: function () {{}}, removeListener: function () {{}} }};
    }}
    return media(q);
  }};
  var wire = new MessageChannel();
  wire.port1.onmessage = function () {{ check(true); }};
  function later() {{ wire.port2.postMessage(0); }}
  globalThis.prInsightHost = {{
    call: function (frame) {{
      pending++; started = true;
      var p = fetch('call', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ frame: frame }}) }})
        .then(function (r) {{ return r.text().then(function (t) {{
          var v; try {{ v = JSON.parse(t); }} catch (e) {{ throw new Error(t); }}
          if (!r.ok) throw new Error(v.error || t);
          return v.returning;
        }}); }});
      p.then(done, done);
      return p;
    }}
  }};
  function done() {{ pending--; later(); }}
  function current() {{
    var on = document.querySelector('.pr-insight-tabs button[aria-current="page"]');
    return on ? on.dataset.page : null;
  }}
  function check(settled) {{
    if (marked) return;
    var tabs = document.querySelectorAll('.pr-insight-tabs button');
    if (tabs.length && current() !== wanted) {{
      var b = document.querySelector('.pr-insight-tabs button[data-page="' + CSS.escape(wanted) + '"]');
      if (b) {{ b.click(); return; }}
    }}
    var page = document.querySelector('.pr-insight-page');
    var notice = document.querySelector('.pr-insight-notice');
    var stopped = notice && !notice.hidden;
    if (!stopped && (!page || pending > 0 || document.querySelector('.pr-insight-busy'))) return;
    if (!settled) {{ later(); return; }}
    marked = true;
    var mark = document.createElement('i');
    mark.hidden = true;
    mark.setAttribute('data-name', 'insight-ready');
    document.body.appendChild(mark);
  }}
  new MutationObserver(function () {{ check(false); }}).observe(document.documentElement, {{ subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'aria-current', 'hidden'] }});
}})();
"#,
        page = Value::String(page.to_string())
    )
}

/// The page's `index.html` with the host script before its own; `manifest.json` with the version the page asks
/// its data for (a draft's bundle is numbered 0).
fn adapted(files: &[BundleFile], version: &str) -> Result<Vec<BundleFile>, String> {
    let mut out = Vec::with_capacity(files.len() + 1);
    for f in files {
        let bytes = match f.path.as_str() {
            "index.html" => {
                let text = String::from_utf8_lossy(&f.bytes);
                let at = text.find("<script").ok_or("the bundle's index.html has no script")?;
                format!("{}<script src=\"render-host.js\"></script>\n{}", &text[..at], &text[at..]).into_bytes()
            }
            "manifest.json" => {
                let mut v: Value = serde_json::from_slice(&f.bytes).map_err(|e| format!("manifest.json: {e}"))?;
                v["version"] = if version == "draft" { json!("draft") } else { json!(version.parse::<u32>().unwrap_or(0)) };
                v.to_string().into_bytes()
            }
            _ => f.bytes.clone(),
        };
        out.push(BundleFile { path: f.path.clone(), bytes });
    }
    Ok(out)
}

fn random_hex() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| format!("no randomness: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Serve `page` on loopback until the answer is dropped.
pub fn serve(page: RenderPage, caller: Option<DataCaller>) -> Result<Served, String> {
    let mut files = adapted(&page.files, &page.version)?;
    files.push(BundleFile { path: "render-host.js".into(), bytes: host_script(&page.page).into_bytes() });
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).map_err(|e| format!("cannot listen on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let prefix = random_hex()?;
    let state = Arc::new(State {
        prefix: prefix.clone(),
        files,
        insight: page.insight,
        claims: page.claims,
        caller,
        no_data: page.no_data,
        stop: stop.clone(),
    });
    std::thread::Builder::new()
        .name("insight-render".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if state.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let state = state.clone();
                let _ = std::thread::Builder::new().name("insight-render-request".into()).spawn(move || {
                    let _ = handle(stream, &state);
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Served { port, prefix, stop })
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Service Unavailable",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

const MAX_BODY: usize = 1 << 20;

fn handle(mut stream: TcpStream, state: &State) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next().map(str::to_owned), parts.next().map(str::to_owned)) else {
        return Ok(());
    };
    let mut length = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 {
            return Ok(());
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let path = target.split(['?', '#']).next().unwrap_or("");
    let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix(state.prefix.as_str())).and_then(|p| p.strip_prefix('/')) else {
        return respond(&mut stream, 404, "text/plain", b"not here");
    };
    if method == "POST" && rest == "call" {
        if length > MAX_BODY {
            return respond(&mut stream, 400, "application/json", br#"{"error":"the call is too large"}"#);
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body)?;
        let (status, answer) = match call(state, &body) {
            Ok(returning) => (200, json!({ "returning": returning })),
            Err((status, e)) => (status, json!({ "error": e })),
        };
        return respond(&mut stream, status, "application/json", answer.to_string().as_bytes());
    }
    if method != "GET" {
        return respond(&mut stream, 404, "text/plain", b"not here");
    }
    match state.files.iter().find(|f| f.path == rest) {
        Some(f) => respond(&mut stream, 200, content_type(&f.path), &f.bytes),
        None => respond(&mut stream, 404, "text/plain", b"not here"),
    }
}

/// The `call` route: a frame of `INSIGHT-SERVICE` for this insight, read as the identity asked for.
fn call(state: &State, body: &[u8]) -> Result<String, (u16, String)> {
    let v: Value = serde_json::from_slice(body).map_err(|e| (400, format!("the body is not JSON: {e}")))?;
    let frame = v["frame"].as_str().ok_or((400, "\"frame\": the part's call frame, as text".to_string()))?;
    let parsed: Value = serde_json::from_str(frame).map_err(|e| (400, format!("the frame is not JSON: {e}")))?;
    if parsed["program"].as_str() != Some(cobolt_insight::player::SERVICE) {
        return Err((400, format!("only {} is called", cobolt_insight::player::SERVICE)));
    }
    if parsed["args"][0]["json"]["IQ-INSIGHT"].as_str().map(str::trim) != Some(state.insight.as_str()) {
        return Err((400, format!("the frame asks for another insight than {}", state.insight)));
    }
    let caller = state.caller.as_ref().ok_or_else(|| (503, state.no_data.clone()))?;
    caller(&DataCall { frame: frame.to_string(), claims: state.claims.clone() }).map_err(|e| (503, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_page_is_pictured_whole() {
        assert_eq!(window_for(FormFactor::Desktop, 3, false), (1440, 900), "a short page in the screen's window");
        let (_, h) = window_for(FormFactor::Phone, 20, true);
        assert_eq!(h, 24 + 44 + 20 * 64 + 19 * 12 + 8 + 16);
        for ff in [FormFactor::Desktop, FormFactor::Tablet, FormFactor::Phone] {
            assert_eq!(FormFactor::for_width(viewport(ff).0), ff, "{ff:?}'s window is laid out as {ff:?}");
        }
    }

    #[test]
    fn the_page_gets_the_host_before_its_own_script() {
        let files = vec![
            BundleFile { path: "index.html".into(), bytes: b"<head><link><script type=\"module\" src=\"index.js\"></script></head>".to_vec() },
            BundleFile { path: "manifest.json".into(), bytes: br#"{"version":0,"files":{}}"#.to_vec() },
        ];
        let out = adapted(&files, "draft").unwrap();
        let html = String::from_utf8(out[0].bytes.clone()).unwrap();
        assert!(html.find("render-host.js").unwrap() < html.find("index.js").unwrap(), "{html}");
        let manifest: Value = serde_json::from_slice(&out[1].bytes).unwrap();
        assert_eq!(manifest["version"], "draft");
        assert_eq!(serde_json::from_slice::<Value>(&adapted(&files, "3").unwrap()[1].bytes).unwrap()["version"], 3);
        assert!(host_script("p\"x").contains(r#"var wanted = "p\"x";"#), "the page id is a JSON string");
    }

    #[test]
    fn the_call_route_passes_on_only_this_insights_frames() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s = seen.clone();
        let caller: DataCaller = Arc::new(move |c: &DataCall| {
            s.lock().unwrap().push(c.claims.clone());
            Ok("{\"rows\":[]}".to_string())
        });
        let mut claims = BTreeMap::new();
        claims.insert("regions".to_string(), "North".to_string());
        let state = State {
            prefix: "p".into(),
            files: Vec::new(),
            insight: "sales".into(),
            claims,
            caller: Some(caller),
            no_data: "none".into(),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let frame = |id: &str, program: &str| json!({ "frame": json!({ "program": program, "args": [{ "json": { "IQ-INSIGHT": id } }] }).to_string() }).to_string();
        assert_eq!(call(&state, frame("sales", cobolt_insight::player::SERVICE).as_bytes()).unwrap(), "{\"rows\":[]}");
        assert_eq!(seen.lock().unwrap()[0]["regions"], "North", "read as the identity asked for");
        assert_eq!(call(&state, frame("costs", cobolt_insight::player::SERVICE).as_bytes()).unwrap_err().0, 400, "another insight");
        assert_eq!(call(&state, frame("sales", "PAYROLL").as_bytes()).unwrap_err().0, 400, "another program");
        let none = State { caller: None, ..state };
        assert_eq!(call(&none, frame("sales", cobolt_insight::player::SERVICE).as_bytes()).unwrap_err(), (503, "none".to_string()));
    }
}
