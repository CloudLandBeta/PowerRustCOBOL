// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! An insight's lifecycle (spec 117 §8; R5, A5) and its record, `insights/<id>/state.toml`.
//!
//! **States**: Created, Edited, Published, Archived and Removed. The state belongs to the insight
//! as a whole; the **live pointer** says which version each deployment target serves, beside it
//! (*Edited · live v3*). Phase 1 has the Development target only (plan D5); the pointer is a map
//! by target so Test and Production need no new format.
//!
//! **Transitions**: one function per action of the §8.2 table on [`StateFile`]. Each returns the
//! new record, with the transition added to its history, or a [`Refusal`] naming the rule. The
//! functions only decide and record; publishing files, resetting the draft and moving
//! deployments are the callers' work (T7, T26), done after the transition is allowed.
//!
//! **Hand edits.** Only the IDE (and the MCP tools, through it) writes `state.toml`. The file
//! carries a SHA-256 of its own content (every key but `hash`, in canonical form), so Check can
//! report an edit made by hand ([`StateFile::from_toml`] returns it as [`Read::edited`]).
//!
//! ```toml
//! format = 1
//! id = "sales-performance-2026"
//! owner = "ana"
//! state = "edited"
//! last_version = 3
//! hash = "sha256:…"
//!
//! [live]
//! development = 3
//!
//! [[history]]
//! who = "ana"
//! when = "2026-12-03T14:20:00Z"
//! action = "publish"
//! from = "edited"
//! to = "published"
//! version = 3
//! ```

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::toml_file;
use crate::model::ModelError;

/// The one format of `state.toml` this version reads.
pub const STATE_FORMAT: u32 = 1;

/// The Phase 1 deployment target (plan D5).
pub const DEVELOPMENT: &str = "development";

/// The Test target (M8, T57): a version reaches it only by Promote, from Development.
pub const TEST: &str = "test";

/// The Production target (M8, T57): a version reaches it only by Promote, from Test.
pub const PRODUCTION: &str = "production";

/// Every target, in the order a version is promoted through them.
pub const TARGETS: [&str; 3] = [DEVELOPMENT, TEST, PRODUCTION];

/// The target a version is promoted from to reach `target`: Development for Test, Test for Production; `None` for
/// Development (a version reaches it by Publish) and for a name that is no target.
pub fn promoted_from(target: &str) -> Option<&'static str> {
    match target {
        TEST => Some(DEVELOPMENT),
        PRODUCTION => Some(TEST),
        _ => None,
    }
}

/// How long a Removed insight can be restored, unless the manifest says otherwise (§3.2).
pub const DEFAULT_RETENTION_DAYS: u32 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// New; never published.
    Created,
    /// The draft has changes that are not published. A live version, if any, is served unchanged.
    Edited,
    /// A live version exists and the draft has no changes since the last publish.
    Published,
    /// Withdrawn from production; the draft is read-only.
    Archived,
    /// Deleted, restorable for the retention period.
    Removed,
}

impl State {
    pub const ALL: [State; 5] = [State::Created, State::Edited, State::Published, State::Archived, State::Removed];

    pub fn word(self) -> &'static str {
        match self {
            State::Created => "Created",
            State::Edited => "Edited",
            State::Published => "Published",
            State::Archived => "Archived",
            State::Removed => "Removed",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// The actions of the §8.2 table, as recorded in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// New Insight.
    Create,
    /// Import Insight: a version published elsewhere, installed as a new insight (§9.4).
    Import,
    /// A saved change to the draft (the first one, or one after a publish).
    Edit,
    Publish,
    /// Discard Draft Changes.
    Discard,
    /// Restore to Production (vN): the live pointer only.
    RestoreLive,
    Archive,
    /// Reactivate (vN).
    Reactivate,
    /// Promote (vN) to the next target: Development to Test, Test to Production (M8, T57).
    Promote,
    /// Reopen for Editing.
    Reopen,
    Remove,
    /// Restore a Removed insight.
    Restore,
    DeletePermanently,
}

impl Action {
    /// Every action that starts from an existing insight (all but [`Action::Create`] and [`Action::Import`]).
    pub const ON_AN_INSIGHT: [Action; 11] = [
        Action::Edit,
        Action::Publish,
        Action::Discard,
        Action::RestoreLive,
        Action::Archive,
        Action::Reactivate,
        Action::Promote,
        Action::Reopen,
        Action::Remove,
        Action::Restore,
        Action::DeletePermanently,
    ];

    /// The command's name, as the IDE's menus say it.
    pub fn label(self) -> &'static str {
        match self {
            Action::Create => "New Insight",
            Action::Import => "Import Insight",
            Action::Edit => "Save a change",
            Action::Publish => "Publish",
            Action::Discard => "Discard Draft Changes",
            Action::RestoreLive => "Restore to Production",
            Action::Archive => "Archive",
            Action::Reactivate => "Reactivate",
            Action::Promote => "Promote",
            Action::Reopen => "Reopen for Editing",
            Action::Remove => "Remove",
            Action::Restore => "Restore",
            Action::DeletePermanently => "Delete Permanently",
        }
    }
}

/// One transition, as `state.toml` keeps it (§8.2: who, when, from, to, version and reason).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub who: String,
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub when: String,
    pub action: Action,
    /// Unset for [`Action::Create`] and [`Action::Import`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<State>,
    /// Unset when the insight is purged ([`Action::DeletePermanently`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The target whose live pointer the action moved, for Promote and Restore to Production; unset for an action that
    /// moves Development as part of its transition (Publish, Reactivate) or no pointer at all. Unset in a file written
    /// before M8, which keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `state.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateFile {
    pub format: u32,
    /// The insight's id.
    pub id: String,
    /// Who created it: the one person who may delete it permanently (§8.2).
    pub owner: String,
    pub state: State,
    /// The highest version number ever published. Numbers are never reused (§9.2).
    #[serde(default)]
    pub last_version: u32,
    /// The version each target serves; a target that serves nothing is absent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live: BTreeMap<String, u32>,
    /// While Removed: the state to restore to, and when it was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_from: Option<State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Entry>,
    /// `sha256:` and the hex digest of every other key, in canonical form. Written by
    /// [`StateFile::to_toml`]; unset in memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// Why a transition is not allowed: the action, the state it was tried in, and the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub action: Action,
    pub state: State,
    pub rule: &'static str,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not allowed while the insight is {}: {}", self.action.label(), self.state, self.rule)
    }
}

impl std::error::Error for Refusal {}

/// Who does it and when, for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor<'a> {
    pub who: &'a str,
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub when: &'a str,
}

/// A `state.toml` as read: the record, and whether its hash says it was edited by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub file: StateFile,
    /// True when the stored hash is missing or differs from the content (Check reports it).
    pub edited: bool,
}

/// The rules of §8.2, as refusals quote them.
pub mod rules {
    pub const EDIT_READ_ONLY: &str = "an archived insight's draft is read-only; reopen it for editing first";
    pub const PUBLISH_FROM: &str = "only a Created or Edited insight is published; a Published one has no changes to publish";
    pub const DISCARD_FROM: &str = "only an Edited insight has draft changes to discard";
    pub const DISCARD_NO_LIVE: &str = "discarding resets the draft to the live version, and nothing is live";
    pub const RESTORE_LIVE_FROM: &str = "only a Published or Edited insight has a live pointer to move";
    pub const RESTORE_LIVE_UNKNOWN: &str = "that version was never published";
    pub const ARCHIVE_FROM: &str = "only a Published or Edited insight can be archived";
    pub const REACTIVATE_FROM: &str = "only an Archived insight is reactivated";
    pub const REOPEN_FROM: &str = "only an Archived insight is reopened for editing";
    pub const REMOVE_LIVE: &str = "a served insight cannot be removed: archive it first";
    pub const REMOVE_FROM: &str = "a Removed insight is already removed";
    pub const RESTORE_FROM: &str = "only a Removed insight is restored";
    pub const RESTORE_EXPIRED: &str = "the retention period has passed";
    pub const DELETE_FROM: &str = "only a Removed insight can be deleted permanently";
    pub const DELETE_OWNER: &str = "only the insight's owner can delete it permanently";
    pub const REMOVED_HIDDEN: &str = "a Removed insight is hidden; restore it first";
    pub const UNKNOWN_VERSION: &str = "that version was never published";
    pub const PROMOTE_FROM: &str = "only a Published or Edited insight has a live version to promote";
    pub const PROMOTE_TARGET: &str = "a version is promoted to Test or to Production";
    pub const PROMOTE_NOT_LIVE: &str = "a version is promoted from the target before it: it must be live on Development to reach Test, and on Test to reach Production";
    pub const PROMOTE_SAME: &str = "that version is already live on that target";
    pub const NO_TARGET: &str = "the targets are Development, Test and Production";
}

impl StateFile {
    /// New Insight: Created, owned by `actor.who`.
    pub fn create(id: &str, actor: &Actor) -> StateFile {
        let mut f = StateFile {
            format: STATE_FORMAT,
            id: id.to_string(),
            owner: actor.who.to_string(),
            state: State::Created,
            last_version: 0,
            live: BTreeMap::new(),
            removed_from: None,
            removed_at: None,
            history: Vec::new(),
            hash: None,
        };
        f.record(actor, Action::Create, None, Some(State::Created), None, None);
        f
    }

    /// Import Insight: a new insight whose version `version` was published elsewhere. Published, owned by `actor.who`,
    /// that version live on Development; the next one published here is `version + 1`.
    pub fn import(id: &str, version: u32, actor: &Actor, reason: &str) -> StateFile {
        let mut f = StateFile { state: State::Published, last_version: version, history: Vec::new(), ..StateFile::create(id, actor) };
        f.live.insert(DEVELOPMENT.to_string(), version);
        f.record(actor, Action::Import, None, Some(State::Published), Some(version), Some(reason));
        f
    }

    /// Is any version served on any target?
    pub fn is_live(&self) -> bool {
        !self.live.is_empty()
    }

    /// A saved change to the draft. Created and Published become Edited; Edited stays Edited.
    pub fn edit(&self, actor: &Actor) -> Result<StateFile, Refusal> {
        let to = match self.state {
            State::Created | State::Published => State::Edited,
            State::Edited => return Ok(self.clone()), // not a transition; not recorded
            State::Archived => return Err(self.refuse(Action::Edit, rules::EDIT_READ_ONLY)),
            State::Removed => return Err(self.refuse(Action::Edit, rules::REMOVED_HIDDEN)),
        };
        Ok(self.go(actor, Action::Edit, to, None, None))
    }

    /// Publish: the next version goes live on Development (Phase 1). Validation has passed and
    /// the version's folder is written by the caller (§9.1); this allots its number.
    pub fn publish(&self, actor: &Actor, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Created | State::Edited => {}
            State::Removed => return Err(self.refuse(Action::Publish, rules::REMOVED_HIDDEN)),
            _ => return Err(self.refuse(Action::Publish, rules::PUBLISH_FROM)),
        }
        let v = self.last_version + 1;
        let mut f = self.go(actor, Action::Publish, State::Published, Some(v), reason);
        f.last_version = v;
        f.live.insert(DEVELOPMENT.to_string(), v);
        Ok(f)
    }

    /// Discard Draft Changes: Edited with a live version becomes Published; the caller resets
    /// the draft to the live version.
    pub fn discard(&self, actor: &Actor) -> Result<StateFile, Refusal> {
        match self.state {
            State::Edited if self.is_live() => {
                let v = self.live.get(DEVELOPMENT).copied();
                Ok(self.go(actor, Action::Discard, State::Published, v, None))
            }
            State::Edited => Err(self.refuse(Action::Discard, rules::DISCARD_NO_LIVE)),
            State::Removed => Err(self.refuse(Action::Discard, rules::REMOVED_HIDDEN)),
            _ => Err(self.refuse(Action::Discard, rules::DISCARD_FROM)),
        }
    }

    /// Restore to Production (vN): moves the live pointer of `target` only; the state and the
    /// draft are unchanged (§9.3).
    pub fn restore_live(&self, actor: &Actor, target: &str, version: u32, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Published | State::Edited => {}
            State::Removed => return Err(self.refuse(Action::RestoreLive, rules::REMOVED_HIDDEN)),
            _ => return Err(self.refuse(Action::RestoreLive, rules::RESTORE_LIVE_FROM)),
        }
        if version == 0 || version > self.last_version {
            return Err(self.refuse(Action::RestoreLive, rules::RESTORE_LIVE_UNKNOWN));
        }
        if !TARGETS.contains(&target) {
            return Err(self.refuse(Action::RestoreLive, rules::NO_TARGET));
        }
        let mut f = self.go(actor, Action::RestoreLive, self.state, Some(version), reason);
        f.live.insert(target.to_string(), version);
        f.mark_target(target);
        Ok(f)
    }

    /// Promote (vN) to `target`: the version live on the target before it (Development for Test, Test for Production)
    /// goes live on `target` too. The state and the draft are unchanged; the caller checks the version's files first
    /// and, for Production, the role `publish_requires_role` names (M8, T57).
    pub fn promote(&self, actor: &Actor, target: &str, version: u32, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Published | State::Edited => {}
            State::Removed => return Err(self.refuse(Action::Promote, rules::REMOVED_HIDDEN)),
            _ => return Err(self.refuse(Action::Promote, rules::PROMOTE_FROM)),
        }
        let Some(from) = promoted_from(target) else { return Err(self.refuse(Action::Promote, rules::PROMOTE_TARGET)) };
        if self.live.get(from) != Some(&version) {
            return Err(self.refuse(Action::Promote, rules::PROMOTE_NOT_LIVE));
        }
        if self.live.get(target) == Some(&version) {
            return Err(self.refuse(Action::Promote, rules::PROMOTE_SAME));
        }
        let mut f = self.go(actor, Action::Promote, self.state, Some(version), reason);
        f.live.insert(target.to_string(), version);
        f.mark_target(target);
        Ok(f)
    }

    /// Archive: clears the live pointer on every target; the draft becomes read-only.
    pub fn archive(&self, actor: &Actor, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Published | State::Edited => {}
            State::Removed => return Err(self.refuse(Action::Archive, rules::REMOVED_HIDDEN)),
            _ => return Err(self.refuse(Action::Archive, rules::ARCHIVE_FROM)),
        }
        let mut f = self.go(actor, Action::Archive, State::Archived, None, reason);
        f.live.clear();
        Ok(f)
    }

    /// Reactivate (vN): vN goes live on Development; the caller resets the draft to vN.
    pub fn reactivate(&self, actor: &Actor, version: u32, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Archived => {}
            State::Removed => return Err(self.refuse(Action::Reactivate, rules::REMOVED_HIDDEN)),
            _ => return Err(self.refuse(Action::Reactivate, rules::REACTIVATE_FROM)),
        }
        if version == 0 || version > self.last_version {
            return Err(self.refuse(Action::Reactivate, rules::UNKNOWN_VERSION));
        }
        let mut f = self.go(actor, Action::Reactivate, State::Published, Some(version), reason);
        f.live.insert(DEVELOPMENT.to_string(), version);
        Ok(f)
    }

    /// Reopen for Editing: Archived becomes Edited; nothing is served until the next publish.
    pub fn reopen(&self, actor: &Actor) -> Result<StateFile, Refusal> {
        match self.state {
            State::Archived => Ok(self.go(actor, Action::Reopen, State::Edited, None, None)),
            State::Removed => Err(self.refuse(Action::Reopen, rules::REMOVED_HIDDEN)),
            _ => Err(self.refuse(Action::Reopen, rules::REOPEN_FROM)),
        }
    }

    /// Remove: Created, Edited with no live version, or Archived becomes Removed.
    pub fn remove(&self, actor: &Actor, reason: Option<&str>) -> Result<StateFile, Refusal> {
        match self.state {
            State::Removed => return Err(self.refuse(Action::Remove, rules::REMOVE_FROM)),
            _ if self.is_live() => return Err(self.refuse(Action::Remove, rules::REMOVE_LIVE)),
            State::Created | State::Edited | State::Archived => {}
            // Published always has a live version; kept for a hand-edited file that says otherwise.
            State::Published => return Err(self.refuse(Action::Remove, rules::REMOVE_LIVE)),
        }
        let mut f = self.go(actor, Action::Remove, State::Removed, None, reason);
        f.removed_from = Some(self.state);
        f.removed_at = Some(actor.when.to_string());
        Ok(f)
    }

    /// Restore: a Removed insight returns to the state it was removed from, within
    /// `retention_days` of its removal.
    pub fn restore(&self, actor: &Actor, retention_days: u32) -> Result<StateFile, Refusal> {
        if self.state != State::Removed {
            return Err(self.refuse(Action::Restore, rules::RESTORE_FROM));
        }
        if self.retention_passed(actor.when, retention_days) {
            return Err(self.refuse(Action::Restore, rules::RESTORE_EXPIRED));
        }
        let to = self.removed_from.unwrap_or(State::Edited);
        let mut f = self.go(actor, Action::Restore, to, None, None);
        f.removed_from = None;
        f.removed_at = None;
        Ok(f)
    }

    /// Delete Permanently: allowed for a Removed insight, by its owner. Returns the last record,
    /// to be sent to the audit log before the caller purges the folder.
    pub fn delete_permanently(&self, actor: &Actor) -> Result<StateFile, Refusal> {
        if self.state != State::Removed {
            return Err(self.refuse(Action::DeletePermanently, rules::DELETE_FROM));
        }
        if actor.who != self.owner {
            return Err(self.refuse(Action::DeletePermanently, rules::DELETE_OWNER));
        }
        let mut f = self.clone();
        f.record(actor, Action::DeletePermanently, Some(State::Removed), None, None, None);
        Ok(f)
    }

    /// Whether `retention_days` have passed since removal, at `now`. An unreadable time counts as
    /// not passed, so a bad clock never destroys the chance to restore.
    pub fn retention_passed(&self, now: &str, retention_days: u32) -> bool {
        match (self.removed_at.as_deref().and_then(unix_seconds), unix_seconds(now)) {
            (Some(at), Some(now)) => now >= at + i64::from(retention_days) * 86_400,
            _ => false,
        }
    }

    /// Names the target the last recorded action moved.
    fn mark_target(&mut self, target: &str) {
        if let Some(e) = self.history.last_mut() {
            e.target = Some(target.to_string());
        }
    }

    fn refuse(&self, action: Action, rule: &'static str) -> Refusal {
        Refusal { action, state: self.state, rule }
    }

    fn go(&self, actor: &Actor, action: Action, to: State, version: Option<u32>, reason: Option<&str>) -> StateFile {
        let mut f = self.clone();
        f.state = to;
        f.record(actor, action, Some(self.state), Some(to), version, reason);
        f
    }

    fn record(&mut self, actor: &Actor, action: Action, from: Option<State>, to: Option<State>, version: Option<u32>, reason: Option<&str>) {
        self.hash = None;
        self.history.push(Entry {
            who: actor.who.to_string(),
            when: actor.when.to_string(),
            action,
            from,
            to,
            version,
            target: None,
            reason: reason.map(str::to_string),
        });
    }

    /// Reads a `state.toml`. A file that is not valid is an error naming the key; a valid file
    /// whose hash does not match is returned with [`Read::edited`] set.
    pub fn from_toml(text: &str) -> Result<Read, ModelError> {
        let file: StateFile = toml_file::read(text, STATE_FORMAT)?;
        let edited = file.hash.as_deref() != Some(file.content_hash().as_str());
        Ok(Read { file, edited })
    }

    /// The file's text, with its hash.
    pub fn to_toml(&self) -> String {
        let mut f = self.clone();
        f.hash = Some(self.content_hash());
        toml::to_string(&f).expect("a state file serialises to TOML")
    }

    /// `sha256:` and the hex digest of the canonical TOML of every key but `hash`.
    pub fn content_hash(&self) -> String {
        let mut f = self.clone();
        f.hash = None;
        let text = toml::to_string(&f).expect("a state file serialises to TOML");
        let digest = Sha256::digest(text.as_bytes());
        let mut out = String::from("sha256:");
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}

/// Is `id` an insight's id, safe as a folder name: 1 to 64 letters, digits, `-` and `_`, not
/// starting with `-`. The Backend refuses any other (`service`), and the IDE never writes one.
pub fn is_insight_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Seconds since 1970-01-01 as `YYYY-MM-DDTHH:MM:SSZ`, the inverse of [`unix_seconds`].
pub fn utc_text(unix: i64) -> String {
    let (days, secs) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// Now, as the history writes it.
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    utc_text(secs)
}

/// `YYYY-MM-DDTHH:MM:SSZ` as seconds since 1970-01-01, or None when it is not that shape.
pub fn unix_seconds(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'Z' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + s)
}
