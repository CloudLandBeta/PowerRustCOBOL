// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A Viewer showing an insight in the browser** (spec 117 T61; plan §10.6, P13).
//!
//! The player shows a published version's page in a sandboxed frame and gives it a host over a
//! `MessageChannel`. This module is the host's pure part, which the player's DOM code drives
//! (`Host::insight_*`, `host/insight.rs`):
//!
//! - the ids of the page's data calls, a range of their own, so an answer finds its frame;
//! - what an answer means to the page: the `RETURNING` group's JSON text, or why there is none.
//!
//! What a frame may ask and what a note does to the form are the desktop's own rules
//! (`cobolt_forms::viewer_insight::{checked_frame, effects_of}`), so the two hosts cannot drift.

/// Ids at or above this, and below the remote grids' ([`crate::grid::ID_BASE`]), are the data calls of
/// the insights' pages. The Authentication control's lie below this, the program module's below both.
pub const ID_BASE: u32 = 0xA000_0000;

pub fn is_insight_id(id: u32) -> bool {
    (ID_BASE..crate::grid::ID_BASE).contains(&id)
}

/// The id after `id`, kept in the range.
pub fn next_id(id: u32) -> u32 {
    let n = id.wrapping_add(1);
    if is_insight_id(n) {
        n
    } else {
        ID_BASE
    }
}

/// What a Backend's answer to a page's call gives the page: the `RETURNING` group's JSON text
/// (`INSIGHT-ANSWER`, which the page reads itself), or the error to show on the visual.
pub fn answer_text(frame: &[u8]) -> Result<String, String> {
    match crate::grid::parse_answer(frame) {
        crate::grid::Answer::Error { message, .. } => Err(if message.is_empty() { "the Backend refused the call".to_owned() } else { message }),
        crate::grid::Answer::Result(v) => match v.get("returning") {
            Some(r) if !r.is_null() => Ok(r.to_string()),
            _ => Err("the Backend's INSIGHT-SERVICE gave no answer".to_owned()),
        },
    }
}

/// The events an insight raises on its Viewer, by name (a host queues an event by a static name).
pub const EVENTS: [&str; 10] = [
    "onLoadProgress",
    "onLoaded",
    "onError",
    "onInsightVisualClick",
    "onInsightSelectionChanged",
    "onInsightPageChanged",
    "onInsightFilterChanged",
    // A question in words, answered (M10).
    "onInsightAsked",
    // `InsightRefresh` (T63).
    "onInsightVersionChanged",
    "onInsightArchived",
];

pub fn event_name(name: &str) -> Option<&'static str> {
    EVENTS.into_iter().find(|e| e.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every event the Viewer raises for an insight on the desktop is one the browser can queue.
    #[test]
    fn the_browser_knows_every_event_of_an_insight() {
        for e in cobolt_forms::viewer_insight::EVENTS {
            assert_eq!(event_name(e), Some(e));
        }
    }

    #[test]
    fn the_insight_ids_are_a_range_of_their_own() {
        assert!(is_insight_id(ID_BASE) && is_insight_id(crate::grid::ID_BASE - 1));
        assert!(!is_insight_id(ID_BASE - 1) && !is_insight_id(crate::grid::ID_BASE) && !is_insight_id(1));
        assert!(!crate::auth::https::is_auth_id(ID_BASE) && crate::auth::https::is_auth_id(ID_BASE - 1), "the Authentication control's range ends where this one starts");
        assert_eq!(next_id(crate::grid::ID_BASE - 1), ID_BASE, "it wraps inside the range");
        assert_eq!(next_id(ID_BASE), ID_BASE + 1);
    }

    #[test]
    fn an_answer_is_the_returning_groups_json_or_why_there_is_none() {
        assert_eq!(answer_text(br#"{"result":{"returning":{"IA-STATUS":"00","IA-ROWS":[]}}}"#), Ok(r#"{"IA-ROWS":[],"IA-STATUS":"00"}"#.to_owned()));
        assert_eq!(answer_text(br#"{"error":{"class":"security","code":7,"message":"Not allowed."}}"#), Err("Not allowed.".to_owned()));
        assert!(answer_text(br#"{"result":{}}"#).unwrap_err().contains("no answer"));
        assert!(answer_text(b"<html>").unwrap_err().contains("not a JSON frame"));
    }
}
