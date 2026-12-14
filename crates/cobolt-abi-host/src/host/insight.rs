// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A Viewer's insight in the browser** (spec 117 T61): the host's side of the page's frame.
//!
//! The player reads and verifies a version, then tells the host it is shown ([`Host::insight_opened`]),
//! or why it could not be ([`Host::insight_failed`]). From then on the page's port reaches the form
//! only through here:
//! - a data call ([`Host::insight_call`]) is checked by the desktop's rule (one `INSIGHT-QUERY` for
//!   the insight and version shown, filters that are values only) and sent, rebuilt, as the
//!   Backend call the form's own `CALL`s are; its answer ([`Host::insight_answer`]) goes back to the
//!   frame that asked;
//! - a note ([`Host::insight_note`]) becomes the Viewer's properties and events, as on the desktop.

use super::*;
use cobolt_forms::viewer_insight as vi;

/// A Viewer of an instance that shows a verified version.
#[derive(Debug, Clone)]
pub(super) struct InsightFrame {
    pub shown: vi::ShownVersion,
    /// The insight's page ids, in order.
    pub pages: Vec<String>,
}

/// A page's data call in flight.
#[derive(Debug, Clone)]
pub(super) struct InsightCall {
    pub inst: u32,
    pub ctl: usize,
    /// The page's own number for the call, which its answer carries back.
    pub ask: u64,
}

/// A page's data call waiting its turn: at most [`vi::CALLS_AT_ONCE`] of one page's calls are at the
/// Backend at a time, as on the desktop, since the form's own calls share the connection.
#[derive(Debug, Clone)]
pub(super) struct InsightWaiting {
    pub inst: u32,
    pub ctl: usize,
    pub ask: u64,
    pub frame: Vec<u8>,
}

/// An answer for a page: which frame, which of its calls, and what to give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightAnswered {
    pub inst: u32,
    pub ctl: usize,
    pub ask: u64,
    pub result: Result<String, String>,
}

impl Host {
    /// Write `prop` of the Viewer as its insight does, both spellings for a view's own setting, and queue
    /// the events the write raises.
    fn insight_set(&mut self, inst: u32, ctl: usize, prop: &str, value: &str) {
        let Some(tree) = self.trees.get_mut(&inst) else { return };
        if ctl >= tree.ctls.len() {
            return;
        }
        let events = tree.set(ctl, prop, value);
        self.enqueue_requests(inst, events);
    }

    fn insight_event(&mut self, inst: u32, ctl: usize, event: &str) {
        // Queued only when the form binds a handler to it, as for any event the page raises.
        if let Some(event) = crate::insight::event_name(event) {
            self.dom_event(inst, ctl, event, Vec::new());
        }
    }

    /// The player verified version `version` of the insight `source` names, whose pages are `pages`
    /// (`(id, name)`, in order), and shows page `page` (from 0) in the Viewer `ctl`: the control reports
    /// it as the desktop's does (`Format` = `Insight`, `InsightVersion`, the pages, `Page`, `onLoaded`).
    pub fn insight_opened(&mut self, inst: u32, ctl: usize, source: &str, version: u32, pages: &[(String, String)], page: usize) {
        let Some(tree) = self.trees.get(&inst) else { return };
        if ctl >= tree.ctls.len() {
            return;
        }
        let Some(Ok(reference)) = vi::insight_reference(source) else { return };
        if let Some(layout) = vi::layout_for_new_source(source, &tree.get(ctl, "Layout")) {
            self.insight_set(inst, ctl, "Layout", layout);
        }
        self.insight_set(inst, ctl, "Progress", "100");
        self.insight_event(inst, ctl, "onLoadProgress");
        self.insight_set(inst, ctl, "Format", cobolt_forms::viewer::ViewerFormat::Insight.as_str());
        self.insight_set(inst, ctl, "LastError", "");
        self.insight_set(inst, ctl, "_LoadedSource", source);
        for p in ["View1InsightSelection", "InsightSelection"] {
            self.insight_set(inst, ctl, p, "");
        }
        let listed: Vec<String> = pages.iter().map(|(id, name)| format!("{id}\t{}", name.replace(['\t', '\n'], " "))).collect();
        self.insight_set(inst, ctl, "_InsightPages", &listed.join("\n"));
        self.insight_set(inst, ctl, "_PageCount", &pages.len().max(1).to_string());
        for p in ["View1InsightVersion", "InsightVersion"] {
            self.insight_set(inst, ctl, p, &version.to_string());
        }
        for p in ["View1Page", "Page"] {
            self.insight_set(inst, ctl, p, &(page + 1).to_string());
        }
        self.insight_frames.insert((inst, ctl), InsightFrame { shown: vi::ShownVersion { insight: reference.name.clone(), version }, pages: pages.iter().map(|(id, _)| id.clone()).collect() });
        self.insight_event(inst, ctl, "onLoaded");
    }

    /// The insight `source` could not be shown in the Viewer `ctl`: why, in `LastError`, and `onError`.
    /// Nothing of it stays: its calls in flight are answered nowhere.
    pub fn insight_failed(&mut self, inst: u32, ctl: usize, why: &str) {
        self.insight_closed(inst, ctl);
        self.insight_set(inst, ctl, "LastError", why);
        self.insight_event(inst, ctl, "onError");
    }

    /// The Viewer `ctl` no longer shows an insight (its source changed, its form closed).
    pub fn insight_closed(&mut self, inst: u32, ctl: usize) {
        self.insight_frames.remove(&(inst, ctl));
        self.insight_calls.retain(|_, c| !(c.inst == inst && c.ctl == ctl));
        self.insight_waiting.retain(|w| !(w.inst == inst && w.ctl == ctl));
    }

    /// The version the Viewer `ctl` shows, if it shows one: what every call of its page must name.
    pub fn insight_shown(&self, inst: u32, ctl: usize) -> Option<&vi::ShownVersion> {
        self.insight_frames.get(&(inst, ctl)).map(|f| &f.shown)
    }

    /// The page ids of the insight the Viewer `ctl` shows, in order (none when it shows none).
    pub fn insight_pages(&self, inst: u32, ctl: usize) -> &[String] {
        self.insight_frames.get(&(inst, ctl)).map(|f| f.pages.as_slice()).unwrap_or(&[])
    }

    /// The page of the Viewer `ctl` asked for data with `frame`, its call number `ask`: checked, then
    /// sent to the Backend as one call, or queued behind the page's calls already there. `Err` is the
    /// refusal to answer the page with; nothing was sent or queued.
    pub fn insight_call(&mut self, inst: u32, ctl: usize, ask: u64, frame: &str) -> Result<(), String> {
        let shown = self.insight_shown(inst, ctl).cloned().ok_or("this Viewer shows no insight")?;
        let call = vi::checked_frame(frame, &shown)?;
        let record: serde_json::Value = serde_json::from_str(&call.record).map_err(|e| e.to_string())?;
        // Rebuilt from what was checked: the page's own text never goes out.
        let bytes = serde_json::json!({ "program": call.program, "args": [{ "mode": "value", "json": record }], "returning": true }).to_string().into_bytes();
        if bytes.len() > self.layout.frame_size as usize {
            return Err("the page's call is larger than a call may be".into());
        }
        self.insight_waiting.push_back(InsightWaiting { inst, ctl, ask, frame: bytes });
        self.insight_send(inst, ctl);
        Ok(())
    }

    /// Send the Viewer `ctl`'s waiting calls while fewer than [`vi::CALLS_AT_ONCE`] of its calls are out.
    fn insight_send(&mut self, inst: u32, ctl: usize) {
        while self.insight_calls.values().filter(|c| c.inst == inst && c.ctl == ctl).count() < vi::CALLS_AT_ONCE {
            let Some(at) = self.insight_waiting.iter().position(|w| w.inst == inst && w.ctl == ctl) else { return };
            let Some(w) = self.insight_waiting.remove(at) else { return };
            let id = self.next_insight_id;
            self.next_insight_id = crate::insight::next_id(id);
            self.insight_calls.insert(id, InsightCall { inst, ctl, ask: w.ask });
            self.outbox.push(Outbound::Request { id, frame: w.frame });
        }
    }

    /// The Backend answered call `id` of a page: what to give which frame, or `None` when its Viewer
    /// moved on (a new source, a closed form).
    pub fn insight_answer(&mut self, id: u32, frame: Vec<u8>) -> Option<InsightAnswered> {
        let call = self.insight_calls.remove(&id)?;
        self.insight_send(call.inst, call.ctl);
        Some(InsightAnswered { inst: call.inst, ctl: call.ctl, ask: call.ask, result: crate::insight::answer_text(&frame) })
    }

    /// The page of the Viewer `ctl` posted `note` (`{"note": "page"|"selection"|"click"|"ready", …}`):
    /// the form hears it as on the desktop. A note the host does not know is ignored.
    pub fn insight_note(&mut self, inst: u32, ctl: usize, note: &serde_json::Value) {
        let Some(frame) = self.insight_frames.get(&(inst, ctl)) else { return };
        let Some(note) = vi::page_note(note) else { return };
        let Some(name) = self.trees.get(&inst).and_then(|t| t.ctls.get(ctl)).map(|c| c.name.clone()) else { return };
        for effect in vi::effects_of(&note, &name, &frame.pages.clone()) {
            match effect {
                vi::Effect::Write { prop, value, .. } => self.insight_set(inst, ctl, &prop, &value),
                vi::Effect::Event { event, .. } => self.insight_event(inst, ctl, &event),
            }
        }
    }
}
