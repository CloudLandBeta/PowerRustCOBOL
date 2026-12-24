// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The lifecycle of spec 117 §8.2 (T6; R5, A5): every (state, action) pair against the
//! authoritative table, and `state.toml`'s hand-edit detection.

use cobolt_insight::state::{is_insight_id, promoted_from, rules, unix_seconds, utc_text, Action, Actor, Refusal, State, StateFile, DEFAULT_RETENTION_DAYS, DEVELOPMENT, PRODUCTION, TARGETS, TEST};

const ANA: Actor = Actor { who: "ana", when: "2026-12-01T09:00:00Z" };
const BRUNO: Actor = Actor { who: "bruno", when: "2026-12-02T10:00:00Z" };

/// The starting records: each state, and Edited both with and without a live version, since
/// several rules turn on it.
fn starts() -> Vec<(&'static str, StateFile)> {
    let created = StateFile::create("sales-performance-2026", &ANA);
    let edited_new = created.edit(&ANA).unwrap();
    let published = edited_new.publish(&ANA, Some("first release")).unwrap();
    let edited_live = published.edit(&BRUNO).unwrap();
    let archived = published.archive(&ANA, Some("replaced")).unwrap();
    let removed = archived.remove(&ANA, None).unwrap();
    vec![
        ("Created", created),
        ("Edited, nothing live", edited_new),
        ("Edited, v1 live", edited_live),
        ("Published, v1 live", published),
        ("Archived", archived),
        ("Removed (from Archived)", removed),
    ]
}

/// Runs `action` on `f` with the arguments the table test uses.
fn run(f: &StateFile, action: Action) -> Result<StateFile, Refusal> {
    let a = Actor { who: "ana", when: "2026-12-05T12:00:00Z" };
    match action {
        Action::Create | Action::Import => unreachable!("New Insight and Import Insight start from no insight"),
        Action::Edit => f.edit(&a),
        Action::Publish => f.publish(&a, None),
        Action::Discard => f.discard(&a),
        Action::RestoreLive => f.restore_live(&a, DEVELOPMENT, 1, None),
        Action::Archive => f.archive(&a, None),
        Action::Reactivate => f.reactivate(&a, 1, None),
        Action::Promote => f.promote(&a, TEST, 1, None),
        Action::Reopen => f.reopen(&a),
        Action::Remove => f.remove(&a, None),
        Action::Restore => f.restore(&a, DEFAULT_RETENTION_DAYS),
        Action::DeletePermanently => f.delete_permanently(&a),
    }
}

/// What the §8.2 table says: `Ok(Some(state))`, `Ok(None)` for purged, or `Err(rule)`.
fn expected(start: &str, action: Action) -> Result<Option<State>, &'static str> {
    use Action::*;
    use State::*;
    let removed = start.starts_with("Removed");
    if removed {
        return match action {
            Remove => Err(rules::REMOVE_FROM),
            Restore => Ok(Some(Archived)),
            DeletePermanently => Ok(None),
            _ => Err(rules::REMOVED_HIDDEN),
        };
    }
    let live = start.contains("v1 live");
    let state = match start {
        "Created" => Created,
        s if s.starts_with("Edited") => Edited,
        s if s.starts_with("Published") => Published,
        _ => Archived,
    };
    match (state, action) {
        (Archived, Edit) => Err(rules::EDIT_READ_ONLY),
        (_, Edit) => Ok(Some(Edited)),
        (Created | Edited, Publish) => Ok(Some(Published)),
        (_, Publish) => Err(rules::PUBLISH_FROM),
        (Edited, Discard) if live => Ok(Some(Published)),
        (Edited, Discard) => Err(rules::DISCARD_NO_LIVE),
        (_, Discard) => Err(rules::DISCARD_FROM),
        (Published | Edited, RestoreLive) if state == Published || live => Ok(Some(state)),
        (Edited, RestoreLive) => Err(rules::RESTORE_LIVE_UNKNOWN),
        (_, RestoreLive) => Err(rules::RESTORE_LIVE_FROM),
        (Published | Edited, Archive) => Ok(Some(Archived)),
        (_, Archive) => Err(rules::ARCHIVE_FROM),
        (Archived, Reactivate) => Ok(Some(Published)),
        (_, Reactivate) => Err(rules::REACTIVATE_FROM),
        (Archived, Reopen) => Ok(Some(Edited)),
        (_, Reopen) => Err(rules::REOPEN_FROM),
        (Published | Edited, Promote) if state == Published || live => Ok(Some(state)),
        (Edited, Promote) => Err(rules::PROMOTE_NOT_LIVE),
        (_, Promote) => Err(rules::PROMOTE_FROM),
        (_, Remove) if live || state == Published => Err(rules::REMOVE_LIVE),
        (_, Remove) => Ok(Some(Removed)),
        (_, Restore) => Err(rules::RESTORE_FROM),
        (_, DeletePermanently) => Err(rules::DELETE_FROM),
        (_, Create | Import) => unreachable!(),
    }
}

#[test]
fn state_every_state_and_action_pair_follows_the_table() {
    let mut allowed = 0;
    let mut refused = 0;
    let mut bad = Vec::new();
    for (name, f) in starts() {
        for action in Action::ON_AN_INSIGHT {
            let got = run(&f, action);
            let want = expected(name, action);
            let ok = match (&got, &want) {
                (Ok(next), Ok(Some(s))) => next.state == *s,
                (Ok(next), Ok(None)) => next.history.last().is_some_and(|e| e.action == Action::DeletePermanently && e.to.is_none()),
                (Err(r), Err(rule)) => r.rule == *rule && r.action == action && r.state == f.state,
                _ => false,
            };
            match &got {
                Ok(_) => allowed += 1,
                Err(_) => refused += 1,
            }
            if !ok {
                bad.push(format!("{name} + {action:?}: got {:?}, the table says {want:?}", got.as_ref().map(|g| g.state).map_err(|r| r.rule)));
            }
            // Every allowed transition is in the history, except a save on an Edited draft,
            // which is not a transition.
            if let Ok(next) = &got {
                let recorded = next.history.len() == f.history.len() + 1;
                let not_a_transition = action == Action::Edit && f.state == State::Edited;
                if recorded == not_a_transition {
                    bad.push(format!("{name} + {action:?}: history {} → {}", f.history.len(), next.history.len()));
                }
            }
        }
    }

    // The rules that need more than a state.
    let removed = starts().pop().unwrap().1;
    let by_bruno = removed.delete_permanently(&BRUNO).unwrap_err();
    assert_eq!(by_bruno.rule, rules::DELETE_OWNER);
    // Removed at 2026-12-01 09:00 UTC: 90 days end at 2027-03-01 09:00 UTC exactly.
    let late = Actor { who: "ana", when: "2027-03-01T09:00:00Z" };
    assert_eq!(removed.restore(&late, 90).unwrap_err().rule, rules::RESTORE_EXPIRED);
    let in_time = Actor { who: "ana", when: "2027-03-01T08:59:59Z" };
    assert_eq!(removed.restore(&in_time, 90).unwrap().state, State::Archived);
    let published = starts().remove(3).1;
    assert_eq!(published.restore_live(&ANA, DEVELOPMENT, 2, None).unwrap_err().rule, rules::RESTORE_LIVE_UNKNOWN);
    let refusal = published.remove(&ANA, None).unwrap_err();
    assert_eq!(refusal.to_string(), "Remove is not allowed while the insight is Published: a served insight cannot be removed: archive it first");

    println!("\n  spec 117 T6, the lifecycle of §8.2");
    println!("  pairs: {} ({} starting records × {} actions)", allowed + refused, starts().len(), Action::ON_AN_INSIGHT.len());
    println!("  allowed {allowed}, refused {refused}, each refusal naming its rule");
    println!("  plus: delete by a non-owner, restore after retention, restore to an unknown version");
    assert!(bad.is_empty(), "pairs that differ from the table:\n{}", bad.join("\n"));
    // Created 3, Edited with nothing live 4, Edited with v1 live 6, Published 4, Archived 3, Removed 2.
    assert_eq!((allowed, refused), (22, 44));
}

#[test]
fn state_publishing_numbers_versions_and_moves_the_live_pointer() {
    let f = StateFile::create("s", &ANA).edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    assert_eq!((f.last_version, f.live[DEVELOPMENT]), (1, 1));
    let f = f.edit(&ANA).unwrap().publish(&ANA, Some("Q4 numbers")).unwrap();
    assert_eq!((f.last_version, f.live[DEVELOPMENT]), (2, 2));
    // Restore v1 moves the pointer only: the state and the version count stay.
    let r = f.edit(&ANA).unwrap().restore_live(&BRUNO, DEVELOPMENT, 1, Some("rollback")).unwrap();
    assert_eq!((r.state, r.last_version, r.live[DEVELOPMENT]), (State::Edited, 2, 1));
    // Archive clears every target; reactivate v2 serves v2; numbers are never reused.
    let a = r.archive(&ANA, None).unwrap();
    assert!(a.live.is_empty());
    let back = a.reactivate(&ANA, 2, None).unwrap();
    assert_eq!((back.state, back.live[DEVELOPMENT]), (State::Published, 2));
    let next = back.edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    assert_eq!(next.last_version, 3);
    let last = next.history.last().unwrap();
    assert_eq!((last.from, last.to, last.version), (Some(State::Edited), Some(State::Published), Some(3)));
}

#[test]
fn state_the_file_round_trips_and_a_hand_edit_is_detected() {
    let f = starts().remove(2).1; // Edited, v1 live
    let text = f.to_toml();
    assert!(text.contains("hash = \"sha256:"), "{text}");
    let read = StateFile::from_toml(&text).unwrap();
    assert!(!read.edited);
    let mut same = read.file.clone();
    same.hash = None;
    assert_eq!(same, f);

    // Someone points production at a version by hand.
    let hand = text.replacen("development = 1", "development = 7", 1);
    assert_ne!(hand, text);
    let read = StateFile::from_toml(&hand).unwrap();
    assert!(read.edited, "a changed live pointer must be detected");
    println!("  hand-edited state.toml detected: live pointer changed from v1 to v7");

    // A file without a hash was not written by the IDE.
    let no_hash: String = text.lines().filter(|l| !l.starts_with("hash = ")).map(|l| format!("{l}\n")).collect();
    assert!(StateFile::from_toml(&no_hash).unwrap().edited);

    // Unknown keys and states are refused with their path.
    let e = StateFile::from_toml(&text.replacen("state = \"edited\"", "state = \"draft\"", 1)).unwrap_err();
    assert_eq!(e.path, "state", "{e}");
    let e = StateFile::from_toml(&text.replacen("[live]", "[live]\nproduction = 1\n\n[extra]\nx = 1\n\n[live2]", 1)).unwrap_err();
    assert_eq!(e.path, "extra", "{e}");
}

/// The history's times are written and read by one pair of functions, so a time written is the
/// time read back, across leap years and the turn of a century.
#[test]
fn state_times_round_trip_through_their_text() {
    for t in ["1970-01-01T00:00:00Z", "2000-02-29T23:59:59Z", "2026-12-10T14:20:00Z", "2100-03-01T00:00:00Z", "1969-12-31T23:59:59Z"] {
        let secs = unix_seconds(t).unwrap();
        assert_eq!(utc_text(secs), t);
    }
    for secs in (0..200).map(|i| i * 7_919_993_i64 - 400_000_000) {
        assert_eq!(unix_seconds(&utc_text(secs)), Some(secs), "{secs}");
    }
}

#[test]
fn state_an_insight_id_is_a_safe_folder_name() {
    for ok in ["sales-performance-2026", "a", "Q1_review"] {
        assert!(is_insight_id(ok), "{ok}");
    }
    for bad in ["", "-x", "../x", "a/b", "a b", "ünï", &"x".repeat(65)] {
        assert!(!is_insight_id(bad), "{bad}");
    }
}

/// Promote (M8, T57): a version moves Development → Test → Production one target at a time, each move recorded with
/// its target; Restore to Production moves one target's pointer, and Archive clears them all.
#[test]
fn state_a_version_is_promoted_one_target_at_a_time() {
    assert_eq!(TARGETS, [DEVELOPMENT, TEST, PRODUCTION]);
    assert_eq!((promoted_from(TEST), promoted_from(PRODUCTION), promoted_from(DEVELOPMENT), promoted_from("staging")), (Some(DEVELOPMENT), Some(TEST), None, None));
    let v1 = StateFile::create("s", &ANA).edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    // Not to Production first, not to a target that is not one, not a version Development does not serve.
    assert_eq!(v1.promote(&ANA, PRODUCTION, 1, None).unwrap_err().rule, rules::PROMOTE_NOT_LIVE);
    assert_eq!(v1.promote(&ANA, "staging", 1, None).unwrap_err().rule, rules::PROMOTE_TARGET);
    assert_eq!(v1.promote(&ANA, DEVELOPMENT, 1, None).unwrap_err().rule, rules::PROMOTE_TARGET);
    assert_eq!(v1.promote(&ANA, TEST, 2, None).unwrap_err().rule, rules::PROMOTE_NOT_LIVE);
    let tested = v1.promote(&BRUNO, TEST, 1, Some("for the pilot")).unwrap();
    assert_eq!((tested.state, tested.live[TEST], tested.live.get(PRODUCTION)), (State::Published, 1, None));
    assert_eq!(tested.promote(&ANA, TEST, 1, None).unwrap_err().rule, rules::PROMOTE_SAME, "Test already serves v1");
    let e = tested.history.last().unwrap();
    assert_eq!((e.action, e.version, e.target.as_deref(), e.reason.as_deref(), e.who.as_str()), (Action::Promote, Some(1), Some(TEST), Some("for the pilot"), "bruno"));
    // v2 goes to Development; Test keeps v1, which is what Production may take.
    let v2 = tested.edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    assert_eq!(v2.promote(&ANA, PRODUCTION, 2, None).unwrap_err().rule, rules::PROMOTE_NOT_LIVE);
    let live = v2.promote(&ANA, PRODUCTION, 1, None).unwrap();
    assert_eq!((live.live[DEVELOPMENT], live.live[TEST], live.live[PRODUCTION]), (2, 1, 1));
    // An Edited draft does not stop a promotion: the pointers move, the draft is untouched.
    let edited = live.edit(&ANA).unwrap().promote(&ANA, TEST, 2, None).unwrap();
    assert_eq!((edited.state, edited.live[TEST]), (State::Edited, 2));
    // Restore to Production names its target, and only a target.
    let back = edited.restore_live(&ANA, PRODUCTION, 1, Some("rollback")).unwrap();
    assert_eq!(back.history.last().unwrap().target.as_deref(), Some(PRODUCTION));
    assert_eq!(edited.restore_live(&ANA, "staging", 1, None).unwrap_err().rule, rules::NO_TARGET);
    // Publish names no target (it moves Development as part of its transition); Archive clears every target.
    assert_eq!(v2.history.last().unwrap().target, None);
    let archived = back.archive(&ANA, None).unwrap();
    assert!(archived.live.is_empty());
    assert_eq!(archived.promote(&ANA, TEST, 1, None).unwrap_err().rule, rules::PROMOTE_FROM);
    // The file keeps the targets and its hash; one written before M8 (no target) reads as it did.
    let read = StateFile::from_toml(&back.to_toml()).unwrap();
    assert!(!read.edited);
    assert_eq!(read.file, StateFile { hash: read.file.hash.clone(), ..back.clone() });
    let old = v1.to_toml();
    assert!(!old.contains("target"), "{old}");
    assert!(!StateFile::from_toml(&old).unwrap().edited, "a record written before M8 keeps its hash");
}

/// Import Insight (M15): a version published elsewhere starts a new insight, Published, and the numbers go on from it.
#[test]
fn state_an_imported_version_is_live_and_the_next_one_follows_it() {
    let ana = Actor { who: "ana", when: "2026-12-24T12:00:00Z" };
    let f = StateFile::import("sales", 3, &ana, "Imported");
    assert_eq!((f.state, f.last_version, f.live.get(DEVELOPMENT), f.owner.as_str()), (State::Published, 3, Some(&3), "ana"));
    assert_eq!(f.history.len(), 1);
    assert_eq!((f.history[0].action, f.history[0].from, f.history[0].version), (Action::Import, None, Some(3)));
    assert!(!StateFile::from_toml(&f.to_toml()).unwrap().edited);
    assert_eq!(f.edit(&ana).unwrap().publish(&ana, None).unwrap().last_version, 4);
}
