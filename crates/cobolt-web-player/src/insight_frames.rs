// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The pages of the insights a form's Viewers show** (spec 117 T61; plan §10.6).
//!
//! A Viewer whose verified source is an insight draws an `<iframe sandbox="allow-scripts allow-modals">` on the
//! version's page (`view/viewer.rs`). The page runs with an opaque origin: it cannot reach this
//! document, its storage or its token. It asks its parent for a host (`{t: 'pr-insight-hello'}`), and
//! the player answers only a frame it drew, of a Viewer that shows a verified version, whose
//! origin is `null`. The answer carries one end of a `MessageChannel`; over it:
//!
//! - the page's `call` is the host's to check and send (`Host::insight_call`), and its `answer` comes
//!   back through the same port;
//! - the page's `save` is files of the data it shows, saved as downloads when the form allows an export
//!   (`InsightAllowExport`): a sandboxed frame may not download;
//! - the page's `note` becomes the Viewer's properties and events (`Host::insight_note`);
//! - the form's `InsightFilters`, `Page` and `InsightFormFactor`/`InsightMode` reach the page as
//!   `slicers`, `page` and `view` when they change ([`Inner::insight_sync`]).
//!
//! Every closure is owned here and dropped with its port, its form or the player.

use std::collections::BTreeMap;
use std::rc::Rc;

use js_sys::{Array, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlIFrameElement, MessageChannel, MessageEvent, MessagePort};

use crate::api::{Inbox, Inner};
use cobolt_forms::viewer_insight as vi;

/// The attribute that marks a Viewer's frame, as `<instance>:<control>`.
pub const FRAME_ATTR: &str = "data-pr-insight";

/// What a frame was last told, so that only a change is sent.
#[derive(Default)]
struct Sent {
    filters: String,
    ask: String,
    page: String,
    view: String,
}

/// One page's port, and the listener that hears it.
struct Port {
    port: MessagePort,
    _on: Closure<dyn FnMut(MessageEvent)>,
    sent: Sent,
}

impl Drop for Port {
    fn drop(&mut self) {
        self.port.set_onmessage(None);
        self.port.close();
    }
}

/// The player's listener for hellos, and the open ports by instance and control.
#[derive(Default)]
pub(crate) struct Frames {
    listener: Option<(web_sys::Window, Closure<dyn FnMut(MessageEvent)>)>,
    ports: BTreeMap<(u32, usize), Port>,
    /// The Viewers waiting for the Backend to vouch for a manifest (P13), and who to tell. Dropping one tells its opener
    /// that the Viewer moved on.
    vouching: BTreeMap<(u32, usize), futures::channel::oneshot::Sender<Result<(), String>>>,
    /// The pages shown and not yet heard from: each one's deadline ([`HELLO_MS`]). A hello cancels it.
    hellos_due: BTreeMap<(u32, usize), crate::api::Timeout>,
}

/// How long a shown page has to say hello: the desktop's rule ([`vi::HELLO_SECONDS`]).
pub(crate) const HELLO_MS: u32 = vi::HELLO_SECONDS * 1000;

impl Frames {
    /// Take everything down: the listener off the window, every port closed.
    pub(crate) fn clear(&mut self) {
        if let Some((w, cb)) = self.listener.take() {
            let _ = w.remove_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
        }
        self.ports.clear();
        self.vouching.clear();
        self.hellos_due.clear();
    }
}

fn get_str(v: &JsValue, key: &str) -> Option<String> {
    Reflect::get(v, &key.into()).ok().and_then(|v| v.as_string())
}

fn post(port: &MessagePort, json: serde_json::Value) {
    if let Ok(v) = js_sys::JSON::parse(&json.to_string()) {
        let _ = port.post_message(&v);
    }
}

/// The view the page is told: the Viewer's `Layout`, and `InsightFormFactor` and `InsightMode` of view 1. A browser has
/// no painted view, so `Raw` is the page all the same.
fn view_of(tree: &cobolt_abi_host::tree::FormTree, ctl: usize) -> String {
    // The desktop's rule: `View1…`, with the unprefixed name reaching view 1 while that is still its default.
    let setting = |n: &str| vi::view_setting_with(|p| tree.get(ctl, p), n, 0);
    let (form_factor, mode) = (setting("InsightFormFactor"), setting("InsightMode"));
    let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
    vi::view_json(&vi::PageView::shown(&tree.get(ctl, "Layout"), &form_factor, &mode).unwrap_or_else(|| vi::PageView::of(&form_factor, &mode)).with_notes(&setting("InsightAllowNotes")).with_ask(&setting("InsightAskBar")).with_export(&setting("InsightAllowExport")).with_params(&tree.get(ctl, "_LoadedSource"), vi::params_of_address(&search)))
}

impl Inner {
    /// Listen for the pages' hellos, once (when a first Viewer shows an insight).
    pub(crate) fn insight_listen(self: &Rc<Self>) {
        if self.insight.borrow().listener.is_some() {
            return;
        }
        let Some(w) = web_sys::window() else { return };
        let weak = Rc::downgrade(self);
        let cb = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Some(inner) = weak.upgrade() {
                inner.insight_hello(&e);
            }
        });
        let _ = w.add_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
        self.insight.borrow_mut().listener = Some((w, cb));
    }

    /// A message to this window: a page's hello is answered with its port when it comes from a frame
    /// this player drew, with an opaque origin, for a Viewer showing a verified version. Anything else
    /// is not this module's and is left alone.
    fn insight_hello(self: &Rc<Self>, e: &MessageEvent) {
        if get_str(&e.data(), "t").as_deref() != Some("pr-insight-hello") || e.origin() != "null" {
            return;
        }
        let Some(source) = e.source() else { return };
        let frames = match self.surface.borrow().as_ref() {
            Some(sf) => sf.query_all(&format!("iframe[{FRAME_ATTR}]")),
            None => return,
        };
        let found = frames.into_iter().filter_map(|n| n.dyn_into::<HtmlIFrameElement>().ok()).find_map(|f| {
            let win = f.content_window()?;
            js_sys::Object::is(&win, &source).then(|| (f.get_attribute(FRAME_ATTR), win))
        });
        let Some((Some(mark), win)) = found else { return };
        let Some((inst, ctl)) = mark.split_once(':').and_then(|(i, c)| Some((i.parse::<u32>().ok()?, c.parse::<usize>().ok()?))) else { return };
        let view = {
            let host = self.host.borrow();
            if host.insight_shown(inst, ctl).is_none() {
                return;
            }
            let Some(tree) = host.trees.get(&inst) else { return };
            view_of(tree, ctl)
        };
        let Ok(channel) = MessageChannel::new() else { return };
        let weak = Rc::downgrade(self);
        let on = Closure::<dyn FnMut(MessageEvent)>::new(move |m: MessageEvent| {
            if let Some(inner) = weak.upgrade() {
                inner.insight_port_message(inst, ctl, &m);
            }
        });
        let port = channel.port1();
        port.set_onmessage(Some(on.as_ref().unchecked_ref()));
        let answer = serde_json::json!({ "t": "pr-insight-host", "view": serde_json::from_str::<serde_json::Value>(&view).unwrap_or_default() });
        let Ok(answer) = js_sys::JSON::parse(&answer.to_string()) else { return };
        // An opaque origin can only be addressed as "*"; the window is the frame's own, checked above.
        if win.post_message_with_transfer(&answer, "*", &Array::of1(&channel.port2())).is_err() {
            return;
        }
        // The page starts on its first page with no slicers: what the form holds already is sent next.
        let first = self.host.borrow().insight_pages(inst, ctl).first().cloned().unwrap_or_default();
        {
            let mut frames = self.insight.borrow_mut();
            frames.ports.insert((inst, ctl), Port { port, _on: on, sent: Sent { page: first, view, ..Sent::default() } });
            frames.hellos_due.remove(&(inst, ctl));
        }
        self.push(Inbox::Raw(Box::new(move |inner| inner.insight_sync(inst))));
    }

    /// A message on the port of the Viewer `ctl` of instance `inst`.
    fn insight_port_message(self: &Rc<Self>, inst: u32, ctl: usize, m: &MessageEvent) {
        let d = m.data();
        match get_str(&d, "t").as_deref() {
            Some("call") => {
                let ask = Reflect::get(&d, &"id".into()).ok().and_then(|v| v.as_f64()).filter(|n| *n >= 0.0 && n.fract() == 0.0).map(|n| n as u64);
                let (Some(ask), Some(frame)) = (ask, get_str(&d, "frame")) else { return };
                self.push(Inbox::Raw(Box::new(move |inner| {
                    let sent = inner.host.borrow_mut().insight_call(inst, ctl, ask, &frame);
                    if let Err(why) = sent {
                        inner.insight_reply(inst, ctl, ask, Err(why));
                    }
                })));
            }
            Some("note") => {
                let Some(note) = Reflect::get(&d, &"note".into()).ok().and_then(|n| js_sys::JSON::stringify(&n).ok()).and_then(|s| s.as_string()) else { return };
                let Ok(note) = serde_json::from_str::<serde_json::Value>(&note) else { return };
                // The page moved itself: the form's `Page` follows, and is not sent back to it.
                if note.get("note").and_then(|n| n.as_str()) == Some("page") {
                    if let (Some(p), Some(port)) = (note.get("page").and_then(|p| p.as_str()), self.insight.borrow_mut().ports.get_mut(&(inst, ctl))) {
                        port.sent.page = p.to_owned();
                    }
                }
                self.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_note(inst, ctl, &note))));
            }
            Some("save") => {
                let Some(files) = Reflect::get(&d, &"files".into()).ok().and_then(|f| js_sys::JSON::stringify(&f).ok()).and_then(|s| s.as_string()) else { return };
                let allowed = self.host.borrow().trees.get(&inst).is_some_and(|t| vi::exports(&vi::view_setting_with(|p| t.get(ctl, p), "InsightAllowExport", 0)));
                if allowed {
                    for (name, text) in vi::saved_files(&files) {
                        crate::dom::save_text(&name, &text);
                    }
                }
            }
            _ => {}
        }
    }

    /// Give the page of the Viewer `ctl` the outcome of its call `ask`.
    pub(crate) fn insight_reply(&self, inst: u32, ctl: usize, ask: u64, result: Result<String, String>) {
        let ports = self.insight.borrow();
        let Some(p) = ports.ports.get(&(inst, ctl)) else { return };
        post(
            &p.port,
            match result {
                Ok(returning) => serde_json::json!({ "t": "answer", "id": ask, "ok": true, "returning": returning }),
                Err(error) => serde_json::json!({ "t": "answer", "id": ask, "ok": false, "error": error }),
            },
        );
    }

    /// Tell each page of instance `inst` what changed in its form: `InsightFilters` as slicers, `Page`
    /// as the page's id, and the view.
    pub(crate) fn insight_sync(&self, inst: u32) {
        let host = self.host.borrow();
        let Some(tree) = host.trees.get(&inst) else { return };
        let mut ports = self.insight.borrow_mut();
        for (&(_, ctl), p) in ports.ports.range_mut((inst, 0)..=(inst, usize::MAX)) {
            let filters = tree.get(ctl, "InsightFilters");
            if filters != p.sent.filters {
                post(&p.port, serde_json::json!({ "t": "slicers", "json": filters }));
                p.sent.filters = filters;
            }
            let number: usize = tree.get(ctl, "Page").trim().parse().unwrap_or(1);
            if let Some(page) = host.insight_pages(inst, ctl).get(number.max(1) - 1) {
                if *page != p.sent.page {
                    post(&p.port, serde_json::json!({ "t": "page", "id": page }));
                    p.sent.page = page.clone();
                }
            }
            let view = view_of(tree, ctl);
            if view != p.sent.view {
                post(&p.port, serde_json::json!({ "t": "view", "json": view }));
                p.sent.view = view;
            }
            // After the view, which says whether the page may ask.
            let ask = tree.get(ctl, vi::ASK_PROP);
            if ask != p.sent.ask {
                if !ask.is_empty() {
                    post(&p.port, serde_json::json!({ "t": "ask", "question": ask }));
                }
                p.sent.ask = ask;
            }
        }
    }

    /// The Viewer `ctl` of instance `inst` shows the insight no more: its port goes.
    pub(crate) fn insight_drop(&self, inst: u32, ctl: usize) {
        let mut frames = self.insight.borrow_mut();
        frames.ports.remove(&(inst, ctl));
        frames.vouching.remove(&(inst, ctl));
        frames.hellos_due.remove(&(inst, ctl));
    }

    /// The page of the Viewer `ctl` was just shown: unless it says hello within [`HELLO_MS`], `then` is queued on the
    /// player's inbox (never run inside the timer, whose handle it may drop).
    pub(crate) fn insight_expect_hello(self: &Rc<Self>, inst: u32, ctl: usize, then: impl FnOnce(&Rc<Inner>) + 'static) {
        let weak = Rc::downgrade(self);
        let timer = crate::api::Timeout::new(HELLO_MS, move || {
            if let Some(inner) = weak.upgrade() {
                inner.push(Inbox::Raw(Box::new(then)));
            }
        });
        self.insight.borrow_mut().hellos_due.insert((inst, ctl), timer);
    }

    /// Whether the page of the Viewer `ctl` is still due to say hello, its deadline passed: forgets the deadline.
    pub(crate) fn insight_hello_overdue(&self, inst: u32, ctl: usize) -> bool {
        let mut frames = self.insight.borrow_mut();
        frames.hellos_due.remove(&(inst, ctl)).is_some() && !frames.ports.contains_key(&(inst, ctl))
    }

    /// The instance `inst` closed: its pages' ports go.
    pub(crate) fn insight_drop_instance(&self, inst: u32) {
        let mut frames = self.insight.borrow_mut();
        frames.ports.retain(|(i, _), _| *i != inst);
        frames.vouching.retain(|(i, _), _| *i != inst);
        frames.hellos_due.retain(|(i, _), _| *i != inst);
    }

    /// Ask the Backend to vouch for the manifest of version `version` of `insight`, whose SHA-256 is `sha256`, before
    /// the Viewer `ctl` shows it (P13). The answer comes on the receiver; it is cancelled when the Viewer moves on.
    pub(crate) fn insight_vouch(&self, inst: u32, ctl: usize, insight: String, version: u32, sha256: String) -> futures::channel::oneshot::Receiver<Result<(), String>> {
        let (tx, rx) = futures::channel::oneshot::channel();
        self.insight.borrow_mut().vouching.insert((inst, ctl), tx);
        self.push(Inbox::Raw(Box::new(move |inner| {
            let sent = inner.host.borrow_mut().insight_vouch(inst, ctl, &insight, version, &sha256);
            if let Err(why) = sent {
                if let Some(tx) = inner.insight.borrow_mut().vouching.remove(&(inst, ctl)) {
                    let _ = tx.send(Err(why));
                }
            }
        })));
        rx
    }

    /// A Backend answer for an insight: a page's call goes back to its frame, the manifest's verdict to the Viewer's
    /// opener.
    pub(crate) fn insight_heard(&self, reply: cobolt_abi_host::host::InsightReply) {
        match reply {
            cobolt_abi_host::host::InsightReply::Page(a) => self.insight_reply(a.inst, a.ctl, a.ask, a.result),
            cobolt_abi_host::host::InsightReply::Vouched { inst, ctl, result } => {
                let tx = self.insight.borrow_mut().vouching.remove(&(inst, ctl));
                if let Some(tx) = tx {
                    let _ = tx.send(result);
                }
            }
        }
    }
}
