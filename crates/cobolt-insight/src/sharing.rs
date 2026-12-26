// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Who may open an insight** (spec 117 §13, sharing): the people and the groups a deployed insight is shared with.
//!
//! An insight with no list is open to everyone the Backend lets sign in, which is what a deployment starts with. One with
//! a list is open to the people and the groups on it and to nobody else: each request a page makes, a report printed as
//! somebody and a delivery to somebody all go through INSIGHT-SERVICE, which asks [`check`] before it reads anything of
//! the insight. What each of them then sees is still what the model's policies let them.
//!
//! The list belongs to the insight, not to a version, and to the installation, not to the project: it is kept with the
//! application's records ([`file_of`]), which an update of the installation keeps. A development run, which serves the
//! developer alone, has none.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FORMAT: u32 = 1;
/// The most people and groups one insight is shared with; beyond that, a group is what to use.
pub const MAX_MEMBERS: usize = 1_000;
const MAX_NAME: usize = 256;

/// One an insight is shared with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Member {
    /// A person, by their e-mail or by the id the identity provider gives them.
    Person(String),
    /// A group, by the name the caller's roles have it.
    Group(String),
}

impl Member {
    fn read(name: &str, make: fn(String) -> Member) -> Result<Member, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(format!("A name has 1 to {MAX_NAME} characters."));
        }
        Ok(make(name.to_string()))
    }

    pub fn person(name: &str) -> Result<Member, String> {
        Member::read(name, Member::Person)
    }

    pub fn group(name: &str) -> Result<Member, String> {
        Member::read(name, Member::Group)
    }

    /// The same address whatever the case of its letters. An id and a group are the provider's own, letter for letter, as
    /// the programs' `roles` read a group.
    fn same(&self, other: &Member) -> bool {
        match (self, other) {
            (Member::Person(a), Member::Person(b)) => a == b || (a.contains('@') && a.to_lowercase() == b.to_lowercase()),
            (Member::Group(a), Member::Group(b)) => a == b,
            _ => false,
        }
    }
}

impl std::fmt::Display for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Member::Person(n) => write!(f, "person {n}"),
            Member::Group(n) => write!(f, "group {n}"),
        }
    }
}

/// The people and groups of one insight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sharing {
    format: u32,
    /// `None`: everyone who signs in. An empty list is nobody, which taking the last one out leaves.
    pub members: Option<Vec<Member>>,
}

impl Default for Sharing {
    fn default() -> Sharing {
        Sharing { format: FORMAT, members: None }
    }
}

impl Sharing {
    /// Adds `member`; whether it was not there.
    pub fn add(&mut self, member: Member) -> Result<bool, String> {
        let list = self.members.get_or_insert_with(Vec::new);
        if list.iter().any(|m| m.same(&member)) {
            return Ok(false);
        }
        if list.len() >= MAX_MEMBERS {
            return Err(format!("An insight is shared with {MAX_MEMBERS} people and groups at most: share it with a group of them."));
        }
        list.push(member);
        Ok(true)
    }

    /// Takes `member` out; whether it was there. The list stays, so an insight never opens to everyone by this.
    pub fn remove(&mut self, member: &Member) -> bool {
        let Some(list) = &mut self.members else { return false };
        let before = list.len();
        list.retain(|m| !m.same(member));
        list.len() != before
    }

    fn lets(&self, claim: &dyn Fn(&str) -> String, groups: &[String]) -> bool {
        let Some(list) = &self.members else { return true };
        list.iter().any(|m| match m {
            Member::Person(n) => is_caller(n, claim),
            Member::Group(n) => groups.contains(n),
        })
    }
}

/// Whether `name` on a list is the caller. Only what the provider vouches for names them: a display name, a
/// `preferred_username` and the user name chosen at sign-up are the person's own to choose, and could be another's
/// address; so could an e-mail the provider says it did not verify. An id is compared letter for letter, an address
/// whatever the case of its letters.
fn is_caller(name: &str, claim: &dyn Fn(&str) -> String) -> bool {
    let same = |said: &str| !said.is_empty() && (said == name || (said.contains('@') && said.to_lowercase() == name.to_lowercase()));
    let verified = !claim("email_verified").trim().eq_ignore_ascii_case("false");
    same(claim("sub").trim()) || (verified && same(claim("email").trim()))
}

/// Where the list of the insight `id` is under a Backend's folder `root`.
pub fn file_of(root: &Path, id: &str) -> PathBuf {
    root.join("data").join("insights").join("sharing").join(format!("{id}.json"))
}

/// The list in `file`; everyone when there is no file.
pub fn read(file: &Path) -> Result<Sharing, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Sharing::default()),
        Err(e) => return Err(format!("the list of who may open it cannot be read: {e}")),
    };
    let sharing: Sharing = serde_json::from_str(&text).map_err(|e| format!("the list of who may open it cannot be read: {e}"))?;
    if sharing.format != FORMAT {
        return Err(format!("the list of who may open it has the format {}; this version reads {FORMAT}", sharing.format));
    }
    Ok(sharing)
}

/// Changes the list in `file`; `change` answers whether it changed it.
pub fn update<T>(file: &Path, change: impl FnOnce(&mut Sharing) -> Result<(bool, T), String>) -> Result<T, String> {
    crate::notes::update_file(file, "the list of who may open it", read, change)
}

/// Whether the caller may open `id`, or why not. A list that cannot be read lets nobody in.
pub fn check(root: &Path, id: &str, claim: &dyn Fn(&str) -> String, groups: &[String]) -> Result<(), String> {
    match read(&file_of(root, id)) {
        Ok(s) if s.lets(claim, groups) => Ok(()),
        Ok(_) => Err(format!("{id} is not shared with you.")),
        Err(e) => Err(format!("{id} cannot be opened: {e}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caller(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
        move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default()
    }

    #[test]
    fn an_insight_with_a_list_is_open_to_those_on_it_only() {
        let groups = |g: &[&str]| g.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut s = Sharing::default();
        assert!(s.lets(&caller(&[]), &[]), "no list: everyone the Backend lets in");
        assert!(s.add(Member::person(" Ana@Example.com ").unwrap()).unwrap());
        assert!(!s.add(Member::person("ana@example.com").unwrap()).unwrap(), "the same person");
        assert!(s.add(Member::group("sales").unwrap()).unwrap());
        assert!(s.lets(&caller(&[("sub", "7"), ("email", "ana@example.COM"), ("email_verified", "true")]), &[]));
        assert!(s.lets(&caller(&[("sub", "ana@example.com")]), &[]), "a provider whose id is the address");
        assert!(s.lets(&caller(&[("sub", "8")]), &groups(&["ops", "sales"])));
        let mut by_id = Sharing::default();
        by_id.add(Member::person("aB3").unwrap()).unwrap();
        assert!(by_id.lets(&caller(&[("sub", "aB3")]), &[]) && !by_id.lets(&caller(&[("sub", "ab3")]), &[]), "an id, letter for letter");
        for (who, of, why) in [
            (caller(&[("sub", "8"), ("email", "ana@example.com"), ("email_verified", "false")]), &[][..], "an address nobody checked"),
            (caller(&[("sub", "8"), ("name", "ana@example.com")]), &[], "a display name"),
            (caller(&[("sub", "8"), ("preferred_username", "ana@example.com")]), &[], "a name the person may change"),
            (caller(&[("sub", "8"), ("cognito:username", "ana@example.com")]), &[], "a user name chosen at sign-up"),
            (caller(&[("sub", "sales")]), &["Sales"], "a person named as the group, a group of other letters"),
            (caller(&[]), &[], "nobody"),
        ] {
            assert!(!s.lets(&who, &groups(of)), "{why}");
        }
        assert!(s.remove(&Member::group("sales").unwrap()) && s.remove(&Member::person("ANA@example.com").unwrap()));
        assert!(!s.lets(&caller(&[("email", "ana@example.com")]), &groups(&["sales"])), "an emptied list opens to nobody");
        assert!(Member::person("  ").is_err() && Member::group("a\nb").is_err());
    }

    #[test]
    fn a_list_that_cannot_be_read_lets_nobody_in() {
        let root = std::env::temp_dir().join(format!("prc-117-sharing-{}", std::process::id()));
        let file = file_of(&root, "sales");
        let ana = caller(&[("email", "ana@example.com")]);
        assert_eq!(check(&root, "sales", &ana, &[]), Ok(()));
        update(&file, |s| Ok((s.add(Member::person("ana@example.com")?)?, ()))).unwrap();
        assert_eq!(check(&root, "sales", &ana, &[]), Ok(()));
        assert_eq!(check(&root, "sales", &caller(&[("sub", "9")]), &[]).unwrap_err(), "sales is not shared with you.");
        for text in ["", "{}", r#"{"format":2,"members":null}"#, r#"{"format":1,"members":null,"more":1}"#] {
            std::fs::write(&file, text).unwrap();
            assert!(check(&root, "sales", &ana, &[]).unwrap_err().contains("cannot be opened"), "{text}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
