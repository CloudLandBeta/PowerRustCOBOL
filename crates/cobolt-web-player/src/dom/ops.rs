// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What the program and the user ask of the page itself**: effects (a dialog, a download, a window
//! to open), page-state changes (an open menu, a sorted grid) and the acts the host cannot perform
//! alone (resolve a menu item, show a notice).

use std::rc::Rc;

use js_sys::Reflect;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::h;
use super::{js_num, Shared};
use crate::api::{Inbox, Inner, Timeout};
use crate::host::{Effect, OpenMode};
use crate::view::interact::{self, Act, MenuTarget, UiOp};
use crate::view::shell::{DialogSpec, Route as AppRoute, Toast};
use crate::view::{Empty, ViewCtx};
use cobolt_forms::snackbar::{SnackAnchor, SnackCategory, StackOrder};

/// Saves `text` as a download named `name`: a Blob and an object URL, so the bytes stay in the page and nothing is sent
/// anywhere.
pub(crate) fn save_text(name: &str, text: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(body) = doc.body() else { return };
    let parts = js_sys::Array::new();
    parts.push(&text.into());
    let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else { return };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
    let a = h::el(&doc, "a", &[]);
    h::attr(&a, "href", &url);
    let safe: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\')).collect();
    h::attr(&a, "download", if safe.is_empty() { "download" } else { &safe });
    h::append(&body, &a);
    if let Ok(h) = a.clone().dyn_into::<web_sys::HtmlElement>() {
        h.click();
    }
    a.remove();
    let _ = web_sys::Url::revoke_object_url(&url);
}

impl Shared {
    pub(super) fn on_effect(self: &Rc<Self>, inner: &Rc<Inner>, e: &Effect) {
        match e {
            Effect::RuntimeError(r) => {
                self.set_banner(Some((r.describe(), r.code == cobolt_wasm_abi::codes::err::TRAPPED)));
            }
            Effect::Dialog { id, kind, text, title, buttons, default } => {
                self.show_dialog(DialogSpec { id: *id, kind: *kind, title: title.clone(), text: text.clone(), buttons: buttons.clone(), default: default.clone() });
            }
            Effect::OpenWindow { handle, form, sync, params, opener, same } => self.open_window(inner, handle, *form, *sync, params, *opener, *same),
            Effect::Stopped => self.show_ended(),
            Effect::Title(t) => {
                if inner.cfg.standalone || self.state.try_borrow().map(|s| s.chain.len() <= 1).unwrap_or(true) {
                    self.doc.set_title(t);
                }
            }
            Effect::Download { name, text } => save_text(name, text),
            Effect::Clipboard(text) => {
                if let Some(w) = web_sys::window() {
                    let nav: JsValue = w.navigator().into();
                    if let Ok(cb) = Reflect::get(&nav, &"clipboard".into()) {
                        if cb.is_object() {
                            let _ = Reflect::get(&cb, &"writeText".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()).map(|f| f.call1(&cb, &text.as_str().into()));
                        }
                    }
                }
            }
            Effect::Navigate { url, target } => self.navigate(url, target),
            Effect::FollowLink { inst, ctl, plan } => self.follow(inner, *inst, *ctl, plan),
            Effect::Fullscreen(on) => {
                if *on {
                    let _ = Reflect::get(&self.root, &"requestFullscreen".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()).map(|f| f.call0(&self.root));
                } else {
                    let d: JsValue = self.doc.clone().into();
                    let _ = Reflect::get(&d, &"exitFullscreen".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()).map(|f| f.call0(&d));
                }
            }
            Effect::Notice(n) => self.notice(n),
            // The driver carries these out itself (it owns the connection and the reCAPTCHA script).
            Effect::Display(_)
            | Effect::Log { .. }
            | Effect::Timer { .. }
            | Effect::Opened { .. }
            | Effect::Closed { .. }
            | Effect::SuperSet { .. }
            | Effect::SuperCall { .. }
            | Effect::SuperGet { .. }
            | Effect::SuperCallR { .. }
            | Effect::AuthCall { .. }
            | Effect::AuthCaptcha { .. }
            | Effect::Shell { .. } => {}
        }
    }

    /// A short message for the user, as a notification that belongs to no control.
    pub(crate) fn notice(self: &Rc<Self>, text: &str) {
        let toast = {
            let Ok(mut st) = self.state.try_borrow_mut() else { return };
            let id = st.next_toast;
            st.next_toast += 1;
            Toast {
                id,
                inst: u32::MAX,
                ctl: usize::MAX,
                text: text.to_owned(),
                category: SnackCategory::Info,
                buttons: Vec::new(),
                timeout_ms: 6000,
                pause_on_hover: true,
                shown_at_ms: crate::api::now_ms(),
                corner_radius: None,
                size: None,
                anchor: SnackAnchor::BottomLeft,
                margin: 12.0,
                spacing: 8.0,
                order: StackOrder::Auto,
            }
        };
        let id = toast.id;
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.toasts.push(toast);
            while st.toasts.len() > 5 {
                st.toasts.remove(0);
            }
        }
        self.render_toasts();
        let weak = Rc::downgrade(self);
        let t = Timeout::new(6000, move || {
            if let Some(sh) = weak.upgrade() {
                sh.dismiss_toast(id);
            }
        });
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.timers.insert((u32::MAX - id, 0), (id as u64, t));
        }
    }

    /// `url` as the browser's URL parser resolves it against the page (WASM-006 Q6): percent-encoded, an
    /// internationalised host in its ASCII form; what the parser cannot place is left as it is.
    fn resolve(&self, url: &str) -> String {
        let norm = crate::hyperlink::normalize(url);
        if norm.starts_with('#') {
            return norm;
        }
        let base = self.doc.base_uri().ok().flatten().unwrap_or_default();
        web_sys::Url::new_with_base(&norm, &base).map(|u| u.href()).unwrap_or(norm)
    }

    fn navigate(self: &Rc<Self>, url: &str, target: &str) {
        let policy = self.inner.upgrade().and_then(|i| i.host.try_borrow().ok().map(|h| h.policy.clone())).unwrap_or_default();
        match crate::hyperlink::check(url, false, &policy) {
            Ok(_) => {
                let norm = self.resolve(url);
                if let Some(w) = web_sys::window() {
                    let t = crate::hyperlink::Target::parse(target);
                    match t {
                        // In the phone shell there are no tabs: the page navigates, and the shell's
                        // guard hands an address outside the application to the system (WASM-012 R12).
                        _ if crate::shell::present() => {
                            let _ = w.location().assign(&norm);
                        }
                        crate::hyperlink::Target::SelfFrame => {
                            let _ = w.location().assign(&norm);
                        }
                        other => {
                            let _ = w.open_with_url_and_target_and_features(&norm, other.html(), "noopener,noreferrer");
                        }
                    }
                }
            }
            Err(r) => self.notice(&r.message),
        }
    }

    /// Carry out a Hyperlink's planned navigation from script (WASM-006 D1): after its handlers, or for a
    /// program's `Open` / `OpenIn`, or for a fragment link. The address is checked again here — the plan
    /// may have waited behind a handler that changed the policy's inputs.
    pub(crate) fn follow(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, plan: &crate::hyperlink::NavPlan) {
        use crate::hyperlink::{check, fragment_of, raises_navigated, rel_isolates, Target};
        let policy = inner.host.try_borrow().ok().map(|h| h.policy.clone()).unwrap_or_default();
        if let Err(r) = check(&plan.url, plan.download.is_some(), &policy) {
            self.notice(&r.message);
            return;
        }
        let Some(w) = web_sys::window() else { return };
        if let Some(name) = fragment_of(&plan.url) {
            self.scroll_to(inner, inst, &name);
        } else if let Some(name) = &plan.download {
            let a = h::el(&self.doc, "a", &[]);
            h::attr(&a, "href", &self.resolve(&plan.url));
            h::attr(&a, "download", name);
            if !plan.referrer_policy.is_empty() {
                h::attr(&a, "referrerpolicy", &plan.referrer_policy);
            }
            h::append(&self.root, &a);
            if let Ok(el) = a.clone().dyn_into::<web_sys::HtmlElement>() {
                el.click();
            }
            a.remove();
        } else {
            let url = self.resolve(&plan.url);
            match plan.target {
                Target::SelfFrame => {
                    let _ = w.location().assign(&url);
                }
                Target::Parent | Target::Top => {
                    let up = if plan.target == Target::Top { w.top().ok().flatten() } else { w.parent().ok().flatten() };
                    let _ = up.unwrap_or(w).location().assign(&url);
                }
                Target::NewTab | Target::NewWindow => {
                    // R8: a new context gets no handle back to this one unless `Rel` loosened it explicitly.
                    let mut feats = plan.features.trim().to_owned();
                    if rel_isolates(&plan.rel) {
                        feats = if feats.is_empty() { "noopener,noreferrer".to_owned() } else { format!("{feats},noopener,noreferrer") };
                    }
                    let opened = w.open_with_url_and_target_and_features(&url, "_blank", &feats).ok().flatten();
                    // With `noopener` the browser answers null whether or not it opened the page: only a
                    // loosened link can tell that a pop-up blocker refused it.
                    if opened.is_none() && !rel_isolates(&plan.rel) {
                        self.notice(&crate::texts::text(&inner.cfg.locale, &inner.cfg.texts, "popup_blocked"));
                        return;
                    }
                }
            }
        }
        if raises_navigated(plan) {
            inner.push(Inbox::Acts { inst, ctl, acts: vec![Act::Event { name: "onNavigated", args: vec![plan.url.clone()] }] });
        }
    }

    /// A fragment link's place (R10): the control of the instance named so, whatever the case, else the
    /// page's element with that id — scrolled into view and focused.
    pub(crate) fn scroll_to(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, name: &str) {
        let target = inner.host.try_borrow().ok().and_then(|h| h.trees.get(&inst).and_then(|t| crate::hyperlink::fragment_target(t, name)));
        let el = match target {
            Some(i) => self.control_element(inst, i),
            None => self.doc.get_element_by_id(name),
        };
        let Some(el) = el else { return };
        el.scroll_into_view();
        let focusable = el.query_selector("input,textarea,select,button,a[href],[tabindex]").ok().flatten();
        h::focus(focusable.as_ref().unwrap_or(&el));
    }

    // ── a form in a window of its own (WASM-011 R9–R12) ─────────────────────

    fn open_window(self: &Rc<Self>, inner: &Rc<Inner>, handle: &str, form: usize, _sync: bool, params: &[(String, String)], opener: u32, same: bool) {
        let name = inner.host.try_borrow().ok().map(|h| h.manifest.forms[form].name.clone()).unwrap_or_default();
        let base = if inner.cfg.app_url.trim().is_empty() {
            web_sys::window().and_then(|w| w.location().href().ok()).unwrap_or_default().split('#').next().unwrap_or("").split('?').next().unwrap_or("").to_owned()
        } else {
            inner.cfg.app_url.clone()
        };
        if same {
            // Same window (WASM-011 T22): this page is replaced by the form's own address. No opener and no
            // `super::` channel, so Back reloads the opener from its own address and parameters.
            let mut url = format!("{base}?pr-form={}", urlencode(&name));
            for (k, v) in params {
                url.push_str(&format!("&pr-param-{}={}", urlencode(k), urlencode(v)));
            }
            if let Some(w) = web_sys::window() {
                let _ = w.location().assign(&url);
            }
            return;
        }
        // The window gets a private channel to this one (WASM-011 R11): `super::` there is this form.
        let token = inner.super_open(opener);
        let mut url = format!("{base}?pr-form={}&pr-opener={}&pr-super={}", urlencode(&name), urlencode(handle), urlencode(&token));
        for (k, v) in params {
            url.push_str(&format!("&pr-param-{}={}", urlencode(k), urlencode(v)));
        }
        let win = web_sys::window().and_then(|w| w.open_with_url_and_target_and_features(&url, "_blank", "noopener=0").ok().flatten());
        match win {
            Some(win) => self.watch_window(handle.to_owned(), win, 0),
            None => {
                // A popup blocker refused it (a call from a timer, or after a wait): tell the user how
                // to allow it, release the suspended caller with a failure, never leave it hanging, and
                // raise `onPopupBlocked` on the opener (WASM-011 R10).
                self.notice(&crate::texts::text(&inner.cfg.locale, &inner.cfg.texts, "popup_blocked"));
                let handle = handle.to_owned();
                inner.push(Inbox::Raw(Box::new(move |inner| {
                    inner.host.borrow_mut().popup_blocked(&handle, opener, form);
                })));
            }
        }
    }

    /// Poll a window the application opened; when it closes, release the form that waited on it.
    fn watch_window(self: &Rc<Self>, handle: String, win: web_sys::Window, n: u32) {
        let weak = Rc::downgrade(self);
        let key = (u32::MAX - 0x4000 - (n % 0x3000), 1usize);
        let h2 = handle.clone();
        let w2 = win.clone();
        let t = Timeout::new(500, move || {
            let Some(sh) = weak.upgrade() else { return };
            if w2.closed().unwrap_or(true) {
                if let Some(inner) = sh.inner.upgrade() {
                    inner.push(Inbox::ChildClosed(h2.clone()));
                }
                if let Ok(mut st) = sh.state.try_borrow_mut() {
                    st.timers.remove(&key);
                }
            } else {
                sh.watch_window(h2.clone(), w2.clone(), n + 1);
            }
        });
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.timers.insert(key, (n as u64, t));
        }
    }

    // ── page state ──────────────────────────────────────────────────────────

    pub(super) fn ui_op(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, op: UiOp) {
        match op {
            UiOp::SetOpenMenu(v) => self.with_ui(inst, |ui| ui.open_menu = v),
            UiOp::GridScroll { left, top } => self.with_ui(inst, |ui| {
                ui.grid_scroll.insert(ctl, (left, top));
            }),
            UiOp::GridScrollTo { top } => {
                self.with_ui(inst, |ui| {
                    let left = ui.grid_scroll.get(&ctl).map(|s| s.0).unwrap_or(0.0);
                    ui.grid_scroll.insert(ctl, (left, top));
                });
                if let Some(el) = self.control_element(inst, ctl) {
                    if let Ok(Some(scroller)) = el.query_selector(".pr-dg-scroll") {
                        scroller.set_scroll_top(top.round() as i32);
                    }
                }
            }
            UiOp::GridSort { col, descending } => self.with_ui(inst, |ui| {
                ui.grid_sort.insert(ctl, (col, descending));
            }),
            UiOp::GridResizeStart { col, x, width } => self.with_ui(inst, |ui| {
                ui.grid_resize.insert(ctl, (col, x, width));
            }),
            UiOp::GridResize { col, width } => self.with_ui(inst, |ui| {
                ui.grid_widths.entry(ctl).or_default().insert(col, width);
            }),
            UiOp::GridResizeEnd => self.with_ui(inst, |ui| {
                ui.grid_resize.remove(&ctl);
            }),
            UiOp::Sidebar(collapsed) => {
                self.with_ui(inst, |ui| ui.sidebar_collapsed = Some(collapsed));
                self.persist_sidebar(collapsed);
                self.update_rail(inner, inst, ctl, collapsed);
            }
            UiOp::DropOver(on) => self.with_ui(inst, |ui| ui.dropzone_over = if on { Some(ctl) } else { None }),
            UiOp::Editing(on) => self.with_ui(inst, |ui| {
                if on {
                    ui.focused = Some(ctl);
                } else if ui.focused == Some(ctl) {
                    ui.focused = None;
                }
            }),
            UiOp::CalendarOpen(at) => {
                // Today is the page's: the day of the user's own clock.
                let now = js_sys::Date::new_0();
                let today = (now.get_full_year() as i32, now.get_month() + 1, now.get_date());
                let (year, month) = at.unwrap_or((today.0, today.1));
                self.with_ui(inst, |ui| ui.calendar = Some(crate::view::CalendarUi { ctl, year, month, today }));
            }
            UiOp::CalendarShow(year, month) => self.with_ui(inst, |ui| {
                if let Some(k) = ui.calendar.as_mut().filter(|k| k.ctl == ctl) {
                    (k.year, k.month) = (year, month);
                }
            }),
            UiOp::CalendarClose => {
                self.with_ui(inst, |ui| {
                    if ui.calendar.is_some_and(|k| k.ctl == ctl) {
                        ui.calendar = None;
                    }
                });
                // Closed by the page before the redraw takes the dialog away, so that the browser hands the focus back to
                // where it was when the calendar opened (its button): a dialog that is only removed leaves the focus nowhere.
                if let Some(el) = self.control_element(inst, ctl) {
                    if let Ok(Some(dialog)) = el.query_selector("dialog.pr-cal[open]") {
                        if let Ok(f) = js_sys::Reflect::get(&dialog, &"close".into()).and_then(|f| f.dyn_into::<js_sys::Function>()) {
                            let _ = f.call0(&dialog);
                        }
                    }
                }
            }
            UiOp::MapDrag { x, y, lat, lng } => self.with_ui(inst, |ui| {
                ui.map_drag.insert(ctl, (x, y, lat, lng));
            }),
            UiOp::MapDragEnd => self.with_ui(inst, |ui| {
                ui.map_drag.remove(&ctl);
            }),
            UiOp::Focus => {
                if let Some(el) = self.control_element(inst, ctl) {
                    h::focus(&el);
                }
                return;
            }
            UiOp::Dismiss(id) => {
                self.dismiss_toast(id);
                return;
            }
            UiOp::ShowValue(text) => {
                if let Some(el) = self.control_element(inst, ctl) {
                    if let Ok(Some(input)) = el.query_selector("input, textarea") {
                        // A refused key leaves the caret where it was. The browser had moved it past what it put in
                        // (or back over what it took out), and writing `value` sends it to the end: it goes back by the
                        // difference in length. A field with no caret to read (`type=number`) answers null, and one the
                        // user is not in is left alone.
                        let units = |s: &str| s.encode_utf16().count() as f64;
                        let live = js_sys::Reflect::get(&input, &"value".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
                        let caret = js_sys::Reflect::get(&input, &"selectionStart".into()).ok().and_then(|v| v.as_f64()).filter(|_| input.matches(":focus").unwrap_or(false));
                        let _ = js_sys::Reflect::set(&input, &"value".into(), &text.as_str().into());
                        if let Some(caret) = caret {
                            let at = (caret - (units(&live) - units(&text))).clamp(0.0, units(&text));
                            if let Ok(f) = js_sys::Reflect::get(&input, &"setSelectionRange".into()).and_then(|f| f.dyn_into::<js_sys::Function>()) {
                                let _ = f.call2(&input, &at.into(), &at.into());
                            }
                        }
                    }
                }
                return;
            }
            UiOp::PickFiles => {
                if let Some(el) = self.control_element(inst, ctl) {
                    if let Ok(Some(input)) = el.query_selector("input[type=file]") {
                        if let Ok(i) = input.dyn_into::<web_sys::HtmlElement>() {
                            i.click();
                        }
                    }
                }
                return;
            }
        }
        self.mark_dirty(inst, ctl);
    }

    pub(crate) fn with_ui(&self, inst: u32, f: impl FnOnce(&mut crate::view::UiState)) {
        if let Ok(mut st) = self.state.try_borrow_mut() {
            if let Some(iv) = st.instances.get_mut(&inst) {
                f(&mut iv.ui);
            }
        }
    }

    fn storage_key(&self) -> String {
        let loc = web_sys::window().map(|w| w.location());
        let path = loc.as_ref().and_then(|l| l.pathname().ok()).unwrap_or_default();
        let origin = loc.and_then(|l| l.origin().ok()).unwrap_or_default();
        format!("pr:sidebar:{origin}{path}")
    }

    /// The rail's state is a preference of the user, remembered per application (spec 049 R9).
    fn persist_sidebar(&self, collapsed: bool) {
        if let Some(Ok(Some(s))) = web_sys::window().map(|w| w.local_storage()) {
            let _ = s.set_item(&self.storage_key(), if collapsed { "1" } else { "0" });
        }
    }

    pub(crate) fn saved_sidebar(&self) -> Option<bool> {
        let s = web_sys::window()?.local_storage().ok().flatten()?;
        match s.get_item(&self.storage_key()).ok().flatten().as_deref() {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        }
    }

    /// The ContentPane starts where the rail ends (spec 049 R10), and the rail ends where the designer draws it:
    /// the control's designed x plus its width (a rail at x = -8, 264 wide, ends at 256). The rail takes its
    /// width from `--pr-rail`, set on the main surface it sits in; the pane is a sibling of that surface and
    /// takes its origin from `--pr-rail-end`, set on the pane itself.
    pub(crate) fn update_rail(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, collapsed: bool) {
        let (x, width) = {
            let Ok(host) = inner.host.try_borrow() else { return };
            let Some(tree) = host.trees.get(&inst) else { return };
            let x = crate::value::parse_f64(&tree.get(ctl, "X")).unwrap_or(0.0);
            let w = crate::value::parse_f64(&tree.get(ctl, "Width")).unwrap_or(220.0);
            let cw = crate::value::parse_f64(&tree.get(ctl, "CollapsedWidth")).unwrap_or(48.0);
            (x, if collapsed { cw } else { w })
        };
        h::css(&self.chrome.main, "--pr-rail", &format!("{}px", width.round()));
        h::css(&self.chrome.pane, "--pr-rail-end", &format!("{}px", (x + width).max(0.0).round()));
    }

    // ── acts the host cannot perform alone ──────────────────────────────────

    pub(super) fn act(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, act: Act) {
        match act {
            Act::Menu { item } => self.resolve_menu_item(inner, inst, ctl, &item),
            Act::OpenModal { form } => {
                let mode = if inner.cfg.standalone { OpenMode::Window } else { OpenMode::Modal };
                self.open_named(inner, &form, Some(inst), mode, Vec::new());
            }
            Act::Notice(t) => self.notice(&t),
            Act::Follow(plan) => self.follow(inner, inst, ctl, &plan),
            Act::Download { name, text } => save_text(&name, &text),
            Act::OpenWindow { url, target, features, rel } => {
                let feat = if rel.contains("noopener") || features.is_empty() { format!("{features},noopener") } else { features };
                if let Some(w) = web_sys::window() {
                    let _ = w.open_with_url_and_target_and_features(&url, &target, feat.trim_start_matches(','));
                }
            }
            Act::Files { .. } => {}
            _ => {}
        }
    }

    fn open_named(self: &Rc<Self>, inner: &Rc<Inner>, form: &str, opener: Option<u32>, mode: OpenMode, params: Vec<(String, String)>) {
        let idx = inner.host.try_borrow().ok().and_then(|h| h.manifest.form_by_name(form).map(|f| f.id as usize));
        match idx {
            Some(i) => {
                inner.host.borrow_mut().open_form_with(i, opener, mode, params);
            }
            None => self.notice(&crate::texts::route_not_found(&inner.cfg.locale, &inner.cfg.texts, form)),
        }
    }

    fn resolve_menu_item(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, item: &str) {
        let target = {
            let Ok(host) = inner.host.try_borrow() else { return };
            let Some(tree) = host.trees.get(&inst) else { return };
            let Ok(styles) = inner.styles.try_borrow() else { return };
            let empty = Empty::default();
            let ui = crate::view::UiState::default();
            let tile = String::new();
            let cx = ViewCtx { tree, assets: &empty.assets, locale: "", ui: &ui, menus: &styles.menus, image_origins: &[], tile_url: &tile };
            interact::item_of(&cx, ctl, item).map(|i| interact::menu_target(&i)).unwrap_or(MenuTarget::None)
        };
        let shell_on = self.state.try_borrow().map(|s| s.shell).unwrap_or(false);
        // FormFormat (049 R17, WASM-011 R3): the Build checks the menu's targets; a page built from an older menu is
        // refused here, as a run-time error, rather than loading a form where it was never meant to be.
        let refused = |form: &str, pane: bool| -> bool {
            let Ok(mut host) = inner.host.try_borrow_mut() else { return false };
            let Some(i) = host.manifest.form_by_name(form).map(|f| f.id as usize) else { return false };
            let r = if pane { host.may_load_in_pane(i) } else { host.may_open_standalone(i) };
            match r {
                Ok(()) => false,
                Err(e) => {
                    host.refuse_open(i, &format!("the menu item `{item}`: {e}"));
                    true
                }
            }
        };
        match target {
            MenuTarget::Embed { form, preserve_previous } => {
                if shell_on && refused(&form, true) {
                    return;
                }
                // The forms this load takes off the page (spec 049 R25): the ContentPane's chain above the item's form,
                // unless the item keeps them resident. One holding unsaved changes asks first (WASM-011 R8).
                if shell_on && !preserve_previous {
                    let leaving: Vec<u32> = self
                        .state
                        .try_borrow()
                        .map(|st| {
                            let at = st.chain.iter().position(|c| c.inst == inst).unwrap_or(0);
                            st.chain[at + 1..].iter().map(|c| c.inst).collect()
                        })
                        .unwrap_or_default();
                    let item = item.to_owned();
                    let again = Box::new(move |sh: &Rc<Shared>| {
                        if let Some(inner) = sh.inner.upgrade() {
                            sh.resolve_menu_item(&inner, inst, ctl, &item);
                        }
                    });
                    if !self.may_leave(inner, &leaving, false, again) {
                        return;
                    }
                }
                if let Ok(mut st) = self.state.try_borrow_mut() {
                    st.preserve_next = preserve_previous;
                }
                let mode = if shell_on { OpenMode::Embedded } else { OpenMode::Panel };
                self.open_named(inner, &form, Some(inst), mode, Vec::new());
            }
            MenuTarget::Standalone { form, sync } => {
                if refused(&form, false) {
                    return;
                }
                let mode = if inner.cfg.standalone {
                    OpenMode::Window
                } else if sync {
                    OpenMode::Modal
                } else {
                    OpenMode::Panel
                };
                self.open_named(inner, &form, Some(inst), mode, Vec::new());
            }
            MenuTarget::Home => {
                if !shell_on {
                    return;
                }
                // Home is the main form's own content: every form the ContentPane holds goes, newest first, as a
                // click on the first crumb does (spec 049 R22); one holding unsaved changes asks first (WASM-011 R8).
                let leaving: Vec<u32> = self
                    .state
                    .try_borrow()
                    .map(|st| {
                        let at = st.chain.iter().position(|c| c.inst == inst).unwrap_or(0);
                        st.chain[at + 1..].iter().rev().map(|c| c.inst).collect()
                    })
                    .unwrap_or_default();
                let item = item.to_owned();
                let again = Box::new(move |sh: &Rc<Shared>| {
                    if let Some(inner) = sh.inner.upgrade() {
                        sh.resolve_menu_item(&inner, inst, ctl, &item);
                    }
                });
                if !self.may_leave(inner, &leaving, false, again) {
                    return;
                }
                for i in leaving {
                    inner.push(Inbox::CloseInstance(i));
                }
            }
            MenuTarget::None => {}
        }
    }

    // ── the Viewer's document ───────────────────────────────────────────────

    /// Read the document a Viewer's `Source` names, once per value. Only a file of the application
    /// (the asset table) is ever fetched: a path outside it is an error shown in the control.
    pub(crate) fn ensure_viewer_docs(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32) {
        // A document the program supplied with `LoadBytes` (`methods.rs`) is text the tree already holds: no file to
        // read, so it is the control's document at once, once per call. The `Source` the control has now is recorded as
        // asked, so the file an earlier `Source` named does not replace it; a `Source` set later still does.
        let supplied: Vec<(usize, String, String, crate::view::viewer::LoadedDoc)> = {
            let Ok(host) = inner.host.try_borrow() else { return };
            let Some(tree) = host.trees.get(&inst) else { return };
            let Ok(st) = self.state.try_borrow() else { return };
            let Some(iv) = st.instances.get(&inst) else { return };
            tree.ctls
                .iter()
                .enumerate()
                .filter(|(_, c)| matches!(c.control_type(), Some(cobolt_forms::model::ControlType::Viewer)))
                .filter_map(|(i, _)| {
                    let seq = tree.get(i, "_LoadBytesSeq").trim().to_owned();
                    if seq.is_empty() || iv.ui.viewer_bytes_seq.get(&i) == Some(&seq) {
                        return None;
                    }
                    let src = {
                        let s = tree.get(i, "Source");
                        if s.trim().is_empty() {
                            tree.get(i, "View1Source")
                        } else {
                            s
                        }
                    };
                    let format = match tree.get(i, "_LoadBytesFormat").as_str() {
                        "Markdown" => crate::view::viewer::DocFormat::Markdown,
                        "HtmlSubset" => crate::view::viewer::DocFormat::Html,
                        _ => crate::view::viewer::DocFormat::Text,
                    };
                    let doc = crate::view::viewer::LoadedDoc { format, text: tree.get(i, "_LoadBytes"), error: None };
                    Some((i, seq, src.trim().to_owned(), doc))
                })
                .collect()
        };
        for (ctl, seq, src, doc) in supplied {
            self.with_ui(inst, |ui| {
                ui.viewer_bytes_seq.insert(ctl, seq);
                ui.viewer_src.insert(ctl, src);
                ui.viewer_docs.insert(ctl, doc);
            });
            self.mark_dirty(inst, ctl);
        }
        let todo: Vec<(usize, String, Option<String>)> = {
            let Ok(host) = inner.host.try_borrow() else { return };
            let Some(tree) = host.trees.get(&inst) else { return };
            let Ok(styles) = inner.styles.try_borrow() else { return };
            let Ok(st) = self.state.try_borrow() else { return };
            let Some(iv) = st.instances.get(&inst) else { return };
            tree.ctls
                .iter()
                .enumerate()
                .filter(|(_, c)| matches!(c.control_type(), Some(cobolt_forms::model::ControlType::Viewer)))
                .filter_map(|(i, _)| {
                    let src = {
                        let s = tree.get(i, "Source");
                        if s.trim().is_empty() {
                            tree.get(i, "View1Source")
                        } else {
                            s
                        }
                    };
                    let src = src.trim().to_owned();
                    if src.is_empty() || iv.ui.viewer_src.get(&i) == Some(&src) {
                        return None;
                    }
                    let key = src.to_ascii_lowercase().replace('\\', "/");
                    let url = styles.assets.get(&key).cloned();
                    Some((i, src, url))
                })
                .collect()
        };
        for (ctl, src, url) in todo {
            let was_insight = {
                let mut was = false;
                self.with_ui(inst, |ui| {
                    ui.viewer_src.insert(ctl, src.clone());
                    ui.viewer_docs.remove(&ctl);
                    was = ui.viewer_insight.remove(&ctl).is_some();
                });
                was
            };
            if was_insight {
                inner.insight_drop(inst, ctl);
                inner.host.borrow_mut().insight_closed(inst, ctl);
            }
            if cobolt_forms::viewer_insight::is_insight_source(&src) {
                self.open_insight(inner, inst, ctl, src);
                continue;
            }
            let weak = Rc::downgrade(self);
            let inner = inner.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let is_pdf = src.to_ascii_lowercase().ends_with(".pdf");
                let doc = match url {
                    None => crate::view::viewer::LoadedDoc::failed(format!("`{src}` is not a file of this application")),
                    // A PDF is read by its part (a module of its own, loaded the first time one is shown).
                    Some(u) if is_pdf => match fetch_bytes(&u).await {
                        Ok(bytes) => match inner.call_part_bytes("pdf", "read", &bytes).await {
                            Ok(json) => crate::view::viewer::LoadedDoc::from_pdf_json(&json),
                            Err(e) => crate::view::viewer::LoadedDoc::failed(format!("`{src}` could not be read as a PDF ({e})")),
                        },
                        Err(e) => crate::view::viewer::LoadedDoc::failed(format!("`{src}` could not be read ({e})")),
                    },
                    Some(u) => match fetch_text(&u).await {
                        Ok(text) => crate::view::viewer::LoadedDoc::from_text(&src, text),
                        Err(e) => crate::view::viewer::LoadedDoc::failed(format!("`{src}` could not be read ({e})")),
                    },
                };
                if let Some(sh) = weak.upgrade() {
                    sh.with_ui(inst, |ui| {
                        ui.viewer_docs.insert(ctl, doc);
                    });
                    sh.mark_dirty(inst, ctl);
                }
            });
        }
    }

    /// Open the insight a Viewer's `Source` names (spec 117 T61): the version resolved, its files checked
    /// against its manifest ([`read_insight`]), then its page shown in the Viewer's frame and the control
    /// told, as the desktop tells it; or why not, in `LastError` and `onError`. A source changed meanwhile
    /// wins: the outcome of the old one is dropped.
    fn open_insight(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, src: String) {
        inner.insight_listen();
        let weak = Rc::downgrade(self);
        let inner = inner.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let current = |weak: &std::rc::Weak<Self>| {
                let sh = weak.upgrade()?;
                let mut now = false;
                sh.with_ui(inst, |ui| now = ui.viewer_src.get(&ctl) == Some(&src));
                now.then_some(sh)
            };
            let outcome = read_insight(&src).await;
            if current(&weak).is_none() {
                return;
            }
            // The web folder the files came from is not the anchor: the Backend vouches for the manifest they were
            // checked against (P13), or the page is not shown.
            let outcome = match outcome {
                Ok(o) => match inner.insight_vouch(inst, ctl, o.insight.clone(), o.version, o.manifest_sha256.clone()).await {
                    Ok(Ok(())) => Ok(o),
                    Ok(Err(why)) => Err(format!("Version {} of the insight \"{}\" was not shown: the Backend did not vouch for its manifest ({why})", o.version, o.insight)),
                    // The Viewer moved on.
                    Err(_) => return,
                },
                Err(why) => Err(why),
            };
            let Some(sh) = current(&weak) else { return };
            match outcome {
                Ok(o) => {
                    let show = crate::view::viewer::InsightShow { url: o.url.clone(), version: o.version, name: o.name.clone() };
                    sh.with_ui(inst, |ui| {
                        ui.viewer_insight.insert(ctl, show);
                    });
                    sh.expect_hello(&inner, inst, ctl, o.version, &o.insight);
                    inner.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_opened(inst, ctl, &src, o.version, &o.pages, o.ask, o.page))));
                }
                Err(why) => {
                    // Nothing to draw: the Viewer shows `LastError`.
                    sh.with_ui(inst, |ui| {
                        ui.viewer_docs.insert(ctl, crate::view::viewer::LoadedDoc { format: crate::view::viewer::DocFormat::Text, text: String::new(), error: None });
                    });
                    inner.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_failed(inst, ctl, &why))));
                }
            }
            sh.mark_dirty(inst, ctl);
        });
    }

    /// The page of version `version` of `insight`, just shown in the Viewer `ctl`, must say hello in time: if it does
    /// not, and the Viewer still shows that version, the frame goes and the form is told, in `LastError` and `onError`.
    fn expect_hello(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize, version: u32, insight: &str) {
        let weak = Rc::downgrade(self);
        let insight = insight.to_owned();
        inner.insight_expect_hello(inst, ctl, move |inner| {
            let still = inner.host.borrow().insight_shown(inst, ctl).is_some_and(|s| s.version == version && s.insight == insight);
            if !inner.insight_hello_overdue(inst, ctl) || !still {
                return;
            }
            let why = cobolt_forms::viewer_insight::no_hello(&cobolt_forms::viewer_insight::ShownVersion { insight: insight.clone(), version });
            inner.insight_drop(inst, ctl);
            if let Some(sh) = weak.upgrade() {
                sh.with_ui(inst, |ui| {
                    ui.viewer_insight.remove(&ctl);
                    ui.viewer_docs.insert(ctl, crate::view::viewer::LoadedDoc { format: crate::view::viewer::DocFormat::Text, text: String::new(), error: None });
                });
                sh.mark_dirty(inst, ctl);
            }
            inner.host.borrow_mut().insight_failed(inst, ctl, &why);
        });
    }

    /// `InsightRefresh` on the Viewer `ctl` (spec 117 T63), as the desktop's: `live.json` read again. Archived raises
    /// `onInsightArchived` once and leaves the page shown. For an `@Live` source with another version live, that
    /// version is read, checked and vouched for as when it opened, then shown on the page the reader was on, with
    /// `onInsightVersionChanged`. What cannot be read is `LastError` and `onError`, and the page stays.
    pub(super) fn refresh_insight(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32, ctl: usize) {
        use cobolt_forms::viewer_insight::{insight_reference, InsightPin};
        let mut src = None;
        self.with_ui(inst, |ui| src = ui.viewer_insight.contains_key(&ctl).then(|| ui.viewer_src.get(&ctl).cloned()).flatten());
        let Some(src) = src else { return };
        let Some(Ok(reference)) = insight_reference(&src) else { return };
        let weak = Rc::downgrade(self);
        let inner = inner.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let current = |weak: &std::rc::Weak<Self>| {
                let sh = weak.upgrade()?;
                let mut now = false;
                sh.with_ui(inst, |ui| now = ui.viewer_src.get(&ctl) == Some(&src) && ui.viewer_insight.contains_key(&ctl));
                now.then_some(sh)
            };
            let failed = |inner: &Rc<Inner>, why: String| inner.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_refresh_failed(inst, ctl, &why))));
            let live = read_live(&reference.name).await;
            if current(&weak).is_none() {
                return;
            }
            let (live, archived) = match live {
                Ok(l) => l,
                Err(why) => return failed(&inner, why),
            };
            inner.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_archived(inst, ctl, archived))));
            let shown = inner.host.try_borrow().ok().and_then(|h| h.insight_shown(inst, ctl).map(|s| s.version));
            if archived || reference.pin != InsightPin::Live || live.is_none() || live == shown {
                return;
            }
            let opened = read_insight(&src).await;
            if current(&weak).is_none() {
                return;
            }
            let o = match opened {
                Ok(o) => o,
                Err(why) => return failed(&inner, why),
            };
            match inner.insight_vouch(inst, ctl, o.insight.clone(), o.version, o.manifest_sha256.clone()).await {
                Ok(Ok(())) => {}
                Ok(Err(why)) => return failed(&inner, format!("Version {} of the insight \"{}\" was not shown: the Backend did not vouch for its manifest ({why})", o.version, o.insight)),
                Err(_) => return,
            }
            let Some(sh) = current(&weak) else { return };
            // The old version's page is answered no more; the new one draws a frame of its own (keyed by version).
            inner.insight_drop(inst, ctl);
            let show = crate::view::viewer::InsightShow { url: o.url.clone(), version: o.version, name: o.name.clone() };
            sh.with_ui(inst, |ui| {
                ui.viewer_insight.insert(ctl, show);
            });
            sh.expect_hello(&inner, inst, ctl, o.version, &o.insight);
            inner.push(Inbox::Raw(Box::new(move |inner| inner.host.borrow_mut().insight_version_changed(inst, ctl, &src, o.version, &o.pages, o.ask))));
            sh.mark_dirty(inst, ctl);
        });
    }

    /// The Mermaid diagrams the instance's Viewers show that the Mermaid part has not been asked about:
    /// ask once each (WASM-016 R13). The part is a module of its own that the loader fetches the first
    /// time this runs, so a form with no diagram never pays for it; the diagram reads "loading" until
    /// the part answers, and the Viewers are redrawn when it does.
    pub(crate) fn ensure_mermaid(self: &Rc<Self>, inner: &Rc<Inner>, inst: u32) {
        let (wanted, viewers): (Vec<String>, Vec<usize>) = {
            let Ok(host) = inner.host.try_borrow() else { return };
            let Some(tree) = host.trees.get(&inst) else { return };
            let Ok(styles) = inner.styles.try_borrow() else { return };
            let Ok(st) = self.state.try_borrow() else { return };
            let Some(iv) = st.instances.get(&inst) else { return };
            let tile = self.tile_url(inner);
            let cx = ViewCtx { tree, assets: &styles.assets, locale: &styles.locale, ui: &iv.ui, menus: &styles.menus, image_origins: &inner.cfg.image_origins, tile_url: &tile };
            let mut wanted: Vec<String> = Vec::new();
            let mut viewers = Vec::new();
            for (i, c) in tree.ctls.iter().enumerate() {
                if matches!(c.control_type(), Some(cobolt_forms::model::ControlType::Viewer)) {
                    viewers.push(i);
                    for s in crate::view::viewer::mermaid_sources(&cx, i) {
                        if !iv.ui.mermaid.contains_key(&s) && !wanted.contains(&s) {
                            wanted.push(s);
                        }
                    }
                }
            }
            (wanted, viewers)
        };
        for source in wanted {
            self.with_ui(inst, |ui| {
                ui.mermaid.insert(source.clone(), crate::view::MermaidState::Loading);
            });
            let weak = Rc::downgrade(self);
            let inner = inner.clone();
            let viewers = viewers.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let state = match inner.call_part("mermaid", "render", &source).await {
                    Ok(svg) => crate::view::MermaidState::Ready(svg),
                    Err(e) => crate::view::MermaidState::Failed(format!("the diagram could not be drawn ({e})")),
                };
                if let Some(sh) = weak.upgrade() {
                    sh.with_ui(inst, |ui| {
                        ui.mermaid.insert(source, state);
                    });
                    for v in viewers {
                        sh.mark_dirty(inst, v);
                    }
                }
            });
        }
    }

    // ── the address (WASM-011 R4) ───────────────────────────────────────────

    /// The navigation, bottom to top: the shell's chain (the main form, then the ContentPane's forms) or the main form
    /// alone, then the dialogs and panels the program opened, in the order they opened. The address names the top.
    pub(crate) fn nav_chain(&self) -> Vec<u32> {
        let Ok(st) = self.state.try_borrow() else { return Vec::new() };
        let mut out: Vec<u32> = st.chain.iter().map(|c| c.inst).collect();
        for &i in &st.overlays {
            if st.instances.contains_key(&i) && !out.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    /// The address names a form: show it (a deep link at start-up, the Back button later). In an application with a
    /// shell it loads into the ContentPane when its FormFormat allows it; otherwise, and in an application without a
    /// shell, it opens as a panel over the main form, the shape `OpenFormAsync` gives it (R2), so every route the player
    /// writes can be followed back. An address that names no form leaves the page as it was, says so, takes the bad
    /// address back out of the history and raises `onRouteNotFound` on the main form (R6).
    pub(crate) fn follow_address(self: &Rc<Self>, inner: &Rc<Inner>) {
        if !inner.cfg.owns_address() {
            return;
        }
        let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
        let route = AppRoute::parse(&hash);
        // An empty address is where the application started: the main form (Back past the first route).
        // Any other address that is not a route (`#section`) is the page's own and none of ours.
        if route.is_none() && !(hash.trim().is_empty() || hash.trim() == "#") {
            return;
        }
        let chain = self.nav_chain();
        let Some(&main) = chain.first() else { return };
        let shell_on = self.state.try_borrow().map(|s| s.shell).unwrap_or(false);
        let at = match &route {
            None => Some(0),
            Some(route) => {
                let Ok(st) = self.state.try_borrow() else { return };
                // The form is already shown, but opened with other parameters than the address names: it is opened
                // again (the shown one is replaced), not left as it was.
                let same_params = |inst: u32| inner.host.try_borrow().ok().and_then(|h| h.trees.get(&inst).map(|t| t.params == route.params)).unwrap_or(true);
                chain.iter().position(|i| st.instances.get(i).is_some_and(|iv| iv.form.eq_ignore_ascii_case(&route.form)) && same_params(*i))
            }
        };
        // What following the address takes off the page; a form there holding unsaved changes asks first (R8).
        let leaving: Vec<u32> = match at {
            Some(a) => chain[a + 1..].iter().rev().copied().collect(),
            None => chain[1..].iter().rev().copied().collect(),
        };
        let back = Box::new(|_: &Rc<Shared>| {
            if let Some(h) = web_sys::window().and_then(|w| w.history().ok()) {
                let _ = h.back();
            }
        });
        if !self.may_leave(inner, &leaving, true, back) {
            return;
        }
        match (at, &route) {
            (Some(_), _) => {
                for i in leaving {
                    inner.push(Inbox::CloseInstance(i));
                }
            }
            (None, Some(route)) => {
                let form = inner.host.try_borrow().ok().and_then(|h| h.manifest.form_by_name(&route.form).map(|f| f.id as usize));
                let Some(form) = form else {
                    self.notice(&crate::texts::route_not_found(&inner.cfg.locale, &inner.cfg.texts, &route.form));
                    self.sync_address_with(true);
                    let name = route.form.clone();
                    inner.push(Inbox::Raw(Box::new(move |inner| {
                        inner.host.borrow_mut().route_not_found(&name);
                    })));
                    return;
                };
                let pane = shell_on && inner.host.try_borrow().map(|h| h.may_load_in_pane(form).is_ok()).unwrap_or(false);
                if !pane {
                    // A panel goes over the main form: what was over it is taken away first, as a pane load replaces
                    // the ContentPane's form.
                    for i in leaving {
                        inner.push(Inbox::CloseInstance(i));
                    }
                }
                let mode = if pane { OpenMode::Embedded } else { OpenMode::Panel };
                self.open_named(inner, &route.form, Some(main), mode, route.params.clone());
            }
            (None, None) => {}
        }
    }

    /// A popstate handler that follows the address, without loops: the player's own `pushState` does not fire `popstate`.
    pub(crate) fn watch_address(self: &Rc<Self>) -> Option<h::Listener> {
        let w = web_sys::window()?;
        let weak = Rc::downgrade(self);
        let target: web_sys::EventTarget = w.into();
        Some(h::Listener::new(&target, "popstate", move |_| {
            if let Some(sh) = weak.upgrade() {
                if let Some(inner) = sh.inner.upgrade() {
                    inner.push(Inbox::Raw(Box::new(move |inner| sh.follow_address(inner))));
                }
            }
        }))
    }

    // ── unsaved changes (WASM-011 R8) ───────────────────────────────────────

    /// Closing the tab or reloading while a form holds unsaved changes: the browser's own question (a page may not
    /// word it, and asks it only after the user has interacted with the page).
    pub(crate) fn watch_unload(self: &Rc<Self>) -> Option<h::Listener> {
        let w = web_sys::window()?;
        let weak = Rc::downgrade(self);
        let target: web_sys::EventTarget = w.into();
        Some(h::Listener::new(&target, "beforeunload", move |ev| {
            let Some(sh) = weak.upgrade() else { return };
            let Some(inner) = sh.inner.upgrade() else { return };
            let marked = inner.host.try_borrow().map(|h| h.has_unsaved(None)).unwrap_or(false);
            if marked {
                ev.prevent_default();
                let _ = Reflect::set(ev.as_ref(), &"returnValue".into(), &"".into());
            }
        }))
    }

    /// May the forms in `leaving` be taken off the page? Yes when none holds unsaved changes, or when the user already
    /// said to leave. Otherwise the player asks, in the page's language, and answers no for now: Leave runs `then`, which
    /// does the navigation again (`Back` again, the menu item again) and is let through this time; Stay leaves everything
    /// as it is. For `Back` (`from_address`) the browser has already moved, and a `popstate` cannot be cancelled: the
    /// address being left is put back first.
    pub(crate) fn may_leave(self: &Rc<Self>, inner: &Rc<Inner>, leaving: &[u32], from_address: bool, then: Box<dyn FnOnce(&Rc<Shared>)>) -> bool {
        if leaving.is_empty() {
            return true;
        }
        if let Ok(mut st) = self.state.try_borrow_mut() {
            if std::mem::take(&mut st.leave_confirmed) {
                return true;
            }
        }
        let marked = inner.host.try_borrow().map(|h| h.has_unsaved(Some(leaving))).unwrap_or(false);
        if !marked {
            return true;
        }
        if from_address {
            self.sync_address_with(false);
        }
        let weak = Rc::downgrade(self);
        self.ask_leave(inner, Box::new(move |leave| {
            if !leave {
                return;
            }
            let Some(sh) = weak.upgrade() else { return };
            if let Ok(mut st) = sh.state.try_borrow_mut() {
                st.leave_confirmed = true;
            }
            then(&sh);
        }));
        false
    }

    /// Ask "leave with unsaved changes?" in an in-page dialog; `answer(true)` when the user chose Leave.
    pub(crate) fn ask_leave(self: &Rc<Self>, inner: &Rc<Inner>, answer: Box<dyn FnOnce(bool)>) {
        let t = |k: &str| crate::texts::text(&inner.cfg.locale, &inner.cfg.texts, k);
        let id = {
            let Ok(mut st) = self.state.try_borrow_mut() else { return };
            // The program's dialogs count up from 1; the player's own questions are numbered from the top down.
            let id = u32::MAX - 0x1000 - st.next_leave_ask % 0x1000;
            st.next_leave_ask += 1;
            st.leave_asks.insert(id, answer);
            id
        };
        self.show_dialog(DialogSpec {
            id,
            kind: crate::host::DialogKind::Confirm,
            title: String::new(),
            text: t("leave_unsaved"),
            buttons: format!("{}|{}", t("leave"), t("stay")),
            default: String::new(),
        });
    }
}

/// `fetch(url)` of a file of the bundle, as text.
/// A published version, read and checked.
struct OpenedInsight {
    url: String,
    /// The insight's id, and the SHA-256 of the `manifest.json` the files were checked against.
    insight: String,
    manifest_sha256: String,
    version: u32,
    name: String,
    pages: Vec<(String, String)>,
    /// It takes questions in words.
    ask: bool,
    page: usize,
}

/// Read the version an `insight:` source names, as the site serves it (T59, T60): `@Live` is the
/// version `insights/<id>/live.json` names (an archived insight is refused), `@<n>` that one. Every
/// file the version's `manifest.json` lists is fetched and checked against its SHA-256, and the
/// manifest must name this insight and version; a missing file, a file it does not list among the
/// page's own, or one byte changed refuses the whole version (A20). The page's document gives its
/// name and pages.
///
/// What this proves is that the copy is whole. That it is the published one comes from the Backend,
/// which holds the verified version folder and vouches for the manifest (plan P13, [`Shared::open_insight`]).
async fn read_insight(src: &str) -> Result<OpenedInsight, String> {
    use cobolt_forms::viewer_insight::{insight_reference, InsightPin};
    let r = match insight_reference(src) {
        Some(Ok(r)) => r,
        Some(Err(why)) => return Err(cobolt_forms::viewer::ViewerLoadError::InsightReference(why.to_string()).to_message()),
        None => return Err(format!("`{src}` is not an insight")),
    };
    let id = r.name.clone();
    let base = format!("insights/{id}/");
    let version = match r.pin {
        InsightPin::Version(n) => n,
        InsightPin::Live => match read_live(&id).await? {
            (_, true) => return Err(format!("The insight \"{id}\" is archived.")),
            (version, false) => version.ok_or_else(|| format!("The insight \"{id}\" has no live version."))?,
        },
    };
    let dir = format!("{base}{}/", cobolt_insight::version::folder_name(version));
    let refused = |why: String| format!("Version {version} of the insight \"{id}\" was not shown: {why}");
    let manifest = fetch_bytes(&format!("{dir}manifest.json")).await.map_err(|e| refused(format!("its manifest could not be read ({e})")))?;
    let manifest_sha256 = cobolt_insight::version::sha256_hex(&manifest);
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).map_err(|e| refused(format!("its manifest is not JSON ({e})")))?;
    if manifest["insight"].as_str() != Some(id.as_str()) || manifest["version"].as_u64() != Some(u64::from(version)) {
        return Err(refused("its manifest names another insight or version".into()));
    }
    let files = manifest["files"].as_object().ok_or_else(|| refused("its manifest lists no files".into()))?;
    const PAGE: [&str; 6] = ["index.html", "insight.css", "index.js", "insight.js", "insight.wasm", "insight.json"];
    if let Some(odd) = files.keys().find(|k| !PAGE.contains(&k.as_str())) {
        return Err(refused(format!("its manifest lists {odd}, which is not a file of an insight's page")));
    }
    if let Some(missing) = PAGE.iter().find(|p| !files.contains_key(**p)) {
        return Err(refused(format!("its manifest does not list {missing}")));
    }
    let mut doc = Vec::new();
    for (path, want) in files {
        let bytes = fetch_bytes(&format!("{dir}{path}")).await.map_err(|e| refused(format!("{path} could not be read ({e})")))?;
        if Some(cobolt_insight::version::sha256_hex(&bytes).as_str()) != want.as_str() {
            return Err(refused(format!("{path} does not match its manifest")));
        }
        if path == "insight.json" {
            doc = bytes;
        }
    }
    let cobolt_insight::player::Outline { name, pages, ask } = cobolt_insight::player::Outline::from_json(&doc).map_err(|e| refused(e.to_string()))?;
    let page = match r.page.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        None if !pages.is_empty() => 0,
        None => return Err(refused("it has no page".into())),
        Some(p) => pages.iter().position(|(id, _)| id == p).ok_or_else(|| refused(format!("it has no page \"{p}\"")))?,
    };
    let page_at = web_sys::window().map(|w| w.location());
    let at = |f: fn(&web_sys::Location) -> Result<String, wasm_bindgen::JsValue>| page_at.as_ref().and_then(|l| f(l).ok()).unwrap_or_default();
    let url = cobolt_forms::viewer_insight::frame_address(&at(web_sys::Location::protocol), &at(web_sys::Location::hostname), &format!("{dir}index.html"));
    Ok(OpenedInsight { url, insight: id, manifest_sha256, version, name, pages, ask, page })
}

/// What the site's `insights/<id>/live.json` says (T59, T60): the version its target serves, if any, and whether the
/// insight is archived.
async fn read_live(id: &str) -> Result<(Option<u32>, bool), String> {
    let text = fetch_text(&format!("insights/{id}/live.json")).await.map_err(|e| format!("The insight \"{id}\" is not published on this site ({e})."))?;
    let live: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("The insight \"{id}\" has an unreadable live.json ({e})."))?;
    let version = live["version"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    Ok((version, live["archived"] == serde_json::Value::Bool(true)))
}

pub(crate) async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let w = web_sys::window().ok_or("no window")?;
    let resp = wasm_bindgen_futures::JsFuture::from(w.fetch_with_str(url)).await.map_err(|e| format!("{e:?}"))?;
    if !Reflect::get(&resp, &"ok".into()).ok().and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err(format!("HTTP {}", js_num(&resp, "status")));
    }
    let f = Reflect::get(&resp, &"arrayBuffer".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()).ok_or("no arrayBuffer()")?;
    let p = f.call0(&resp).map_err(|e| format!("{e:?}"))?;
    let v = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(p)).await.map_err(|e| format!("{e:?}"))?;
    Ok(js_sys::Uint8Array::new(&v).to_vec())
}

async fn fetch_text(url: &str) -> Result<String, String> {
    let w = web_sys::window().ok_or("no window")?;
    let resp = wasm_bindgen_futures::JsFuture::from(w.fetch_with_str(url)).await.map_err(|e| format!("{e:?}"))?;
    if !Reflect::get(&resp, &"ok".into()).ok().and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err(format!("HTTP {}", js_num(&resp, "status")));
    }
    let text = Reflect::get(&resp, &"text".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()).ok_or("no text()")?;
    let p = text.call0(&resp).map_err(|e| format!("{e:?}"))?;
    let v = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(p)).await.map_err(|e| format!("{e:?}"))?;
    v.as_string().ok_or_else(|| "not text".to_owned())
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
