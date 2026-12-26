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
//!
//! Before the page is shown, the player asks the Backend to vouch for the version's `manifest.json`
//! ([`Host::insight_vouch`], plan P13): the web folder the files came from is not the anchor.

use super::*;
use cobolt_forms::viewer_insight as vi;

/// A Viewer of an instance that shows a verified version.
#[derive(Debug, Clone)]
pub(super) struct InsightFrame {
    pub shown: vi::ShownVersion,
    /// The insight's page ids, in order.
    pub pages: Vec<String>,
}

/// A call in flight for a Viewer's insight.
#[derive(Debug, Clone)]
pub(super) struct InsightCall {
    pub inst: u32,
    pub ctl: usize,
    pub kind: CallKind,
}

/// Who a call in flight answers.
#[derive(Debug, Clone)]
pub(super) enum CallKind {
    /// A page's data call, by the page's own number for it, which its answer carries back.
    Page { ask: u64 },
    /// The player's question about the manifest whose SHA-256 this is (P13).
    Manifest { sha256: String },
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

/// What a Backend answer is for: a page's call, or the player's question about a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsightReply {
    Page(InsightAnswered),
    /// Whether the Backend vouched for the manifest of the version the Viewer `ctl` is about to show; `Err` says why
    /// not.
    Vouched { inst: u32, ctl: usize, result: Result<(), String> },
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
    /// `asks` says whether it takes questions in words.
    #[allow(clippy::too_many_arguments)]
    pub fn insight_opened(&mut self, inst: u32, ctl: usize, source: &str, version: u32, pages: &[(String, String)], asks: bool, page: usize) {
        self.insight_show(inst, ctl, source, version, pages, asks, page, "onLoaded");
    }

    /// `InsightRefresh` found another version live for the `@Live` source the Viewer `ctl` shows (T63): the player
    /// verified it and the Backend vouched for it. The reader stays on the page they were on, by its id, when the new
    /// version has it, else on the first; the page's calls in flight are answered nowhere; `onInsightVersionChanged`,
    /// as on the desktop.
    pub fn insight_version_changed(&mut self, inst: u32, ctl: usize, source: &str, version: u32, pages: &[(String, String)], asks: bool) {
        let Some(tree) = self.trees.get(&inst) else { return };
        if ctl >= tree.ctls.len() {
            return;
        }
        let at = tree.get(ctl, "Page").trim().parse::<usize>().unwrap_or(1).max(1) - 1;
        let id = tree.get(ctl, vi::PAGES_PROP).lines().nth(at).map(|l| l.split('\t').next().unwrap_or(l).to_string());
        let page = id.and_then(|id| pages.iter().position(|(p, _)| *p == id)).unwrap_or(0);
        self.insight_closed(inst, ctl);
        self.insight_show(inst, ctl, source, version, pages, asks, page, "onInsightVersionChanged");
    }

    /// `InsightRefresh` read whether the insight the Viewer `ctl` shows is archived (T63): archived raises
    /// `onInsightArchived` once and leaves the page shown, as on the desktop; not archived clears that mark.
    pub fn insight_archived(&mut self, inst: u32, ctl: usize, archived: bool) {
        let Some(tree) = self.trees.get(&inst) else { return };
        if ctl >= tree.ctls.len() {
            return;
        }
        let marked = !tree.get(ctl, vi::ARCHIVED_PROP).trim().is_empty();
        if archived && !marked {
            self.insight_set(inst, ctl, vi::ARCHIVED_PROP, "1");
            self.insight_event(inst, ctl, "onInsightArchived");
        } else if !archived && marked {
            self.insight_set(inst, ctl, vi::ARCHIVED_PROP, "");
        }
    }

    /// `InsightRefresh` could not read the insight again: why, in `LastError`, and `onError`. What the Viewer shows
    /// stays, as on the desktop.
    pub fn insight_refresh_failed(&mut self, inst: u32, ctl: usize, why: &str) {
        self.insight_set(inst, ctl, "LastError", why);
        self.insight_event(inst, ctl, "onError");
    }

    /// Show version `version` of the insight `source` names on page `page` (from 0), and raise `event`.
    #[allow(clippy::too_many_arguments)]
    fn insight_show(&mut self, inst: u32, ctl: usize, source: &str, version: u32, pages: &[(String, String)], asks: bool, page: usize, event: &str) {
        let Some(tree) = self.trees.get(&inst) else { return };
        if ctl >= tree.ctls.len() {
            return;
        }
        let Some(Ok(reference)) = vi::insight_reference(source) else { return };
        if let Some(layout) = vi::layout_for_new_source(source, &tree.get(ctl, "Layout")) {
            self.insight_set(inst, ctl, "Layout", layout);
        }
        // A version changed by `InsightRefresh` is not a load, as on the desktop.
        if event == "onLoaded" {
            self.insight_set(inst, ctl, "Progress", "100");
            self.insight_event(inst, ctl, "onLoadProgress");
        }
        self.insight_set(inst, ctl, "Format", cobolt_forms::viewer::ViewerFormat::Insight.as_str());
        self.insight_set(inst, ctl, "LastError", "");
        self.insight_set(inst, ctl, "_LoadedSource", source);
        self.insight_set(inst, ctl, vi::ARCHIVED_PROP, "");
        for p in ["View1InsightSelection", "InsightSelection"] {
            self.insight_set(inst, ctl, p, "");
        }
        let listed: Vec<String> = pages.iter().map(|(id, name)| format!("{id}\t{}", name.replace(['\t', '\n'], " "))).collect();
        self.insight_set(inst, ctl, vi::PAGES_PROP, &listed.join("\n"));
        self.insight_set(inst, ctl, vi::TAKES_QUESTIONS_PROP, if asks { "true" } else { "false" });
        self.insight_set(inst, ctl, vi::ASK_PROP, "");
        self.insight_set(inst, ctl, "_PageCount", &pages.len().max(1).to_string());
        for p in ["View1InsightVersion", "InsightVersion"] {
            self.insight_set(inst, ctl, p, &version.to_string());
        }
        for p in ["View1Page", "Page"] {
            self.insight_set(inst, ctl, p, &(page + 1).to_string());
        }
        self.insight_frames.insert((inst, ctl), InsightFrame { shown: vi::ShownVersion { insight: reference.name.clone(), version }, pages: pages.iter().map(|(id, _)| id.clone()).collect() });
        self.insight_event(inst, ctl, event);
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
            self.insight_calls.insert(id, InsightCall { inst, ctl, kind: CallKind::Page { ask: w.ask } });
            self.outbox.push(Outbound::Request { id, frame: w.frame });
        }
    }

    /// Ask the Backend whether `sha256` is the SHA-256 of the `manifest.json` of version `version` of `insight`, which
    /// the Viewer `ctl` is about to show (P13). Its answer comes back as [`InsightReply::Vouched`]. `Err`: nothing was
    /// sent.
    pub fn insight_vouch(&mut self, inst: u32, ctl: usize, insight: &str, version: u32, sha256: &str) -> Result<(), String> {
        let bytes = vi::manifest_call(insight, version, sha256).into_bytes();
        if bytes.len() > self.layout.frame_size as usize {
            return Err("the manifest's call is larger than a call may be".into());
        }
        let id = self.next_insight_id;
        self.next_insight_id = crate::insight::next_id(id);
        self.insight_calls.insert(id, InsightCall { inst, ctl, kind: CallKind::Manifest { sha256: sha256.to_string() } });
        self.outbox.push(Outbound::Request { id, frame: bytes });
        Ok(())
    }

    /// The Backend answered call `id`: what to give which frame, or the manifest's verdict; `None` when its Viewer
    /// moved on (a new source, a closed form).
    pub fn insight_answer(&mut self, id: u32, frame: Vec<u8>) -> Option<InsightReply> {
        let call = self.insight_calls.remove(&id)?;
        let result = crate::insight::answer_text(&frame);
        Some(match call.kind {
            CallKind::Page { ask } => {
                self.insight_send(call.inst, call.ctl);
                InsightReply::Page(InsightAnswered { inst: call.inst, ctl: call.ctl, ask, result })
            }
            CallKind::Manifest { sha256 } => InsightReply::Vouched { inst: call.inst, ctl: call.ctl, result: result.and_then(|r| vi::vouched(&r, &sha256)) },
        })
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
