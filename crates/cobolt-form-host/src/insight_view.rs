// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A Viewer showing an insight on the desktop (spec 117 T40; D2, D3, A20).
//!
//! The insight's page runs in a child web view placed on the Viewer's content rectangle, the
//! technique Spike A (T1) measured. What this module holds:
//!
//! - **The bundle, verified and in memory** ([`cobolt_insight::bundle::read`]): the version folder
//!   against its `SHA256SUMS`, each file of `bundle/` read once and checked again, and the
//!   bundle's own manifest. The web view is served those bytes through a private scheme, never the
//!   folder, so a file changed after the check is never run. Nothing else is served.
//! - **The page's one way out** ([`checked_frame`]): the page asks for data through
//!   `prInsightHost.call(frame)`, which this host injects. A frame must be a call to
//!   `INSIGHT-SERVICE` with one `INSIGHT-QUERY` of contract 3 for the insight and version shown;
//!   anything else is refused without a call. The call goes to the application's Backend through
//!   the same client a form's `CALL … WITH WEBSOCKET LINKAGE` uses, so the page holds no address,
//!   no token and no statement (operator rule 2026-12-11). Navigation away from the bundle and new
//!   windows are refused.
//! - **The form's side** ([`PageNote`]): the page reports its page and selection; the host sets
//!   `Page` and `InsightSelection` and raises `onInsightPageChanged` and
//!   `onInsightSelectionChanged`. The form's filters (`InsightFilters`, slicers) reach the page as
//!   the same values a slicer sends.
//! - **Popups** ([`covered`], [`areas_above`]): a native web view always covers egui (T1 (a)), so
//!   it is hidden while any area egui drew above the Viewer's layer overlaps its rectangle, and
//!   shown again when none does (operator, 2026-12-09). The host keeps the rectangle it set; wry's `bounds()`
//!   is never read back (T1 (d)).
//!
//! The parts that need no web view (the bundle check, the frame check, the notes, the overlap rule)
//! are always built and tested; the web view itself is built only with the `insight-view` feature
//! on macOS and Windows (`cfg(insight_web_view)`, set by `build.rs`), which a built application
//! links only when one of its forms shows an insight. On Linux the Viewer keeps the page's summary.

use std::collections::BTreeMap;

use serde_json::Value;

pub use cobolt_forms::viewer_insight::PageView;
// The page's host rules, shared with the browser's player (T61): what a frame may ask, what a note
// does to the form, the view the page is told.
pub use cobolt_forms::viewer_insight::{checked_frame, effects_of, page_ids, page_note, view_json, CheckedCall, Effect, PageNote, ShownVersion as Shown, CALLS_AT_ONCE};

/// The scheme the bundle is served under: `prinsight://bundle/<file>` (on Windows wry maps it to
/// `http://prinsight.bundle/<file>`).
pub const SCHEME: &str = "prinsight";

/// The page's address.
pub fn page_url() -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.bundle/index.html")
    } else {
        format!("{SCHEME}://bundle/index.html")
    }
}

/// Whether `url` is one of the bundle's own addresses (the only ones the web view may load).
pub fn is_bundle_url(url: &str) -> bool {
    url.starts_with(&format!("{SCHEME}://bundle/")) || url.starts_with(&format!("http://{SCHEME}.bundle/"))
}

/// The bundle's file an address names, if it names one: the path, without query or fragment.
pub fn bundle_path(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(&format!("{SCHEME}://bundle/")).or_else(|| url.strip_prefix(&format!("http://{SCHEME}.bundle/")))?;
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..end];
    (!path.is_empty() && !path.contains("..")).then_some(path)
}

/// What the scheme answers for `path`: the file's bytes and type, or 404.
pub fn serve<'a>(files: &'a BTreeMap<String, Vec<u8>>, path: &str) -> (u16, &'static str, &'a [u8]) {
    match files.get(path) {
        Some(bytes) => (200, mime(path), bytes.as_slice()),
        None => (404, "text/plain", b"not in the bundle"),
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// The script injected before the page's own: `prInsightHost`, whose `call` posts the frame to this
/// host and resolves with the `RETURNING` group's JSON text, and whose `note` tells the form. `print` opens the page as a
/// PDF, `save` asks where to write the files of an export, and `language` is how the application writes numbers and dates,
/// as in the PDF.
pub fn host_script(language: &str) -> String {
    r#"(() => {
  const pending = new Map();
  let next = 1;
  const post = (o) => window.ipc.postMessage(JSON.stringify(o));
  // The form does not hear the pointer over this page: near the top it is told, for a fullscreen Viewer's toolbar.
  let near = false;
  addEventListener('mousemove', (e) => {
    const now = e.clientY < 96;
    if (now || near) post({ pointer: [e.clientX, e.clientY, innerHeight] });
    near = now;
  }, { capture: true, passive: true });
  // It may leave through the top in one move.
  document.documentElement.addEventListener('mouseleave', (e) => {
    if (e.clientY < 96) post({ pointer: [e.clientX, Math.max(e.clientY, 0), innerHeight] });
  }, { passive: true });
  Object.defineProperty(globalThis, '__prInsightAnswer', {
    value: (id, ok, text) => {
      const p = pending.get(id);
      if (!p) return;
      pending.delete(id);
      ok ? p.resolve(text) : p.reject(new Error(text));
    },
  });
  Object.defineProperty(globalThis, 'prInsightHost', {
    value: Object.freeze({
      call(frame) {
        const id = next++;
        return new Promise((resolve, reject) => {
          pending.set(id, { resolve, reject });
          post({ call: id, frame: String(frame) });
        });
      },
      note(o) {
        post(Object.assign({}, o));
      },
      print() {
        post({ print: true });
      },
      save(files) {
        post({ save: files });
      },
      language: LANGUAGE,
    }),
  });
})();"#
        .replace("LANGUAGE", &Value::String(language.to_string()).to_string())
}

/// What the page asks of this host beside its data: its Print button, or its Export button with the files to save
/// ([`cobolt_forms::viewer_insight::saved_files`]). `None` for anything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    Print,
    Save(Vec<(String, String)>),
}

pub fn wish(body: &Value) -> Option<Wish> {
    if body.get("print").and_then(Value::as_bool) == Some(true) {
        return Some(Wish::Print);
    }
    let files = cobolt_forms::viewer_insight::saved_files(&body.get("save")?.to_string());
    (!files.is_empty()).then_some(Wish::Save(files))
}

/// Where the page says the pointer is, in its own points, and the height the page had then; `None` for anything else.
pub fn pointer(body: &Value) -> Option<[f64; 3]> {
    let at = body.get("pointer")?.as_array()?;
    match at.as_slice() {
        [x, y, height] => Some([x.as_f64()?, y.as_f64()?, height.as_f64()?]),
        _ => None,
    }
}

/// Where in the window (egui points) the page at `bounds` (left, top, width and height) says the pointer is. Counted
/// from the foot of the page: a toolbar that comes or goes moves the top, and what the page said just before would be
/// read a toolbar's height wrong.
pub fn pointer_in_window(bounds: [f64; 4], [x, y, height]: [f64; 3], zoom: f32) -> egui::Pos2 {
    let [left, top, _, tall] = bounds;
    egui::pos2((left + x) as f32 / zoom, (top + tall - height + y) as f32 / zoom)
}

/// The dialog that asks where `files` go: a name for one, a folder for several.
pub fn save_dialog(files: &[(String, String)]) -> crate::file_dialog::DialogSpec {
    use crate::file_dialog::DialogSpec;
    match files {
        [(name, _)] => {
            let extension = name.rsplit('.').next().unwrap_or_default();
            DialogSpec::save().filter(&extension.to_uppercase(), &[extension]).file_name(name)
        }
        _ => DialogSpec::folder(),
    }
}

/// Writes `files` where the dialog of [`save_dialog`] said: the one at `to`, or each in the folder `to` under its own
/// name, or `name (2).csv` when that is taken, as a browser's downloads are.
pub fn write_files(files: &[(String, String)], to: &std::path::Path) -> Result<(), String> {
    let write = |path: &std::path::Path, text: &str| cobolt_insight::export::save(path, &[(None, text.as_bytes().to_vec())]).map(|_| ());
    if let [(_, text)] = files {
        return write(to, text);
    }
    for (name, text) in files {
        let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
        let free = std::iter::once(to.join(name)).chain((2..).map(|n| to.join(format!("{stem} ({n}).{extension}")))).find(|p| !p.exists());
        write(&free.unwrap_or_else(|| to.join(name)), text)?;
    }
    Ok(())
}

/// The script that answers call `id`.
pub fn answer_script(id: u64, result: &Result<String, String>) -> String {
    let (ok, text) = match result {
        Ok(t) => (true, t.as_str()),
        Err(e) => (false, e.as_str()),
    };
    format!("__prInsightAnswer({id}, {ok}, {})", Value::String(text.to_string()))
}

/// The script that sets the page's slicers to the form's filters (`InsightFilters`, the slicers
/// JSON), when the page offers `prInsightSetSlicers`.
pub fn slicers_script(filters: &str) -> String {
    format!("globalThis.prInsightSetSlicers && globalThis.prInsightSetSlicers({})", Value::String(filters.to_string()))
}

/// The script that has the page ask `question` in words, when the page offers `prInsightAsk`.
pub fn ask_script(question: &str) -> String {
    format!("globalThis.prInsightAsk && globalThis.prInsightAsk({})", Value::String(question.to_string()))
}

/// The script that tells a running page a new view.
pub fn view_script(view: &PageView) -> String {
    format!("globalThis.prInsightSetView && globalThis.prInsightSetView({})", Value::String(view_json(view)))
}

/// The page the page starts on, set before its script runs: the form's `Page` when the web view is opened again (a
/// new version, the same reader), so the reader stays where they were rather than being sent back to the first.
pub fn start_page_script(id: &str) -> String {
    format!("globalThis.prInsightStartPage = {};", Value::String(id.to_string()))
}

/// The view the page starts with, set before its script runs so its first layout is already right.
pub fn view_init_script(view: &PageView) -> String {
    format!("globalThis.prInsightView = {};", view_json(view))
}

// ── popups (T1 (a)) ───────────────────────────────────────────────────────────────────────────────

/// Whether a web view at `view` must be hidden: an area drawn above it overlaps it by more than a
/// hairline.
pub fn covered(view: egui::Rect, above: &[egui::Rect]) -> bool {
    view.is_positive() && above.iter().any(|r| r.is_positive() && r.intersect(view).area() > 1.0)
}

/// The rectangles of the areas egui drew above `layer` in the last frame: every visible area of a
/// higher order (popups, menus, tooltips, modals). A form's other windows are viewports of their
/// own, each with its own native window, so a window of the same order never covers this one.
/// `own` is an area that is not counted: the one the Viewer itself is drawn in when it is fullscreen.
pub fn areas_above(ctx: &egui::Context, layer: egui::LayerId, own: egui::Id) -> Vec<egui::Rect> {
    ctx.memory(|m| {
        let mut above: Vec<egui::LayerId> = m.areas().visible_layer_ids().into_iter().filter(|l| l.order > layer.order && l.id != own).collect();
        above.sort_by_key(|l| (l.order, l.id.value()));
        above.into_iter().filter_map(|l| m.area_rect(l.id)).collect()
    })
}


// ── the per-frame driver ──────────────────────────────────────────────────────────────────────────

/// A Viewer of a form in this window that shows a loaded insight, as the host found it this frame.
#[derive(Debug, Clone)]
pub struct ViewerFound {
    /// The form that owns it: `None` for the root form, the occupant's key for a ContentPane form.
    pub owner: Option<String>,
    pub ctrl_id: String,
    /// The `insight:` source loaded (`_LoadedSource`).
    pub source: String,
    /// `InsightVersion`.
    pub version: u32,
    /// `InsightFilters`.
    pub filters: String,
    /// The question `InsightAsk` put, until the page says how it ended.
    pub ask: String,
    /// `Page`, from 1.
    pub page: u32,
    /// The insight's page ids, in order (`_InsightPages`).
    pub pages: Vec<String>,
    /// Where view 1's content was painted this frame, if it was.
    pub rect: Option<egui::Rect>,
    /// `InsightFormFactor` and `InsightMode`, as the page is told them.
    pub view: PageView,
    /// `InsightIdentity`: the control whose signed-in user the Backend should see, or empty.
    pub identity: String,
    /// The `Connection` of the control `identity` names, when that is an AwsCognito control of the
    /// same form; `None` when it names no such control.
    pub identity_connection: Option<String>,
    /// `InsightBackendConfig`: the name of the Backend its data comes from, or empty for the application's own (M15).
    pub backend: String,
}

/// The Backend a view's data calls go to and the user they are made as (spec 117 T66, M15).
pub use cobolt_runtime::insight_call::{Caller, Identity};

/// Which Backend `f`'s data calls go to, and whom they are made as: the application's own Backend and identity (both
/// settings empty), the Backend `InsightBackendConfig` names, and the user signed in to the AwsCognito control
/// `InsightIdentity` names. An error, for `LastError`, when either names anything else: the insight would otherwise show
/// other data, or data under another user's policies, so nothing runs (divergence 55).
pub fn caller_of(f: &ViewerFound) -> Result<Caller, String> {
    cobolt_runtime::insight_call::caller(&f.backend, &f.identity, f.identity_connection.as_deref())
}

/// The script that shows the page `id`, when the page offers `prInsightShowPage`.
pub fn page_script(id: &str) -> String {
    format!("globalThis.prInsightShowPage && globalThis.prInsightShowPage({})", Value::String(id.to_string()))
}

/// The web views of a window, one per Viewer showing an insight, kept across frames.
#[derive(Default)]
pub struct Views {
    #[cfg(insight_web_view)]
    open: std::collections::HashMap<String, native::Slot>,
    /// Viewers whose insight could not run, by key, so the error is raised once.
    #[cfg(insight_web_view)]
    failed: std::collections::HashSet<String>,
}

impl Views {
    /// How many web views are open.
    pub fn len(&self) -> usize {
        #[cfg(insight_web_view)]
        {
            self.open.len()
        }
        #[cfg(not(insight_web_view))]
        {
            0
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One frame: open, place, hide, pump and close the web views of `found`, and say what the
    /// forms must be told. Where no web view is built nothing opens, and the Viewer keeps painting
    /// the page's summary.
    #[allow(unused_variables)]
    pub fn tick<W>(&mut self, window: &W, ctx: &egui::Context, found: Vec<ViewerFound>) -> Vec<(Option<String>, Effect)>
    where
        W: HostWindow,
    {
        #[cfg(insight_web_view)]
        {
            native::tick(self, window, ctx, found)
        }
        #[cfg(not(insight_web_view))]
        {
            Vec::new()
        }
    }
}

/// The window a web view is a child of.
#[cfg(insight_web_view)]
pub trait HostWindow: wry::raw_window_handle::HasWindowHandle {}
#[cfg(insight_web_view)]
impl<T: wry::raw_window_handle::HasWindowHandle> HostWindow for T {}
/// The window a web view is a child of (no web view in this build).
#[cfg(not(insight_web_view))]
pub trait HostWindow {}
#[cfg(not(insight_web_view))]
impl<T> HostWindow for T {}

/// The key a web view is kept under: its form, its control, its source and version, and its
/// `InsightIdentity` and `InsightBackendConfig`. A change of any of them is a new web view (and a refusal
/// is not repeated for the same key).
pub fn key_of(f: &ViewerFound) -> String {
    format!(
        "{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}",
        f.owner.as_deref().unwrap_or(""),
        f.ctrl_id.to_ascii_uppercase(),
        f.source,
        f.version,
        f.identity.trim().to_ascii_uppercase(),
        f.backend.trim().to_ascii_uppercase()
    )
}

/// The verified bundle of the version `f` shows, and what its page may ask for (A20): the
/// `insight:` reference read, the version's folder resolved against the project (`anchor`), its
/// files read into memory and checked against the version's sums and the bundle's manifest. The
/// error names what is wrong (the file that changed, a missing bundle), for `LastError`.
pub fn bundle_for(f: &ViewerFound, anchor: Option<&std::path::Path>) -> Result<(cobolt_insight::bundle::VerifiedBundle, Shown), String> {
    use cobolt_forms::viewer_insight as vi;
    let reference = match vi::insight_reference(&f.source) {
        Some(Ok(r)) => r,
        Some(Err(e)) => return Err(e.to_string()),
        None => return Err(format!("{} is not an insight source", f.source)),
    };
    let dir = cobolt_forms::assets::resolve_in(anchor, &reference.version_folder(f.version));
    let bundle = cobolt_insight::bundle::read(&dir).map_err(|e| format!("the insight \"{}\" version {} cannot run: {e}", reference.name, f.version))?;
    Ok((bundle, Shown { insight: reference.name.clone(), version: f.version }))
}

/// What a form is told when its Viewer's insight cannot run: `LastError`, then `onError`.
pub fn failure_effects(ctrl_id: &str, why: String) -> Vec<Effect> {
    vec![
        Effect::Write { ctrl_id: ctrl_id.to_string(), prop: "LastError".into(), value: why },
        Effect::Event { ctrl_id: ctrl_id.to_string(), event: "onError".into() },
    ]
}

/// Opens `f`'s web view with `open`, which is given the bundle only once it is verified. When the
/// bundle or the web view fails, nothing is open, the form is told why once, and `failed` keeps the
/// key so the next frames do not tell it again.
pub fn open_checked<V>(
    failed: &mut std::collections::HashSet<String>,
    f: &ViewerFound,
    anchor: Option<&std::path::Path>,
    open: impl FnOnce(cobolt_insight::bundle::VerifiedBundle, Shown, Caller) -> Result<V, String>,
) -> (Option<V>, Vec<(Option<String>, Effect)>) {
    let key = key_of(f);
    if failed.contains(&key) {
        return (None, Vec::new());
    }
    let checked = caller_of(f).and_then(|caller| bundle_for(f, anchor).map(|(bundle, shown)| (bundle, shown, caller)));
    match checked.and_then(|(bundle, shown, caller)| open(bundle, shown, caller)) {
        Ok(view) => (Some(view), Vec::new()),
        Err(why) => {
            failed.insert(key);
            (None, failure_effects(&f.ctrl_id, why).into_iter().map(|e| (f.owner.clone(), e)).collect())
        }
    }
}

// ── the web view (macOS and Windows, feature `insight-view`) ──────────────────────────────────────


/// One data call the page asked for, made off the window's thread: to the Backend and as the user
/// `caller` says (spec 117 T66, M15); a signed-in user's token goes with the call and nowhere else.
pub fn call_backend(call: &CheckedCall, caller: &Caller) -> Result<String, String> {
    cobolt_runtime::insight_call::call(&call.record, caller)
}

#[cfg(insight_web_view)]
pub mod native {
    //! The child web view: built on the form's window, placed on the Viewer's content rectangle
    //! each frame, hidden under egui's popups, and pumped for the page's calls and notes.

    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    use cobolt_insight::bundle::VerifiedBundle;
    use wry::raw_window_handle::HasWindowHandle;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::http::{header, Response};
    use wry::{Rect, WebView, WebViewBuilder};

    use super::{pointer, answer_script, bundle_path, call_backend, checked_frame, host_script, wish, Wish, is_bundle_url, page_note, page_url, serve, slicers_script, start_page_script, view_init_script, view_script, PageNote, PageView, Shown, SCHEME};

    enum Inbound {
        Call { id: u64, frame: String },
        Note(PageNote),
        Wish(Wish),
        /// The pointer, as [`pointer`] reads it.
        Pointer([f64; 3]),
    }

    /// A Viewer's insight page.
    pub struct InsightWebView {
        webview: WebView,
        shown: Shown,
        /// The Backend the page's data calls go to, and whom they are made as.
        caller: super::Caller,
        inbox: Arc<Mutex<Vec<Inbound>>>,
        answers_tx: Sender<(u64, Result<String, String>)>,
        answers: Receiver<(u64, Result<String, String>)>,
        bounds: Option<[f64; 4]>,
        /// The size of the window it was placed in: macOS moves a child view when the window's height changes.
        within: egui::Vec2,
        visible: bool,
        filters: Option<String>,
        /// The question last put to the page.
        ask: String,
        /// The view last told to the page (`InsightFormFactor`, `InsightMode`).
        view: PageView,
        ready: bool,
        /// Whether the page sent anything at all.
        heard: bool,
        asked: cobolt_forms::viewer_insight::AskedWith,
        ctx: egui::Context,
        /// Checked calls not sent yet, and how many are at the Backend: a page asks for all its
        /// visuals at once, and the Backend takes only so many calls at a time on one connection
        /// (`[limits] max_calls_per_connection`, 8 by default), which the form's own CALLs share.
        waiting: std::collections::VecDeque<(u64, super::CheckedCall)>,
        in_flight: usize,
        /// What its reader pressed since the last look: Print, or Export with its files.
        wishes: Vec<Wish>,
        /// Where the page last said the pointer is, since the last look.
        pointer: Option<[f64; 3]>,
    }

    impl InsightWebView {
        /// Build the web view on `window` for `bundle` (already verified), showing `shown`.
        pub fn open(window: &impl HasWindowHandle, bundle: VerifiedBundle, shown: Shown, caller: super::Caller, view: PageView, start: Option<String>, ctx: egui::Context) -> Result<Self, String> {
            let files = Arc::new(bundle.files);
            let inbox: Arc<Mutex<Vec<Inbound>>> = Arc::default();
            let to_inbox = inbox.clone();
            let repaint = ctx.clone();
            let builder = WebViewBuilder::new()
                .with_custom_protocol(SCHEME.to_string(), move |_id, request| {
                    let url = request.uri().to_string();
                    let (status, mime, bytes) = match bundle_path(&url) {
                        Some(path) => serve(&files, path),
                        None => (404, "text/plain", &b"not in the bundle"[..]),
                    };
                    Response::builder()
                        .status(status)
                        .header(header::CONTENT_TYPE, mime)
                        .body(std::borrow::Cow::Owned(bytes.to_vec()))
                        .unwrap_or_else(|_| Response::new(std::borrow::Cow::Borrowed(&b""[..])))
                })
                .with_initialization_script(format!("{}\n{}\n{}", view_init_script(&view), start.as_deref().map(start_page_script).unwrap_or_default(), host_script(&cobolt_runtime::environment::process_locale())))
                .with_url(page_url())
                .with_navigation_handler(|url| is_bundle_url(&url))
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_devtools(false)
                .with_visible(false)
                .with_ipc_handler(move |request| {
                    let Ok(body) = serde_json::from_str::<serde_json::Value>(request.body()) else { return };
                    let item = match (body.get("call").and_then(serde_json::Value::as_u64), body.get("frame").and_then(serde_json::Value::as_str)) {
                        (Some(id), Some(frame)) => Some(Inbound::Call { id, frame: frame.to_string() }),
                        _ => pointer(&body).map(Inbound::Pointer).or_else(|| wish(&body).map(Inbound::Wish)).or_else(|| page_note(&body).map(Inbound::Note)),
                    };
                    if let Some(item) = item {
                        to_inbox.lock().unwrap_or_else(|e| e.into_inner()).push(item);
                        repaint.request_repaint();
                    }
                });
            let webview = builder.build_as_child(window).map_err(|e| format!("the insight's web view could not be made: {e}"))?;
            let (answers_tx, answers) = mpsc::channel();
            Ok(InsightWebView { webview, shown, caller, inbox, answers_tx, answers, bounds: None, within: egui::Vec2::ZERO, visible: false, filters: None, ask: String::new(), view, ready: false, heard: false, asked: Default::default(), ctx, waiting: Default::default(), in_flight: 0, wishes: Vec::new(), pointer: None })
        }

        /// Place the web view on `rect` (egui points; the window's logical points are these times
        /// `zoom`), and show it unless `covered`. The rectangle is the host's: never read back. It is placed again when
        /// the window's size, `within`, changes.
        pub fn place(&mut self, zoom: f32, rect: egui::Rect, within: egui::Vec2, covered: bool) {
            let z = f64::from(zoom);
            let b = [f64::from(rect.min.x) * z, f64::from(rect.min.y) * z, f64::from(rect.width()) * z, f64::from(rect.height()) * z];
            if (self.bounds != Some(b) || self.within != within) && rect.is_positive() {
                let r = Rect { position: LogicalPosition::new(b[0], b[1]).into(), size: LogicalSize::new(b[2], b[3]).into() };
                if self.webview.set_bounds(r).is_ok() {
                    self.bounds = Some(b);
                    self.within = within;
                }
            }
            let show = !covered && rect.is_positive();
            if show != self.visible && self.webview.set_visible(show).is_ok() {
                self.visible = show;
            }
        }

        /// Hide the web view (the Viewer is not painted this frame).
        pub fn hide(&mut self) {
            if self.visible && self.webview.set_visible(false).is_ok() {
                self.visible = false;
            }
        }

        /// The form's filters (`InsightFilters`), sent to the page when they change and once it is ready.
        pub fn set_filters(&mut self, filters: &str) {
            if self.filters.as_deref() != Some(filters) {
                self.filters = Some(filters.to_string());
                if self.ready {
                    let _ = self.webview.evaluate_script(&slicers_script(filters));
                }
            }
        }

        /// The question of `InsightAsk` (empty: none waits), put to the page once, when it is ready.
        pub fn set_ask(&mut self, question: &str) {
            if self.ready && self.ask != question {
                self.ask = question.to_string();
                if !question.is_empty() {
                    let _ = self.webview.evaluate_script(&super::ask_script(question));
                }
            }
        }

        /// The form's `InsightFormFactor` and `InsightMode`, sent to the page when they change (the
        /// page starts with the ones the web view was opened with).
        pub fn set_view(&mut self, view: &PageView) {
            if &self.view != view {
                self.view = view.clone();
                if self.ready {
                    let _ = self.webview.evaluate_script(&view_script(view));
                }
            }
        }

        /// Take what the page asked since the last frame: each call checked, then made off this
        /// thread; each answer that came back handed to the page; the page's notes returned.
        pub fn pump(&mut self) -> Vec<PageNote> {
            let items: Vec<Inbound> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
            let mut notes = Vec::new();
            self.heard |= items.iter().any(|i| !matches!(i, Inbound::Pointer(..)));
            for item in items {
                match item {
                    Inbound::Call { id, frame } => match checked_frame(&frame, &self.shown) {
                        Ok(call) => {
                            notes.extend(self.asked.note(&call));
                            self.waiting.push_back((id, call));
                        }
                        Err(why) => {
                            let _ = self.webview.evaluate_script(&answer_script(id, &Err(why)));
                        }
                    },
                    Inbound::Note(PageNote::Ready) => {
                        self.ready = true;
                        if let Some(f) = self.filters.clone() {
                            let _ = self.webview.evaluate_script(&slicers_script(&f));
                        }
                        // A view changed between the opening and the page being ready.
                        let _ = self.webview.evaluate_script(&view_script(&self.view));
                        notes.push(PageNote::Ready);
                    }
                    Inbound::Note(n) => notes.push(n),
                    Inbound::Wish(w) => self.wishes.push(w),
                    Inbound::Pointer(at) => self.pointer = Some(at),
                }
            }
            while let Ok((id, answer)) = self.answers.try_recv() {
                self.in_flight = self.in_flight.saturating_sub(1);
                let _ = self.webview.evaluate_script(&answer_script(id, &answer));
            }
            while self.in_flight < super::CALLS_AT_ONCE {
                let Some((id, call)) = self.waiting.pop_front() else { break };
                self.in_flight += 1;
                let tx = self.answers_tx.clone();
                let ctx = self.ctx.clone();
                let caller = self.caller.clone();
                std::thread::spawn(move || {
                    let _ = tx.send((id, call_backend(&call, &caller)));
                    ctx.request_repaint();
                });
            }
            notes
        }

        /// Where the page said the pointer is since the last look, in the window's egui points.
        pub fn take_pointer(&mut self, zoom: f32) -> Option<egui::Pos2> {
            Some(super::pointer_in_window(self.bounds?, self.pointer.take()?, zoom))
        }

        /// What its reader pressed since the last look.
        pub fn take_wishes(&mut self) -> Vec<Wish> {
            std::mem::take(&mut self.wishes)
        }

        /// Whether the page has been heard from: ready, a call or a note. A version published before the page said
        /// `ready` (2.1.161) still calls for its visuals, and is not taken for one that never started.
        pub fn heard_from(&self) -> bool {
            self.ready || self.heard
        }

        /// The insight and version this web view shows.
        pub fn shown(&self) -> &Shown {
            &self.shown
        }

        /// Show the page `id`.
        pub fn show_page(&mut self, id: &str) {
            let _ = self.webview.evaluate_script(&super::page_script(id));
        }
    }

    /// An open web view and the page it was last told or reported.
    pub(super) struct Slot {
        view: InsightWebView,
        page: u32,
        seen: bool,
        /// When the page was opened: it has [`cobolt_forms::viewer_insight::HELLO_SECONDS`] to say it is ready.
        opened: std::time::Instant,
        /// The files of an export whose dialog is open.
        saving: Option<Vec<(String, String)>>,
    }

    pub(super) fn tick(views: &mut super::Views, window: &impl HasWindowHandle, ctx: &egui::Context, found: Vec<super::ViewerFound>) -> Vec<(Option<String>, super::Effect)> {
        use super::{areas_above, covered, effects_of, key_of};
        let mut out = Vec::new();
        let mut on_screen = std::collections::BTreeSet::new();
        for slot in views.open.values_mut() {
            slot.seen = false;
        }
        for f in found {
            let key = key_of(&f);
            if !views.open.contains_key(&key) {
                let anchor = cobolt_forms::assets::current_base();
                let (view, told) = super::open_checked(&mut views.failed, &f, anchor.as_deref(), |bundle, shown, caller| {
                    InsightWebView::open(window, bundle, shown, caller, f.view.clone(), f.pages.get(f.page.saturating_sub(1) as usize).cloned(), ctx.clone())
                });
                out.extend(told);
                let Some(view) = view else { continue };
                views.open.insert(key.clone(), Slot { view, page: f.page, seen: false, opened: std::time::Instant::now(), saving: None });
            }
            let Some(slot) = views.open.get_mut(&key) else { continue };
            slot.seen = true;
            match f.rect {
                Some(r) => {
                    let zoom = ctx.zoom_factor();
                    let above = areas_above(ctx, egui::LayerId::background(), cobolt_forms::render::viewer_fullscreen_area(&f.ctrl_id));
                    slot.view.place(zoom, r, ctx.content_rect().size(), covered(r, &above));
                }
                None => slot.view.hide(),
            }
            slot.view.set_filters(&f.filters);
            slot.view.set_view(&f.view);
            slot.view.set_ask(&f.ask);
            // The form moved the page (InsightGoToPage, Page): the web view follows.
            if f.page != slot.page {
                if let Some(id) = f.pages.get(f.page.saturating_sub(1) as usize) {
                    slot.view.show_page(id);
                }
                slot.page = f.page;
            }
            for note in slot.view.pump() {
                if let super::PageNote::Page { number, .. } = &note {
                    slot.page = *number;
                }
                out.extend(effects_of(&note, &f.ctrl_id, &f.pages).into_iter().map(|e| (f.owner.clone(), e)));
            }
            if let Some(at) = slot.view.take_pointer(ctx.zoom_factor()) {
                cobolt_forms::render::viewer_pointer_over_page(ctx, &f.ctrl_id, at);
            }
            let dialog = format!("insightexport:{key}");
            for w in slot.view.take_wishes() {
                match w {
                    Wish::Print => out.push((f.owner.clone(), super::Effect::Write { ctrl_id: f.ctrl_id.clone(), prop: cobolt_runtime::viewer_door::PDF_ASK.into(), value: "1".into() })),
                    // Only where the form allows an export, and one dialog at a time.
                    Wish::Save(files) if !f.view.export.is_empty() && slot.saving.is_none() => {
                        crate::file_dialog::begin(ctx, &dialog, super::save_dialog(&files));
                        slot.saving = Some(files);
                    }
                    Wish::Save(_) => {}
                }
            }
            if slot.saving.is_some() {
                if let Some(answer) = crate::file_dialog::take(&dialog) {
                    let files = slot.saving.take().unwrap_or_default();
                    if let Some(Err(why)) = answer.map(|to| super::write_files(&files, &to)) {
                        out.extend(super::failure_effects(&f.ctrl_id, why).into_iter().map(|e| (f.owner.clone(), e)));
                    }
                }
            }
            // A page that never says it is ready is taken down and the form told, once, as in the browser.
            if !slot.view.heard_from() {
                let limit = std::time::Duration::from_secs(cobolt_forms::viewer_insight::HELLO_SECONDS.into());
                match limit.checked_sub(slot.opened.elapsed()) {
                    Some(left) => ctx.request_repaint_after(left),
                    None => {
                        let why = cobolt_forms::viewer_insight::no_hello(slot.view.shown());
                        out.extend(super::failure_effects(&f.ctrl_id, why).into_iter().map(|e| (f.owner.clone(), e)));
                        views.failed.insert(key.clone());
                        slot.seen = false;
                    }
                }
            }
            if slot.seen && slot.view.visible {
                on_screen.insert(f.ctrl_id.to_ascii_uppercase());
            }
        }
        cobolt_forms::paint::set_insight_pages_on_screen(ctx, on_screen);
        // A Viewer that no longer shows its insight takes its web view with it.
        views.open.retain(|key, s| {
            if !s.seen && s.saving.is_some() {
                crate::file_dialog::forget(&format!("insightexport:{key}"));
            }
            s.seen
        });
        out
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Rect};

    fn shown() -> Shown {
        Shown { insight: "sales".into(), version: 3 }
    }

    fn frame(record: Value) -> String {
        cobolt_insight::player::call_frame(&record)
    }

    fn record(filters: &str) -> Value {
        serde_json::json!({
            "IQ-CONTRACT": 3, "IQ-INSIGHT": "sales", "IQ-VERSION": "3", "IQ-PAGE": "overview", "IQ-VISUAL": "v-donut",
            "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters,
        })
    }

    #[test]
    fn a_popup_that_overlaps_hides_the_web_view_and_one_that_does_not_leaves_it() {
        let view = Rect::from_min_max(pos2(100.0, 100.0), pos2(500.0, 400.0));
        let menu_over = Rect::from_min_max(pos2(450.0, 80.0), pos2(600.0, 200.0));
        let menu_beside = Rect::from_min_max(pos2(520.0, 80.0), pos2(700.0, 200.0));
        let touching = Rect::from_min_max(pos2(500.0, 100.0), pos2(600.0, 200.0));
        assert!(covered(view, &[menu_over]), "overlapping: hidden");
        assert!(!covered(view, &[menu_beside]), "beside: shown");
        assert!(!covered(view, &[touching]), "an edge in common is not an overlap");
        assert!(!covered(view, &[]), "closed: shown again");
        assert!(!covered(Rect::NOTHING, &[menu_over]), "a Viewer with no rectangle has nothing to hide");
    }

    /// BUG-042: in fullscreen a Viewer is drawn in an area above the form. It hid the Viewer's own insight, so the
    /// screen showed an empty page; a menu over it, or another Viewer in fullscreen, still hides it.
    #[test]
    fn a_fullscreen_viewers_own_area_does_not_hide_its_insight() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let content = Rect::from_min_max(pos2(0.0, 34.0), pos2(800.0, 578.0));
        let hidden = |viewer: &str, menu: bool| {
            let mut out = false;
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut frame = ctx.run_ui(input, |ui| {
                    let ctx = ui.ctx().clone();
                    egui::Area::new(cobolt_forms::render::viewer_fullscreen_area("VWR-1")).order(egui::Order::Foreground).fixed_pos(screen.min).show(&ctx, |ui| ui.allocate_rect(screen, egui::Sense::hover()));
                    if menu {
                        egui::Area::new(egui::Id::new("menu")).order(egui::Order::Foreground).fixed_pos(pos2(100.0, 100.0)).show(&ctx, |ui| ui.allocate_exact_size(egui::vec2(120.0, 80.0), egui::Sense::hover()));
                    }
                });
                frame.textures_delta.clear();
                out = covered(content, &areas_above(&ctx, egui::LayerId::background(), cobolt_forms::render::viewer_fullscreen_area(viewer)));
            }
            out
        };
        assert!(!hidden("vwr-1", false), "its own insight is shown");
        assert!(hidden("VWR-2", false), "another Viewer's, under it, is not");
        assert!(hidden("VWR-1", true), "and a menu over it hides it, as in a window");
    }

    #[test]
    fn the_areas_above_a_layer_are_those_of_a_higher_order() {
        let ctx = egui::Context::default();
        let viewer = egui::LayerId::background();
        let mut drawn = None;
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx().clone();
                egui::Area::new(egui::Id::new("menu")).order(egui::Order::Foreground).fixed_pos(pos2(10.0, 10.0)).show(&ctx, |ui| {
                    ui.label("a menu item");
                });
                drawn = Some(areas_above(&ctx, viewer, egui::Id::NULL));
            });
            out.textures_delta.clear();
        }
        let above = drawn.unwrap();
        assert_eq!(above.len(), 1, "{above:?}");
        assert!(above[0].min == pos2(10.0, 10.0), "{above:?}");
        // Nothing is above the topmost layer.
        assert!(areas_above(&ctx, egui::LayerId::new(egui::Order::Debug, egui::Id::new("top")), egui::Id::NULL).is_empty());
    }

    #[test]
    fn the_page_may_ask_for_the_insight_shown_and_nothing_else() {
        let ok = checked_frame(&frame(record("")), &shown()).unwrap();
        assert_eq!(ok.program, "INSIGHT-SERVICE");
        assert!(ok.record.contains("\"IQ-VISUAL\":\"v-donut\""));
        let slicer = r#"{"slicers":[{"field":"region","values":["x' OR '1'='1"]}]}"#;
        assert!(checked_frame(&frame(record(slicer)), &shown()).is_ok(), "a hostile value is a value");

        let refused = |f: String, says: &str| {
            let e = checked_frame(&f, &shown()).unwrap_err();
            assert!(e.contains(says), "{e} (wanted {says})");
        };
        let mut other = record("");
        other["IQ-INSIGHT"] = "payroll".into();
        refused(frame(other), "the insight payroll");
        let mut old = record("");
        old["IQ-VERSION"] = "2".into();
        refused(frame(old), "version 2");
        let mut sql = record("");
        sql["IQ-TEXT"] = "SELECT * FROM ledger".into();
        refused(frame(sql), "a field IQ-TEXT");
        let mut two = record("");
        two["IQ-CONTRACT"] = 2.into();
        refused(frame(two), "not contract 3");
        refused(frame(record(r#"{"statement":"SELECT 1"}"#)), "filters were refused");
        refused(r#"{"program":"PAYROLL","args":[],"returning":true}"#.into(), "INSIGHT-SERVICE only");
        refused(
            serde_json::json!({ "program": "INSIGHT-SERVICE", "args": [{ "mode": "reference", "json": record("") }], "returning": true }).to_string(),
            "by value",
        );
        refused(
            serde_json::json!({ "program": "INSIGHT-SERVICE", "args": [{ "mode": "value", "json": record("") }], "returning": true, "token": "x" }).to_string(),
            "a field token",
        );
        refused("not json".into(), "not JSON");
    }

    /// Spec 117 §11.2 (divergence 55): the form's InsightFormFactor and InsightMode reach the page as
    /// the object its `prInsightSetView` reads, at the opening and on each change.
    #[test]
    fn the_form_factor_and_mode_reach_the_page_as_its_view() {
        let view = PageView::of("Phone", "Kiosk");
        let script = view_script(&view);
        let arg = script.strip_prefix("globalThis.prInsightSetView && globalThis.prInsightSetView(").and_then(|s| s.strip_suffix(')')).expect(&script);
        let text: String = serde_json::from_str(arg).unwrap();
        let told: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(told, serde_json::json!({"formFactor": "phone", "mode": "kiosk", "kioskSeconds": cobolt_forms::viewer_insight::KIOSK_PAGE_SECONDS, "notes": false, "ask": false, "export": [], "params": {}}));
        assert_eq!(start_page_script("p\"2"), r#"globalThis.prInsightStartPage = "p\"2";"#, "a page id is a JSON string");
        let init = view_init_script(&PageView::of("Auto", "ReadOnly"));
        let first: Value = serde_json::from_str(init.strip_prefix("globalThis.prInsightView = ").and_then(|s| s.strip_suffix(';')).unwrap()).unwrap();
        assert_eq!((first["formFactor"].as_str(), first["mode"].as_str()), (Some(""), Some("readonly")), "Auto: the page's own width chooses");
    }

    #[test]
    fn the_pages_notes_become_the_forms_properties_and_events() {
        let pages = page_ids("overview\tOverview\nregions\tBy region\n");
        assert_eq!(pages, ["overview", "regions"]);
        let w = |p: &str, v: &str| Effect::Write { ctrl_id: "VWR-1".into(), prop: p.into(), value: v.into() };
        assert_eq!(effects_of(&PageNote::Page { page: "regions".into(), number: 9 }, "VWR-1", &pages), [w("View1Page", "2"), w("Page", "2")], "the page's own position wins");
        let sel = r#"{"values":["Web"],"visual":"v-donut"}"#;
        assert_eq!(
            effects_of(&PageNote::Selection(sel.into()), "VWR-1", &pages),
            [w("View1InsightSelection", sel), w("InsightSelection", sel), Effect::Event { ctrl_id: "VWR-1".into(), event: "onInsightSelectionChanged".into() }]
        );
        assert!(effects_of(&PageNote::Ready, "VWR-1", &pages).is_empty());
        // A click: what was clicked, then onInsightVisualClick, which reads them.
        let click = PageNote::Click { visual: "v-donut".into(), field: "channel".into(), value: "Web".into() };
        assert_eq!(
            effects_of(&click, "VWR-1", &pages),
            [
                w("ClickedVisual", "v-donut"),
                w("ClickedField", "channel"),
                w("ClickedValue", "Web"),
                Effect::Event { ctrl_id: "VWR-1".into(), event: "onInsightVisualClick".into() },
            ]
        );
        assert_eq!(page_script("regions"), r#"globalThis.prInsightShowPage && globalThis.prInsightShowPage("regions")"#);
        // A new version or source is a new web view; the case of the control's name is not.
        let f = |id: &str, v: u32| ViewerFound { owner: None, ctrl_id: id.into(), source: "insight:sales".into(), version: v, filters: String::new(), ask: String::new(), page: 1, pages: pages.clone(), rect: None, view: PageView::of("", ""), identity: String::new(), identity_connection: None, backend: String::new() };
        assert_eq!(key_of(&f("vwr-1", 3)), key_of(&f("VWR-1", 3)));
        assert_ne!(key_of(&f("VWR-1", 3)), key_of(&f("VWR-1", 4)));
        assert_ne!(key_of(&f("VWR-1", 3)), key_of(&ViewerFound { backend: "HEAD-OFFICE".into(), ..f("VWR-1", 3) }), "another Backend, another web view");
    }

    /// A version published under `root/insights/sales/versions`, holding a bundle this host speaks.
    fn published(root: &std::path::Path, version: u32) -> std::path::PathBuf {
        use cobolt_insight::version::{publish_snapshot, sha256_hex, VersionInfo, VERSION_FORMAT};
        let files: Vec<(&str, &[u8])> = vec![("index.html", b"<!doctype html>"), ("insight.json", b"{}"), ("insight.wasm", b"\0asm")];
        let hashes: serde_json::Map<String, Value> = files.iter().map(|(p, b)| (p.to_string(), Value::String(sha256_hex(b)))).collect();
        let manifest = serde_json::json!({
            "format": 1,
            "document": cobolt_insight::player::PLAYER_FORMAT,
            "contract": cobolt_insight::service::QUERY_CONTRACT,
            "files": hashes,
        });
        let mut all = vec![("insight.cins".to_string(), b"{}".to_vec())];
        all.extend(files.into_iter().map(|(p, b)| (format!("bundle/{p}"), b.to_vec())));
        all.push(("bundle/manifest.json".into(), manifest.to_string().into_bytes()));
        let info = VersionInfo {
            format: VERSION_FORMAT,
            insight: "sales".into(),
            number: version,
            label: format!("v{version}"),
            notes: String::new(),
            author: "test".into(),
            time: "2026-12-12T00:00:00Z".into(),
            draft_hash: "sha256:0".into(),
            player: "1.0.0".into(),
            contract: cobolt_insight::service::QUERY_CONTRACT,
        };
        publish_snapshot(&root.join("insights/sales/versions"), &info, &all).unwrap()
    }

    /// T40 Verify (A20): a tampered bundle opens no web view; the form gets `LastError`, naming the
    /// file, and `onError`, once. A verified one reaches the web view, as the insight it is.
    #[test]
    fn a_tampered_bundle_opens_no_web_view_and_the_form_is_told_once() {
        let root = tempfile::tempdir().unwrap();
        let viewer = |version: u32| ViewerFound {
            owner: Some("pane-1".into()),
            ctrl_id: "VWR-1".into(),
            source: "insight:sales".into(),
            version,
            filters: String::new(), ask: String::new(),
            page: 1,
            pages: vec!["p1".into()],
            rect: None,
            view: PageView::of("", ""),
            identity: String::new(),
            identity_connection: None,
            backend: String::new(),
        };

        // Verified: the web view is opened with the bundle, for the insight and version shown.
        published(root.path(), 1);
        let mut failed = std::collections::HashSet::new();
        let (view, told) = open_checked(&mut failed, &viewer(1), Some(root.path()), |b, shown, _| Ok((b.files.len(), shown)));
        assert_eq!(view, Some((4, Shown { insight: "sales".into(), version: 1 })));
        assert!(told.is_empty() && failed.is_empty());

        // Tampered after it was published: no web view, and the form is told which file.
        let dir = published(root.path(), 2);
        cobolt_insight::version::make_writable(&dir);
        std::fs::write(dir.join("bundle/index.html"), b"<script>steal()</script>").unwrap();
        let mut opened = false;
        let (view, told) = open_checked(&mut failed, &viewer(2), Some(root.path()), |_, _, _| {
            opened = true;
            Ok(())
        });
        assert!(view.is_none() && !opened, "a tampered bundle never reaches the web view");
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told.iter().all(|(owner, _)| owner.as_deref() == Some("pane-1")));
        match &told[0].1 {
            Effect::Write { ctrl_id, prop, value } => {
                assert_eq!((ctrl_id.as_str(), prop.as_str()), ("VWR-1", "LastError"));
                assert!(value.contains("the insight \"sales\" version 2 cannot run") && value.contains("bundle/index.html"), "{value}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(told[1].1, Effect::Event { ctrl_id: "VWR-1".into(), event: "onError".into() });

        // The next frames say nothing more, and open nothing.
        let (view, told) = open_checked(&mut failed, &viewer(2), Some(root.path()), |_, _, _| -> Result<(), String> { panic!("opened") });
        assert!(view.is_none() && told.is_empty());

        // A version that was never published: told too, naming no web view.
        let (view, told) = open_checked(&mut failed, &viewer(9), Some(root.path()), |_, _, _| Ok(()));
        assert!(view.is_none());
        assert_eq!(told.last().map(|t| &t.1), Some(&Effect::Event { ctrl_id: "VWR-1".into(), event: "onError".into() }));
        println!("bundle check before the web view: verified opens, tampered and missing refuse once");
    }

    /// Spec 117 T66 (divergence 55): a view whose InsightIdentity names anything but an AwsCognito
    /// control of its form runs nothing and says why once; one that names such a control opens as
    /// that control's user; an empty one is the application's, as before.
    #[test]
    fn a_view_runs_as_the_user_signed_in_to_its_cognito_control_or_not_at_all() {
        let root = tempfile::tempdir().unwrap();
        published(root.path(), 1);
        let viewer = |identity: &str, connection: Option<&str>| ViewerFound {
            owner: None,
            ctrl_id: "VWR-1".into(),
            source: "insight:sales".into(),
            version: 1,
            filters: String::new(), ask: String::new(),
            page: 1,
            pages: vec!["p1".into()],
            rect: None,
            view: PageView::of("", ""),
            identity: identity.into(),
            identity_connection: connection.map(str::to_string),
            backend: String::new(),
        };
        let refused = |told: &[(Option<String>, Effect)], want: &str| {
            match &told[0].1 {
                Effect::Write { prop, value, .. } => assert!(prop == "LastError" && value.contains(want) && value.contains("does not run"), "{value}"),
                other => panic!("{other:?}"),
            }
            assert_eq!(told[1].1, Effect::Event { ctrl_id: "VWR-1".into(), event: "onError".into() });
        };
        let mut failed = std::collections::HashSet::new();
        let (view, told) = open_checked(&mut failed, &viewer("TXT-1", None), Some(root.path()), |_, _, _| -> Result<(), String> { panic!("opened") });
        assert!(view.is_none());
        refused(&told, "TXT-1, which is not an AwsCognito control");
        let (_, again) = open_checked(&mut failed, &viewer("TXT-1", None), Some(root.path()), |_, _, _| -> Result<(), String> { panic!("opened") });
        assert!(again.is_empty(), "told once");
        let (view, told) = open_checked(&mut failed, &viewer(" ", None), Some(root.path()), |_, _, caller| Ok(caller));
        assert!(told.is_empty());
        assert_eq!(view, Some(Caller::default()), "no identity: the application's, as before");

        // A Backend the environment does not name (M15): the web view is never opened, the reason names the variable, and
        // the application's own Backend is not asked in its place.
        let elsewhere = ViewerFound { backend: "Head-Office".into(), ..viewer("", None) };
        let (view, told) = open_checked(&mut failed, &elsewhere, Some(root.path()), |_, _, _| -> Result<(), String> { panic!("opened") });
        assert!(view.is_none());
        refused(&told, "COBOLT_BACKEND_HEAD_OFFICE_URL is not set");

        #[cfg(feature = "aws")]
        {
            cobolt_runtime::aws::connections::publish(vec![cobolt_forms::connections::AwsConnection { id: "c-17".into(), name: "AWS-1".into(), ..Default::default() }]);
            let (view, told) = open_checked(&mut failed, &viewer("COG-9", Some("NOWHERE")), Some(root.path()), |_, _, _| -> Result<(), String> { panic!("opened") });
            assert!(view.is_none());
            refused(&told, "the AWS connection NOWHERE");
            let (view, told) = open_checked(&mut failed, &viewer("cog-1", Some("aws-1")), Some(root.path()), |_, _, caller| Ok(caller));
            assert!(told.is_empty(), "{told:?}");
            let identity = view.and_then(|c| c.identity).expect("opened as the control's user");
            assert_eq!(identity, Identity { control: "COG-1".into(), owner: "c-17/COG-1".into() });
            calls_carry_the_token_read_at_each_call(&identity);
        }
    }

    /// Each data call reads the control's token when it is made: user A, then B after B signed in,
    /// then nothing sent at all once the user signed out.
    #[cfg(feature = "aws")]
    fn calls_carry_the_token_read_at_each_call(identity: &Identity) {
        use cobolt_runtime::aws::secrets;
        use cobolt_wire::call::{CallReply, CallRequest, Transport};
        use cobolt_wire::CallError;
        use std::sync::Mutex;
        static SENT: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
        struct AsUser(String, cobolt_runtime::interpreter::remote::IdentityToken);
        impl Transport for AsUser {
            fn call(&mut self, request: &CallRequest) -> Result<CallReply, CallError> {
                let token = (self.1)().unwrap_or_default();
                SENT.lock().unwrap().push((self.0.clone(), token.clone()));
                assert_eq!(request.program, "INSIGHT-SERVICE");
                Ok(CallReply { returning: Some(format!("{{\"as\":\"{token}\"}}")), ..Default::default() })
            }
        }
        let _ = cobolt_runtime::interpreter::remote::set_identity_transport_factory(|key, token| Some(Box::new(AsUser(key.to_string(), token)) as Box<dyn Transport>));
        let call = CheckedCall { program: "INSIGHT-SERVICE".into(), record: "{}".into() };
        let before = SENT.lock().unwrap().len();
        let caller = Caller { backend: None, identity: Some(identity.clone()) };
        assert_eq!(call_backend(&call, &caller), Err("no one is signed in to COG-1: the insight reads its data as that user".into()));
        secrets::keep(&identity.owner, vec![("AccessToken".into(), "token-of-ana".into()), ("IdToken".into(), "id-of-ana".into())]);
        assert_eq!(call_backend(&call, &caller).as_deref(), Ok("{\"as\":\"token-of-ana\"}"));
        secrets::keep(&identity.owner, vec![("AccessToken".into(), "token-of-bea".into())]);
        assert_eq!(call_backend(&call, &caller).as_deref(), Ok("{\"as\":\"token-of-bea\"}"));
        secrets::forget(&identity.owner);
        assert!(call_backend(&call, &caller).unwrap_err().starts_with("no one is signed in to COG-1"));
        let sent: Vec<(String, String)> = SENT.lock().unwrap()[before..].to_vec();
        assert_eq!(sent, vec![("c-17/COG-1".to_string(), "token-of-ana".to_string()), ("c-17/COG-1".to_string(), "token-of-bea".to_string())], "the access token only, read at each call");
    }

    #[test]
    fn without_a_web_view_nothing_opens_and_the_forms_are_told_nothing() {
        // The parts every build has: a window with no insight shown opens nothing.
        #[allow(unused_mut)] // ticked only where no web view is built: a test has no window
        let mut views = Views::default();
        let ctx = egui::Context::default();
        #[cfg(not(insight_web_view))]
        assert!(views.tick(&(), &ctx, Vec::new()).is_empty());
        let _ = &ctx;
        assert!(views.is_empty());
    }

    #[test]
    fn the_bundle_is_served_by_its_own_paths_only() {
        let mut files = BTreeMap::new();
        files.insert("index.html".to_string(), b"<!doctype html>".to_vec());
        files.insert("insight.wasm".to_string(), b"\0asm".to_vec());
        let url = page_url();
        assert!(is_bundle_url(&url));
        assert_eq!(bundle_path(&url), Some("index.html"));
        assert_eq!(serve(&files, "index.html").0, 200);
        assert_eq!(serve(&files, "insight.wasm").1, "application/wasm");
        assert_eq!(serve(&files, "secret.txt").0, 404);
        assert_eq!(bundle_path(&format!("{SCHEME}://bundle/../SHA256SUMS")), None);
        assert_eq!(bundle_path(&format!("{SCHEME}://bundle/insight.json?x=1#y")), Some("insight.json"));
        assert!(!is_bundle_url("https://example.com/"));
        assert!(!is_bundle_url("file:///etc/passwd"));
    }

    #[test]
    fn the_page_notes_and_the_answers_are_read_and_written_as_json() {
        assert_eq!(page_note(&serde_json::json!({"note": "page", "page": "regions", "number": 2})), Some(PageNote::Page { page: "regions".into(), number: 2 }));
        assert_eq!(page_note(&serde_json::json!({"note": "selection", "selection": null})), Some(PageNote::Selection(String::new())));
        let sel = page_note(&serde_json::json!({"note": "selection", "selection": {"visual": "v-donut", "values": ["Web"]}})).unwrap();
        assert_eq!(sel, PageNote::Selection(r#"{"values":["Web"],"visual":"v-donut"}"#.into()));
        assert_eq!(
            page_note(&serde_json::json!({"note": "click", "visual": "v-line", "field": "month", "value": "Mar"})),
            Some(PageNote::Click { visual: "v-line".into(), field: "month".into(), value: "Mar".into() })
        );
        assert_eq!(page_note(&serde_json::json!({"note": "click", "visual": "v-line", "field": "month"})), None, "no value: no click");
        assert_eq!(page_note(&serde_json::json!({"note": "later"})), None);
        assert_eq!(answer_script(7, &Ok("{\"a\":\"</script>\"}".into())), r#"__prInsightAnswer(7, true, "{\"a\":\"</script>\"}")"#);
        assert_eq!(answer_script(8, &Err("no".into())), r#"__prInsightAnswer(8, false, "no")"#);
        assert_eq!(pointer(&serde_json::json!({ "pointer": [12, 3.5, 600] })), Some([12.0, 3.5, 600.0]));
        // The same place on the screen, said by the page before the toolbar came (600 tall) and after (566).
        for (top, tall) in [(0.0, 600.0), (34.0, 566.0)] {
            assert_eq!(pointer_in_window([10.0, top, 800.0, tall], [12.0, 60.0, 600.0], 1.0), pos2(22.0, 60.0));
            assert_eq!(pointer_in_window([10.0, top, 800.0, tall], [12.0, 26.0, 566.0], 1.0), pos2(22.0, 60.0));
        }
        assert!(pointer(&serde_json::json!({ "pointer": [12, 3.5] })).is_none() && pointer(&serde_json::json!({ "print": true })).is_none());
        let script = host_script("pt-BR");
        assert!(script.contains("prInsightHost") && script.contains("window.ipc.postMessage") && script.contains(r#"language: "pt-BR","#), "{script}");
    }

    /// The page's Print and Export buttons on a desktop form: what they ask, where the files go, and that nothing but
    /// files of data is ever written.
    #[test]
    fn the_pages_buttons_print_and_save_as_they_do_in_a_browser() {
        assert_eq!(wish(&serde_json::json!({"print": true})), Some(Wish::Print));
        assert_eq!(wish(&serde_json::json!({"note": "ready"})), None);
        let file = |n: &str| serde_json::json!({"name": n, "text": "a,b\r\n"});
        let Some(Wish::Save(two)) = wish(&serde_json::json!({"save": [file("sales-board-v1.csv"), file("../evil.csv"), file("run.sh"), file("sales-board-v2.csv")]})) else { panic!() };
        assert_eq!(two.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["sales-board-v1.csv", "sales-board-v2.csv"]);
        assert_eq!(wish(&serde_json::json!({"save": [file("run.sh")]})), None);

        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            write_files(&two, dir.path()).unwrap();
        }
        let mut there: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        there.sort();
        assert_eq!(there, ["sales-board-v1 (2).csv", "sales-board-v1.csv", "sales-board-v2 (2).csv", "sales-board-v2.csv"], "none is written over");
        let one = dir.path().join("mine.csv");
        write_files(&two[..1], &one).unwrap();
        assert_eq!(std::fs::read_to_string(&one).unwrap(), "a,b\r\n");
        assert!(write_files(&two[..1], &dir.path().join("none/mine.csv")).unwrap_err().contains("could not write"));
    }
}
