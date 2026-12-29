// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Notes on an insight** (spec 117 M10): what its readers write to each other about a page, a visual or a value of one.
//!
//! A note belongs to the **insight**, not to a version: a new version shows the notes written on the ones before, and
//! each says the version it was written on. The Backend keeps them, in one file per insight ([`file_of`]), and answers
//! them through INSIGHT-SERVICE ([`NOTES_VISUAL`]), so every engine and every host has them the same way.
//!
//! - An insight takes notes only when its version says so (`notes = true` in the insight, off unless its developer
//!   turns it on). A Viewer's `InsightAllowNotes` decides whether that Viewer shows them; the Backend decides who may.
//! - **Everyone who may open the insight reads its notes**, and the page says so where one is written: what a person
//!   writes is not data a policy can filter. The one exception is a note pinned to a value of a field the reader's
//!   policies hide, which is as if it were not there, with its answers.
//! - Anyone who reads them may answer one, resolve it or open it again. Only its author deletes a note (and the server's
//!   operator, `insight notes`).
//! - `@name` mentions a person: the note comes back marked for the reader it names. Nobody is told in any other way.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `IQ-VISUAL` of a **notes** request; `IQ-FILTERS` is a [`NotesAsk`].
pub const NOTES_VISUAL: &str = "@notes";
/// The longest note, in characters.
pub const MAX_TEXT: usize = 2_000;
/// The most notes an insight keeps. A full one refuses the next, saying so: none is ever dropped to make room.
pub const MAX_NOTES: usize = 1_000;
/// The bytes of notes one answer carries; the newest ones when there are more, and it says so.
const MAX_ANSWER: usize = 200_000;
/// The longest value a note can be pinned to.
const MAX_VALUE: usize = 256;
const FORMAT: u32 = 1;

/// The value of a visual a note is about: the field of its axis, and the value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub field: String,
    pub value: String,
}

/// What a page asks of the notes, as `IQ-FILTERS` holds it. Every request answers the notes as they are after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum NotesAsk {
    List {},
    /// A note on the insight (no page), a page, a visual of it or a value of the visual; or an answer to a note, which is
    /// where that note is.
    Add {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        page: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        visual: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<Point>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<u64>,
        text: String,
    },
    Resolve { id: u64 },
    Reopen { id: u64 },
    Delete { id: u64 },
}

impl NotesAsk {
    /// Read `IQ-FILTERS` of a notes request, and hold it to the limits.
    pub fn from_json(text: &str) -> Result<NotesAsk, String> {
        let ask: NotesAsk = serde_json::from_str(text).map_err(|e| format!("A notes request sends {{\"do\": …}}: {e}"))?;
        if let NotesAsk::Add { page, visual, point, reply_to, text } = &ask {
            if text.trim().is_empty() {
                return Err("Write something in the note.".into());
            }
            if text.chars().count() > MAX_TEXT {
                return Err(format!("A note holds {MAX_TEXT} characters at most."));
            }
            if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
                return Err("A note is plain text.".into());
            }
            if point.as_ref().is_some_and(|p| p.field.is_empty() || p.field.len() > 64 || p.value.chars().count() > MAX_VALUE) {
                return Err("A note is pinned to a field and one of its values.".into());
            }
            if (point.is_some() && visual.is_empty()) || (!visual.is_empty() && page.is_empty()) {
                return Err("A note names its page, then the visual, then the value.".into());
            }
            if reply_to.is_some() && !(page.is_empty() && visual.is_empty()) {
                return Err("An answer is where the note it answers is.".into());
            }
        }
        Ok(ask)
    }

    /// The note it is about, for one that answers, resolves or deletes one.
    pub fn target(&self) -> Option<u64> {
        match self {
            NotesAsk::List {} => None,
            NotesAsk::Add { reply_to, .. } => *reply_to,
            NotesAsk::Resolve { id } | NotesAsk::Reopen { id } | NotesAsk::Delete { id } => Some(*id),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a notes request is always JSON")
    }
}

/// Who asks: the identity the Backend read from the token, never something the page sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// The provider's id of the person, which owns the notes they write.
    pub id: String,
    /// The name the others see.
    pub name: String,
    /// What `@…` calls them, in small letters.
    pub handles: Vec<String>,
}

impl Person {
    /// The person `claim` names; `None` for a call that names nobody.
    pub fn from_claims(claim: &dyn Fn(&str) -> String) -> Option<Person> {
        let get = |c: &str| claim(c).trim().to_string();
        let first = |names: &[&str]| names.iter().map(|c| get(c)).find(|v| !v.is_empty()).unwrap_or_default();
        let id = first(&["sub", "email", "preferred_username"]);
        if id.is_empty() {
            return None;
        }
        let email = get("email");
        let name = first(&["name", "preferred_username", "email", "sub"]);
        let mut handles: Vec<String> = [email.clone(), email.split('@').next().unwrap_or_default().to_string(), get("preferred_username"), get("cognito:username")]
            .into_iter()
            .chain([name.split_whitespace().collect::<Vec<_>>().join("."), name.split_whitespace().collect::<String>()])
            .map(|h| h.to_lowercase())
            .filter(|h| !h.is_empty() && h.chars().all(handle_char))
            .collect();
        handles.sort();
        handles.dedup();
        Some(Person { id, name, handles })
    }
}

/// A character of the word after `@`.
fn handle_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '@')
}

/// The people `text` mentions, in small letters: each word after an `@` that begins one.
pub fn mentions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut before = ' ';
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '@' && !handle_char(before) {
            let word: String = rest[1..].chars().take_while(|c| handle_char(*c)).collect();
            let name = word.trim_end_matches(['.', '-', '@']).to_lowercase();
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
            before = '@';
            rest = &rest[1 + word.len()..];
            continue;
        }
        before = c;
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A note as the Backend keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    /// `YYYY-MM-DDTHH:MM:SSZ`.
    pub at: String,
    /// The version it was written on: a number, or `draft`.
    pub version: String,
    /// The author's id with the identity provider; never sent to a page.
    pub author: String,
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub visual: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<u64>,
    /// Empty for a deleted note that others answered.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<Resolved>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    pub by: String,
    pub at: String,
}

/// An insight's notes, as its file holds them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    pub format: u32,
    /// The id the next note takes: one is never used twice.
    pub next: u64,
    pub notes: Vec<Note>,
}

impl Default for Notes {
    fn default() -> Self {
        Notes { format: FORMAT, next: 1, notes: Vec::new() }
    }
}

/// The columns of the table a notes request answers, one row a note, the newest first. `mine` and `me` are `1` for the
/// reader's own notes and for the ones that mention them.
pub const COLUMNS: [&str; 15] = ["id", "at", "version", "by", "mine", "me", "page", "visual", "field", "value", "reply_to", "text", "resolved_by", "resolved_at", "deleted"];

impl Notes {
    pub fn from_json(text: &str) -> Result<Notes, String> {
        let n: Notes = serde_json::from_str(text).map_err(|e| format!("the notes cannot be read: {e}"))?;
        if n.format != FORMAT {
            return Err(format!("the notes are format {}, and this version reads {FORMAT}", n.format));
        }
        Ok(n)
    }

    fn find(&mut self, id: u64) -> Result<&mut Note, String> {
        self.notes.iter_mut().find(|n| n.id == id && !n.gone()).ok_or_else(|| "That note is no longer there.".to_string())
    }

    /// Do what `who` asks, on `version`, at `now`. `true` when the notes changed.
    pub fn apply(&mut self, ask: &NotesAsk, who: &Person, version: &str, now: &str) -> Result<bool, String> {
        match ask {
            NotesAsk::List {} => return Ok(false),
            NotesAsk::Add { page, visual, point, reply_to, text } => {
                if self.notes.len() >= MAX_NOTES {
                    return Err(format!("This insight holds {MAX_NOTES} notes, the most it can. Delete some first."));
                }
                let mut note = Note {
                    id: self.next,
                    at: now.to_string(),
                    version: version.to_string(),
                    author: who.id.clone(),
                    by: who.name.clone(),
                    page: page.clone(),
                    visual: visual.clone(),
                    point: point.clone(),
                    reply_to: None,
                    text: text.trim().to_string(),
                    resolved: None,
                };
                if let Some(id) = reply_to {
                    // An answer to an answer is one more answer to the note.
                    let answered = self.find(*id)?.clone();
                    let root = answered.reply_to.unwrap_or(answered.id);
                    let at = self.notes.iter().find(|n| n.id == root).cloned().unwrap_or(answered);
                    (note.page, note.visual, note.point, note.reply_to) = (at.page, at.visual, at.point, Some(root));
                }
                self.next += 1;
                self.notes.push(note);
            }
            NotesAsk::Resolve { id } | NotesAsk::Reopen { id } => {
                let done = matches!(ask, NotesAsk::Resolve { .. }).then(|| Resolved { by: who.name.clone(), at: now.to_string() });
                // The whole conversation is resolved, from any of its notes.
                let id = self.find(*id).map(|n| n.reply_to.unwrap_or(n.id))?;
                let root = self.notes.iter_mut().find(|n| n.id == id).ok_or("That note is no longer there.")?;
                if root.resolved.is_some() == done.is_some() {
                    return Ok(false);
                }
                root.resolved = done;
            }
            NotesAsk::Delete { id } => {
                if self.find(*id)?.author != who.id {
                    return Err("Only the person who wrote a note deletes it.".into());
                }
                self.delete(*id)?;
            }
        }
        Ok(true)
    }

    /// Delete a note, whoever wrote it. Its text goes; a note others answered keeps its place, saying it was deleted,
    /// until its last answer goes.
    pub fn delete(&mut self, id: u64) -> Result<(), String> {
        let note = self.find(id)?;
        let root = note.reply_to;
        (note.text, note.by, note.author) = Default::default();
        let answered = |all: &[Note], id: u64| all.iter().any(|n| n.reply_to == Some(id));
        if !answered(&self.notes, id) {
            self.notes.retain(|n| n.id != id);
        }
        if let Some(root) = root {
            if !answered(&self.notes, root) {
                self.notes.retain(|n| n.id != root || !n.gone());
            }
        }
        Ok(())
    }

    /// The table a page is answered, the newest note first, and whether older ones did not fit.
    pub fn table(&self, reader: &Person) -> (crate::exec::Table, bool) {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let yes = |b: bool| b.then(|| "1".to_string());
        let mut rows: Vec<Vec<Option<String>>> = Vec::new();
        let mut size = 0;
        for n in self.notes.iter().rev() {
            let named = mentions(&n.text);
            let row = vec![
                Some(n.id.to_string()),
                some(&n.at),
                some(&n.version),
                some(&n.by),
                yes(!n.gone() && n.author == reader.id),
                yes(reader.handles.iter().any(|h| named.contains(h))),
                some(&n.page),
                some(&n.visual),
                n.point.as_ref().map(|p| p.field.clone()),
                n.point.as_ref().map(|p| p.value.clone()),
                n.reply_to.map(|r| r.to_string()),
                some(&n.text),
                n.resolved.as_ref().map(|r| r.by.clone()),
                n.resolved.as_ref().map(|r| r.at.clone()),
                yes(n.gone()),
            ];
            size += row.iter().map(|c| c.as_ref().map_or(4, |t| serde_json::to_string(t).map_or(t.len(), |j| j.len())) + 1).sum::<usize>() + 3;
            if size > MAX_ANSWER {
                return (table(rows), true);
            }
            rows.push(row);
        }
        (table(rows), false)
    }
}

fn table(rows: Vec<Vec<Option<String>>>) -> crate::exec::Table {
    crate::exec::Table { columns: COLUMNS.iter().map(|c| crate::exec::OutColumn { name: c.to_string(), numeric: false }).collect(), rows, totals: Vec::new() }
}

impl Note {
    /// Deleted, and kept for the notes that answer it.
    pub fn gone(&self) -> bool {
        self.author.is_empty()
    }
}

/// Where the notes of the insight `id` are under a Backend's folder `root`. A server keeps them with the application's
/// records (`data/`), which an update of the installation keeps; a project, beside its draft, for development only.
pub fn file_of(root: &Path, id: &str, development: bool) -> PathBuf {
    if development {
        root.join("insights").join(id).join("notes").join("notes.json")
    } else {
        root.join("data").join("insights").join("notes").join(format!("{id}.json"))
    }
}

/// The notes in `file`; none when there is no file.
pub fn read(file: &Path) -> Result<Notes, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Notes::from_json(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Notes::default()),
        Err(e) => Err(format!("the notes cannot be read: {e}")),
    }
}

/// Change the notes in `file` with `change`. `change` answers whether it changed them.
pub fn update<T>(file: &Path, change: impl FnOnce(&mut Notes) -> Result<(bool, T), String>) -> Result<T, String> {
    update_file(file, "the notes", read, change)
}

/// Change what `file` keeps (`what`, for the person told of an error), one change at a time: a lock file keeps out the
/// other calls of this Backend and the operator's command, and the new file takes the old one's place whole. `change`
/// answers whether it changed it.
pub(crate) fn update_file<K: Serialize, T>(file: &Path, what: &str, read: fn(&Path) -> Result<K, String>, change: impl FnOnce(&mut K) -> Result<(bool, T), String>) -> Result<T, String> {
    let cannot = |e: std::io::Error| format!("{what} cannot be written: {e}");
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new("."))).map_err(cannot)?;
    let lock = file.with_extension("lock");
    // One another user made (the operator's command) can be read, and so locked, though not written.
    let lock = std::fs::File::open(&lock).or_else(|_| std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock)).map_err(cannot)?;
    lock.lock().map_err(cannot)?;
    let mut kept = read(file)?;
    let (changed, out) = change(&mut kept)?;
    if changed {
        let part = file.with_extension("part");
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::File::create(&part)?;
            f.write_all(serde_json::to_string_pretty(&kept)?.as_bytes())?;
            f.sync_all()?;
            // The operator's command may run as another user than the Backend, which must read what it wrote.
            if let Ok(was) = std::fs::metadata(file) {
                std::fs::set_permissions(&part, was.permissions())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let _ = std::os::unix::fs::chown(&part, Some(was.uid()), Some(was.gid()));
                }
            }
            std::fs::rename(&part, file)
        };
        write().map_err(cannot)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, name: &str, email: &str) -> Person {
        let (id, name, email) = (id.to_string(), name.to_string(), email.to_string());
        Person::from_claims(&move |c| match c { "sub" => id.clone(), "name" => name.clone(), "email" => email.clone(), _ => String::new() }).unwrap()
    }

    fn add(text: &str) -> NotesAsk {
        NotesAsk::from_json(&serde_json::json!({ "do": "add", "page": "p", "visual": "v", "point": { "field": "region", "value": "North" }, "text": text }).to_string()).unwrap()
    }

    const NOW: &str = "2026-12-24T18:00:00Z";

    #[test]
    fn a_request_is_one_of_five_and_holds_to_the_limits() {
        for ok in [r#"{"do":"list"}"#, r#"{"do":"resolve","id":3}"#, r#"{"do":"add","text":"on the whole insight"}"#, r#"{"do":"add","reply_to":1,"text":"yes"}"#] {
            let ask = NotesAsk::from_json(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
            assert_eq!(NotesAsk::from_json(&ask.to_json()).unwrap(), ask);
        }
        let long = "x".repeat(MAX_TEXT + 1);
        for (bad, why) in [
            (r#"{"do":"drop"}"#.to_string(), "notes request"),
            (r#"{"do":"list","who":"me"}"#.to_string(), "notes request"),
            (r#"{"do":"add","text":"x","by":"Someone else"}"#.to_string(), "notes request"),
            (r#"{"do":"add","text":"  "}"#.to_string(), "Write something"),
            (format!(r#"{{"do":"add","text":"{long}"}}"#), "characters at most"),
            (r#"{"do":"add","text":"a\u0007b"}"#.to_string(), "plain text"),
            (r#"{"do":"add","visual":"v","text":"x"}"#.to_string(), "names its page"),
            (r#"{"do":"add","page":"p","point":{"field":"f","value":"1"},"text":"x"}"#.to_string(), "names its page"),
            (r#"{"do":"add","page":"p","reply_to":1,"text":"x"}"#.to_string(), "An answer is where"),
        ] {
            let e = NotesAsk::from_json(&bad).expect_err(&bad);
            assert!(e.contains(why), "{bad}: {e}");
        }
        // The longest note fits the request's field, whatever its characters.
        let widest = NotesAsk::Add { page: "p".repeat(64), visual: "v".repeat(64), point: Some(Point { field: "f".repeat(64), value: "\u{1F600}".repeat(MAX_VALUE) }), reply_to: None, text: "\u{1F600}".repeat(MAX_TEXT) };
        assert!(widest.to_json().len() <= 16_000, "{}", widest.to_json().len());
    }

    #[test]
    fn a_mention_is_a_word_after_an_at_that_begins_one() {
        assert_eq!(mentions("@Ana.Lima, see this. cc @bruno@example.com (@ana.lima) mail c@d.com @ @é!"), ["ana.lima", "bruno@example.com", "é"]);
        let ana = person("u1", "Ana Lima", "ana@example.com");
        assert_eq!(ana.handles, ["ana", "ana.lima", "ana@example.com", "analima"]);
        assert_eq!(Person::from_claims(&|_| String::new()), None);
    }

    #[test]
    fn notes_are_answered_resolved_and_deleted_by_the_rules() {
        let (ana, bruno) = (person("u1", "Ana Lima", "ana@example.com"), person("u2", "Bruno", "bruno@example.com"));
        let mut n = Notes::default();
        assert!(n.apply(&add("Why so low? @bruno"), &ana, "3", NOW).unwrap());
        n.apply(&NotesAsk::Add { page: String::new(), visual: String::new(), point: None, reply_to: Some(1), text: "A strike.".into() }, &bruno, "4", NOW).unwrap();
        n.apply(&NotesAsk::Add { page: String::new(), visual: String::new(), point: None, reply_to: Some(2), text: "Thanks".into() }, &ana, "4", NOW).unwrap();
        assert_eq!(n.notes.iter().map(|x| (x.id, x.reply_to, x.visual.as_str(), x.version.as_str())).collect::<Vec<_>>(), [(1, None, "v", "3"), (2, Some(1), "v", "4"), (3, Some(1), "v", "4")]);

        // What each reader is told: which are theirs, which name them, and never anyone's id.
        let (t, cut) = n.table(&bruno);
        assert!(!cut);
        let of = |row: &Vec<Option<String>>, c: &str| row[COLUMNS.iter().position(|x| *x == c).unwrap()].clone().unwrap_or_default();
        assert_eq!(t.rows.iter().map(|r| (of(r, "id"), of(r, "mine"), of(r, "me"))).collect::<Vec<_>>(), [("3".into(), "".into(), "".into()), ("2".into(), "1".into(), "".into()), ("1".into(), "".into(), "1".into())]);
        assert!(!t.to_json().contains("u1") && t.to_json().contains("Ana Lima"));

        // Resolved from an answer: the conversation is, once.
        assert!(n.apply(&NotesAsk::Resolve { id: 3 }, &bruno, "4", NOW).unwrap());
        assert!(!n.apply(&NotesAsk::Resolve { id: 1 }, &ana, "4", NOW).unwrap(), "resolved already");
        assert_eq!(n.notes[0].resolved.as_ref().map(|r| r.by.as_str()), Some("Bruno"));
        assert!(n.apply(&NotesAsk::Reopen { id: 1 }, &ana, "4", NOW).unwrap() && n.notes[0].resolved.is_none());

        // Only the author deletes; a note others answered keeps its place, empty, until the last answer goes.
        assert!(n.apply(&NotesAsk::Delete { id: 1 }, &bruno, "4", NOW).unwrap_err().contains("Only the person"));
        assert!(n.apply(&NotesAsk::Delete { id: 1 }, &ana, "4", NOW).unwrap());
        assert!(n.notes[0].gone() && n.notes[0].text.is_empty() && n.notes[0].by.is_empty());
        assert!(n.apply(&NotesAsk::Delete { id: 1 }, &ana, "4", NOW).unwrap_err().contains("no longer there"));
        n.apply(&NotesAsk::Delete { id: 2 }, &bruno, "4", NOW).unwrap();
        n.apply(&NotesAsk::Delete { id: 3 }, &ana, "4", NOW).unwrap();
        assert!(n.notes.is_empty(), "{:?}", n.notes);
        n.apply(&add("again"), &ana, "4", NOW).unwrap();
        assert_eq!(n.notes[0].id, 4, "an id is never used twice");
    }

    #[test]
    fn a_full_insight_refuses_and_an_answer_keeps_the_newest() {
        let ana = person("u1", "Ana", "ana@example.com");
        let mut n = Notes::default();
        for _ in 0..MAX_NOTES {
            n.apply(&add(&"é".repeat(MAX_TEXT)), &ana, "1", NOW).unwrap();
        }
        assert!(n.apply(&add("one more"), &ana, "1", NOW).unwrap_err().contains("1000 notes"));
        let (t, cut) = n.table(&ana);
        assert!(cut && t.rows[0][0].as_deref() == Some("1000") && t.rows.len() > 40);
        let json = t.to_json();
        assert!(json.len() <= MAX_ANSWER + 1_000, "{}", json.len());
    }

    #[test]
    fn changes_from_many_calls_at_once_are_all_kept() {
        let tmp = std::env::temp_dir().join(format!("prc-117-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let file = file_of(&tmp, "sales", false);
        assert_eq!(file, tmp.join("data").join("insights").join("notes").join("sales.json"));
        assert_eq!(read(&file).unwrap(), Notes::default());
        std::thread::scope(|s| {
            for t in 0..8 {
                let file = &file;
                s.spawn(move || {
                    let who = person(&format!("u{t}"), "Someone", "");
                    for i in 0..10 {
                        update(file, |n| Ok((n.apply(&add(&format!("{t}-{i}")), &who, "1", NOW)?, ()))).unwrap();
                    }
                });
            }
        });
        let n = read(&file).unwrap();
        assert_eq!((n.notes.len(), n.next), (80, 81));
        assert!(update(&file, |_| Err::<(bool, ()), _>("no".to_string())).is_err());
        assert_eq!(read(&file).unwrap(), n, "a refused change leaves them");
        std::fs::write(&file, "{ half").unwrap();
        assert!(update(&file, |n| Ok((n.apply(&add("x"), &person("u", "U", ""), "1", NOW)?, ()))).unwrap_err().contains("cannot be read"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ half", "a file it cannot read is never replaced");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
