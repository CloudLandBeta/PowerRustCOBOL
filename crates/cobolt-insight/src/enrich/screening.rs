// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Screening a name against a list of names (spec 118 T13, R20): how a reference table with `match = "screening"`
//! finds a row. It is made for the official sanctions lists, and works on any list of names.
//!
//! A name is read as its words, folded ([`super::fold`]), in any order, without its legal form and the words that say
//! nothing (`the`, `and`, `company`, `ltd`…). Two names are compared by the words they share:
//!
//! - A word weighs as much as it is rare on the list: `trading` says little, a surname much.
//! - A word matches one that differs by one letter (one missing, added, changed, or two swapped) when the longer has
//!   five letters or more, and counts for a little less. A word with a digit matches only itself: `Unit 101` is not `Unit 102`.
//! - The score is twice the weight shared over the weight of both names, 0 to 100. Names whose words are the same, in
//!   any order or written together (`Aero-Norte`, `AERONORTE`), score 100.
//! - When every word of one name is in the other, as when a person's middle name is left out, the score is at least 90,
//!   if there are two such words or more, they are at least half of the other's, and they are rare enough together to
//!   say who is meant (`Global Trading` is not). A short list does not tell which words are rare, so there this asks
//!   for more.
//!
//! The best row at or above the threshold is the answer; of equals, the first of the list. A match is a reason to
//! look, never a finding: people and companies share names, and a list writes names in ways this does not foresee
//! (another alphabet, a different transliteration), which only an alias on the list can catch.

use super::{fold, names};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// The score from which a name is flagged, when the descriptor says none.
pub const DEFAULT_THRESHOLD: u8 = 88;
/// The thresholds a descriptor may ask for. Under 60, names that share one common word would match.
pub const THRESHOLDS: std::ops::RangeInclusive<u8> = 60..=100;
/// The score of a name that is wholly inside the other.
const CONTAINED: f32 = 90.0;
/// What the words of a contained name must weigh together, in words the list does not have.
const TELLING: f32 = 1.25;
/// The fewest names a list is taken to have when that is worked out.
const TELLING_NAMES: f32 = 1000.0;
/// The longer of two words compared letter by letter has at least these.
const FUZZY_LETTERS: usize = 5;

/// Words that tell no two names apart: articles, connecting words, legal forms anywhere in the name.
const NOISE: &[&str] = &[
    "the", "and", "of", "for", "private", "ev", "co", "company", "corp", "corporation", "inc", "incorporated", "llc", "llp", "ltd", "limited", "liability", "joint", "stock", "plc", "pty", "pvt", "gmbh", "ag", "kg", "sa",
    "sas", "sarl", "srl", "spa", "ltda", "eireli", "bv", "nv", "oy", "oyj", "jsc", "ojsc", "cjsc", "pjsc", "ooo", "oao", "zao", "pao", "ao", "fze", "fzc", "fzco", "fzllc", "dmcc", "sdn", "bhd", "mr", "mrs", "ms", "dr",
];

/// A row found for a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub row: usize,
    /// 0 to 100.
    pub score: u8,
}

#[derive(Debug)]
struct Name {
    row: u32,
    /// Its words, each once, in the order of their ids.
    words: Vec<u32>,
    weight: f32,
}

/// The names of a list, ready to be compared with.
#[derive(Debug, Default)]
pub struct Screen {
    names: Vec<Name>,
    /// Each word of the list, folded, and its id.
    ids: HashMap<String, u32>,
    words: Vec<String>,
    weights: Vec<f32>,
    /// The names each word is in.
    postings: Vec<Vec<u32>>,
    /// Hash of each word with one letter left out (and of the word itself) → the word, in order of the hash.
    near: Vec<(u64, u32)>,
    /// A name's words, sorted and written together, or together as they stand → its row.
    same: HashMap<String, u32>,
    /// What a word the list does not have weighs.
    unknown: f32,
}

/// The words of a name that tell it apart, folded, each once. All its words when none does.
pub fn words(text: &str) -> Vec<String> {
    let bare = names::organization(text).map(|o| o.name).unwrap_or_default();
    let mut all: Vec<String> = Vec::new();
    for w in split(&bare) {
        let w = fold(&w);
        if !w.is_empty() && !all.contains(&w) {
            all.push(w);
        }
    }
    let telling: Vec<String> = all.iter().filter(|w| !is_noise(w)).cloned().collect();
    if telling.is_empty() { all } else { telling }
}

/// A word that tells nothing, or a long one of them mistyped (`Comany`, `Limted`).
fn is_noise(word: &str) -> bool {
    if NOISE.contains(&word) || names::is_form(word) {
        return true;
    }
    let chars: Vec<char> = word.chars().collect();
    chars.len() >= 6 && NOISE.iter().filter(|n| n.len() >= 7).any(|n| one_apart(&chars, &n.chars().collect::<Vec<_>>()))
}

/// Splits at what is no letter or digit; initials with periods stay one word (`J.P.` is `JP`), and so does a word
/// with an apostrophe (`O'Neil`).
fn split(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    // Letters since the last period or separator: a period after one letter is an initial's.
    let mut run = 0;
    for c in text.chars() {
        match c {
            '\'' | '’' | '‘' | '`' => {}
            '.' if run == 1 => run = 0,
            // A combining mark belongs to its letter.
            c if c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c) => {
                word.push(c);
                run += 1;
            }
            _ => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                run = 0;
            }
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

fn hash(s: &[char], without: Option<usize>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (i, c) in s.iter().enumerate() {
        if Some(i) != without {
            c.hash(&mut h);
        }
    }
    h.finish()
}

/// Whether a word is compared letter by letter, with one that may be a letter longer.
fn fuzzy(word: &[char]) -> bool {
    word.len() + 1 >= FUZZY_LETTERS && !word.iter().any(|c| c.is_numeric())
}

/// Whether two words differ by one letter: one missing, one changed, or two neighbours swapped.
fn one_apart(a: &[char], b: &[char]) -> bool {
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if b.len() - a.len() > 1 || a == b {
        return false;
    }
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[start..], &b[start..]);
    if a.len() != b.len() {
        return ra == &rb[1..];
    }
    ra[1..] == rb[1..] || (ra.len() >= 2 && ra[0] == rb[1] && ra[1] == rb[0] && ra[2..] == rb[2..])
}

fn together(words: &[String]) -> [String; 2] {
    let mut sorted = words.to_vec();
    sorted.sort_unstable();
    [words.concat(), sorted.join(" ")]
}

impl Screen {
    /// The list's names, one per row, in the order of the rows.
    pub fn new<'a>(list: impl Iterator<Item = &'a str>) -> Screen {
        let mut s = Screen::default();
        for (row, text) in list.enumerate() {
            let w = words(text);
            if w.is_empty() {
                continue;
            }
            for key in together(&w) {
                s.same.entry(key).or_insert(row as u32);
            }
            let mut ids: Vec<u32> = w
                .into_iter()
                .map(|w| match s.ids.get(&w) {
                    Some(&id) => id,
                    None => {
                        let id = s.words.len() as u32;
                        s.words.push(w.clone());
                        s.ids.insert(w, id);
                        s.postings.push(Vec::new());
                        id
                    }
                })
                .collect();
            ids.sort_unstable();
            let n = s.names.len() as u32;
            for &id in &ids {
                s.postings[id as usize].push(n);
            }
            s.names.push(Name { row: row as u32, words: ids, weight: 0.0 });
        }
        let count = s.names.len() as f32;
        s.unknown = (1.0 + count).ln().max(1.0);
        // Never nothing: a word every name has still tells a name with it from one without.
        s.weights = s.postings.iter().map(|p| (1.0 + count / p.len() as f32).ln().max(0.1)).collect();
        for n in &mut s.names {
            n.weight = n.words.iter().map(|&w| s.weights[w as usize]).sum();
        }
        for (id, w) in s.words.iter().enumerate() {
            let chars: Vec<char> = w.chars().collect();
            if fuzzy(&chars) {
                s.near.push((hash(&chars, None), id as u32));
                s.near.extend((0..chars.len()).map(|i| (hash(&chars, Some(i)), id as u32)));
            }
        }
        s.near.sort_unstable();
        s.near.dedup();
        s
    }

    /// The list's words a word can stand for, and how alike they are: itself, then those one letter away.
    fn stands_for(&self, word: &str) -> Vec<(u32, f32)> {
        let mut out: Vec<(u32, f32)> = self.ids.get(word).map(|&id| (id, 1.0)).into_iter().collect();
        let chars: Vec<char> = word.chars().collect();
        if !fuzzy(&chars) {
            return out;
        }
        let mut seen: Vec<u32> = Vec::new();
        for without in std::iter::once(None).chain((0..chars.len()).map(Some)) {
            let h = hash(&chars, without);
            let from = self.near.partition_point(|(x, _)| *x < h);
            seen.extend(self.near[from..].iter().take_while(|(x, _)| *x == h).map(|(_, id)| *id));
        }
        seen.sort_unstable();
        seen.dedup();
        for id in seen {
            let other: Vec<char> = self.words[id as usize].chars().collect();
            if chars.len().max(other.len()) >= FUZZY_LETTERS && one_apart(&chars, &other) {
                out.push((id, 1.0 - 1.0 / chars.len().max(other.len()) as f32));
            }
        }
        out
    }

    /// The closest name of the list at or above `threshold`, or `None`. A text without a letter or digit is no name:
    /// ask [`words`] first when that matters.
    pub fn best(&self, text: &str, threshold: u8) -> Option<Hit> {
        let asked = words(text);
        if asked.is_empty() || self.names.is_empty() {
            return None;
        }
        if let Some(row) = together(&asked).iter().filter_map(|k| self.same.get(k)).min() {
            return Some(Hit { row: *row as usize, score: 100 });
        }
        struct Asked {
            options: Vec<(u32, f32)>,
            /// The least and the most it can weigh, by the word it stands for.
            least: f32,
            most: f32,
            names: usize,
        }
        let mut asked: Vec<Asked> = asked
            .iter()
            .map(|w| {
                let options = self.stands_for(w);
                let weights = options.iter().map(|(id, _)| self.weights[*id as usize]);
                // A word that is on the list weighs what it weighs there; one that is not may match nothing.
                let known = options.first().is_some_and(|(_, alike)| *alike == 1.0);
                let own = if known { self.weights[options[0].0 as usize] } else { self.unknown };
                Asked {
                    least: weights.clone().fold(own, f32::min),
                    most: weights.fold(if options.is_empty() { 0.0 } else { own }, f32::max),
                    names: options.iter().map(|(id, _)| self.postings[*id as usize].len()).sum(),
                    options,
                }
            })
            .collect();
        // A name at the threshold t shares at least t / (2 - t) of what was asked, so one that has none of the rarest
        // words, once what is left weighs less than that, need not be looked at. One contained in what was asked may
        // share less, but never less than what tells who is meant.
        let t = f32::from(threshold) / 100.0;
        let telling = TELLING * self.unknown.max(TELLING_NAMES.ln());
        let needed = (asked.iter().map(|a| a.least).sum::<f32>() * t / (2.0 - t)).min(telling);
        asked.sort_by_key(|a| a.names);
        let mut left: f32 = asked.iter().map(|a| a.most).sum();
        let mut candidates: Vec<u32> = Vec::new();
        for a in &asked {
            if left + 1e-4 < needed {
                break;
            }
            candidates.extend(a.options.iter().flat_map(|(id, _)| self.postings[*id as usize].iter().copied()));
            left -= a.most;
        }
        candidates.sort_unstable();
        candidates.dedup();
        let mut best: Option<Hit> = None;
        for c in candidates {
            let name = &self.names[c as usize];
            let mut used: Vec<u32> = Vec::with_capacity(name.words.len());
            let (mut shared, mut weight) = (0.0f32, 0.0f32);
            // The same words first, so a near one never takes the place of an exact one.
            let mut rest: Vec<&Asked> = Vec::new();
            for a in &asked {
                match a.options.first() {
                    Some(&(id, 1.0)) if name.words.binary_search(&id).is_ok() => {
                        used.push(id);
                        shared += self.weights[id as usize];
                        weight += self.weights[id as usize];
                    }
                    _ => rest.push(a),
                }
            }
            for a in rest {
                match a.options.iter().find(|(id, alike)| *alike < 1.0 && !used.contains(id) && name.words.binary_search(id).is_ok()) {
                    Some(&(id, alike)) => {
                        used.push(id);
                        shared += self.weights[id as usize] * alike;
                        weight += self.weights[id as usize];
                    }
                    None => weight += a.options.first().filter(|(_, alike)| *alike == 1.0).map_or(self.unknown, |(id, _)| self.weights[*id as usize]),
                }
            }
            // Only the same words in any order are 100, and those were answered above.
            let mut score = 200.0 * shared / (weight + name.weight);
            let every = used.len() == asked.len() || used.len() == name.words.len();
            let half = 2 * used.len() >= asked.len().max(name.words.len());
            if every && half && used.len() >= 2 && shared >= telling {
                let of: f32 = used.iter().map(|&id| self.weights[id as usize]).sum();
                score = score.max(CONTAINED * shared / of);
            }
            let score = (score.floor() as u8).min(99);
            if score >= threshold && best.is_none_or(|b| score > b.score) {
                best = Some(Hit { row: name.row as usize, score });
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invented names, as the official lists write them; no real person or company is meant.
    const LIST: &[&str] = &[
        "ZORVANE MARITIME CO., LTD.",
        "AERO-QUELDRIN AIRLINES",
        "BANCO NACIONAL DE VELTORIA",
        "VOSTRIKEN, Pavlo Demidrov",
        "UNIT 101 PROCUREMENT BUREAU",
        "KELDARI TRADING COMPANY",
        "MORVAINE TRADING COMPANY",
        "Общество Зорвейн",
        "BNV",
        "The Company Limited",
    ];

    fn found(text: &str) -> Option<(&'static str, u8)> {
        Screen::new(LIST.iter().copied()).best(text, DEFAULT_THRESHOLD).map(|h| (LIST[h.row], h.score))
    }

    #[test]
    fn a_listed_name_is_found_however_it_is_written() {
        for (asked, listed) in [
            ("Zorvane Maritime", 0),
            ("ZORVANE MARITIME LLC", 0),
            ("OOO Zorvane Maritime", 0),
            ("Aeroqueldrin Airlines S.A.", 1),
            ("aero queldrin airlines", 1),
            ("Banco Nacional de Veltória S/A", 2),
            ("Pavlo Demidrov Vostriken", 3),
            ("Unit 101 (Procurement Bureau)", 4),
            ("общество зорвейн", 7),
            ("B.N.V.", 8),
        ] {
            assert_eq!(found(asked), Some((LIST[listed], 100)), "{asked}");
        }
    }

    #[test]
    fn one_wrong_letter_in_a_word_still_matches_and_scores_less() {
        for asked in ["Zorvanne Maritime", "Zovrane Maritime", "Zorvane Maritme Ltd", "Morvaine Tradng Comany"] {
            let (name, score) = found(asked).unwrap_or_else(|| panic!("{asked} was not found"));
            assert_eq!(name, if asked.starts_with('M') { LIST[6] } else { LIST[0] }, "{asked}");
            assert!((DEFAULT_THRESHOLD..100).contains(&score), "{asked}: {score}");
        }
    }

    #[test]
    fn a_name_whose_words_are_all_in_the_other_is_found_when_they_say_who() {
        // A longer list, where words are common or rare.
        let common = (0..300).map(|i| format!("{} {} {i}", ["Global", "Eastern", "General"][i % 3], ["Trading", "Shipping"][i % 2]));
        let list: Vec<String> = ["VOSTRIKEN DEMIDROV, Pavlo Andrei", "ZORVANE QUELDRIN", "GLOBAL TRADING GROUP"].into_iter().map(String::from).chain(common).collect();
        let s = Screen::new(list.iter().map(String::as_str));
        assert_eq!(s.best("Pavlo Vostriken Demidrov", 88), Some(Hit { row: 0, score: 90 }), "a middle name left out");
        assert_eq!(s.best("Zorvane Queldrin Havana Branch", 88), Some(Hit { row: 1, score: 90 }), "more than the listed name");
        assert_eq!(s.best("Zorvane Queldrin Havana Branch", 91), None);
        assert_eq!(s.best("Zorvane Queldrin Havana Branch Office", 88), None, "less than half of it");
        assert_eq!(s.best("Vostriken", 88), None, "one word says too little");
        assert_eq!(s.best("Global Trading", 88), None, "common words say too little");
    }

    #[test]
    fn names_that_share_only_common_words_or_differ_by_a_number_do_not_match() {
        for asked in ["Northwind Trading Company", "Banco Nacional", "Unit 102 Procurement Bureau", "Maritime Ltd", "Pavlo Andrade", "BNW", "", " - ", "Company"] {
            assert_eq!(found(asked), None, "{asked}");
        }
    }

    #[test]
    fn the_first_of_equal_names_answers_and_the_threshold_is_kept() {
        let s = Screen::new(["Zorvane", "ZORVANE LTD", "Zorvane Maritime"].into_iter());
        assert_eq!(s.best("zorvane", 88), Some(Hit { row: 0, score: 100 }));
        let near = Screen::new(LIST.iter().copied());
        let score = near.best("Zorvanne Maritime", 60).unwrap().score;
        assert_eq!(near.best("Zorvanne Maritime", score).map(|h| h.score), Some(score));
        assert_eq!(near.best("Zorvanne Maritime", score + 1), None);
    }

    #[test]
    fn words_one_letter_apart() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        for (a, b, want) in [("marine", "marne", true), ("marine", "marinee", true), ("marine", "marime", true), ("marine", "mairne", true), ("marine", "marine", false), ("marine", "mraien", false), ("abc", "abcde", false), ("abcd", "bcda", false)] {
            assert_eq!(one_apart(&c(a), &c(b)), want, "{a} {b}");
            assert_eq!(one_apart(&c(b), &c(a)), want, "{b} {a}");
        }
        assert_eq!(words("The J.P. O'Neil Trading Co., Ltd."), ["jp", "oneil", "trading"]);
    }

    /// Leaving out names that cannot reach the threshold never changes the answer: every name compared, one by one,
    /// gives the same best score.
    #[test]
    fn the_short_cut_finds_what_comparing_every_name_finds() {
        let syllables = ["zor", "vel", "kan", "mir", "dro", "tal"];
        let word = |n: usize| format!("{}{}{}", syllables[n % 6], syllables[(n / 6) % 6], syllables[(n / 36) % 6]);
        let list: Vec<String> = (0..400).map(|i| format!("{} {} {}", word(i * 7), word(i * 3 + 1), ["trading", "maritime", "group", "bank"][i % 4])).collect();
        let whole = Screen::new(list.iter().map(String::as_str));
        for (i, name) in list.iter().enumerate().step_by(9) {
            let typo = format!("{}x{}", &name[..4], &name[4..]);
            let extra = format!("{name} {}", word(i));
            for asked in [typo, extra] {
                for threshold in [60, 75, 88] {
                    let quick = whole.best(&asked, threshold).map(|h| h.score);
                    let slow = whole.best_of_all(&asked, threshold);
                    assert_eq!(quick, slow, "{asked} at {threshold}");
                }
            }
        }
    }

    impl Screen {
        /// [`Screen::best`] with the threshold's short cut off: at 60 more names are looked at than at any other, and
        /// at 0 every one that shares a word.
        fn best_of_all(&self, text: &str, threshold: u8) -> Option<u8> {
            self.best(text, 0).map(|h| h.score).filter(|s| *s >= threshold)
        }
    }
}
