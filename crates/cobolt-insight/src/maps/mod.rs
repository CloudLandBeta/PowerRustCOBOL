// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The areas a map visual draws: the outlines of a country's states, of a continent's countries, or of what a GeoJSON
//! file the developer added has (cities, neighborhoods), flat and ready to be scaled into a card.
//!
//! An area is made once, by [`build`], and kept as text: the lines between regions once each, simplified to what a card
//! can show, on a grid [`GRID`] long. The product's own are in [`pack`]; a page carries only those its visuals draw.

pub mod build;
pub mod pack;

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::enrich::fold;
use crate::model::{Insight, Visual, VisualKind};

/// The longest side of an area's grid.
pub const GRID: f64 = 6000.0;
/// The most regions of one area, and the most characters of the lines of one a developer adds.
pub const MOST_REGIONS: usize = 3000;
pub const MOST_LINES: usize = 1024 * 1024;

/// The areas an insight has of its own, by name.
pub type Areas = BTreeMap<String, Area>;

/// A point on the grid: to the right, and down.
pub type Point = (f64, f64);

/// The regions of a place, drawn flat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub name: String,
    /// The grid's sides.
    pub size: (u32, u32),
    /// The lines, each written by [`written`]: a region's outline is several of them, and two neighbors share theirs.
    pub lines: Vec<String>,
    pub regions: Vec<Region>,
}

/// A region: what data may call it, and its outline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// The other names and codes data has for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Each ring's lines, in order: `n` is line `n`, and `-n - 1` is line `n` from its end. A ring inside another is a hole.
    pub rings: Vec<Vec<i32>>,
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// A line as text: how far each point is from the one before (the first from the corner), five bits to a character.
pub fn written(line: &[(i32, i32)]) -> String {
    let mut out = String::new();
    let mut put = |v: i32| {
        let mut n = ((v << 1) ^ (v >> 31)) as u32;
        loop {
            let more = n >> 5 != 0;
            out.push(DIGITS[((n & 31) | if more { 32 } else { 0 }) as usize] as char);
            n >>= 5;
            if !more {
                break;
            }
        }
    };
    let mut last = (0, 0);
    for p in line {
        put(p.0 - last.0);
        put(p.1 - last.1);
        last = *p;
    }
    out
}

/// The points of a line [`written`] wrote; `None` when the text is damaged.
fn read(text: &str) -> Option<Vec<Point>> {
    let (mut out, mut at, mut across) = (Vec::with_capacity(text.len() / 3), (0i64, 0i64), None);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        if bits > 25 {
            return None;
        }
        held |= u32::from(d & 31) << bits;
        bits += 5;
        if d & 32 == 0 {
            let v = i64::from((held >> 1) as i32 ^ -((held & 1) as i32));
            (held, bits) = (0, 0);
            match across.take() {
                None => across = Some(v),
                Some(x) => {
                    at = (at.0 + x, at.1 + v);
                    out.push((at.0 as f64, at.1 as f64));
                }
            }
        }
    }
    (bits == 0 && across.is_none()).then_some(out)
}

impl Area {
    /// Every region's rings, as points on the grid. Or what is damaged.
    pub fn outlines(&self) -> Result<Vec<Vec<Vec<Point>>>, String> {
        let damaged = || format!("The map {} is damaged.", self.name);
        let lines: Vec<Vec<Point>> = self.lines.iter().map(|l| read(l)).collect::<Option<_>>().ok_or_else(damaged)?;
        let ring = |parts: &Vec<i32>| -> Option<Vec<Point>> {
            let mut out: Vec<Point> = Vec::new();
            for n in parts {
                let line = lines.get(if *n < 0 { -(*n + 1) } else { *n } as usize)?;
                // Each line starts where the one before ends.
                let skip = usize::from(!out.is_empty());
                if *n < 0 {
                    out.extend(line.iter().rev().skip(skip));
                } else {
                    out.extend(line.iter().skip(skip));
                }
            }
            Some(out)
        };
        self.regions.iter().map(|r| r.rings.iter().map(ring).collect::<Option<Vec<_>>>()).collect::<Option<Vec<_>>>().ok_or_else(damaged)
    }

    /// Why this area cannot be drawn: for one that came in a file.
    pub fn problem(&self) -> Option<String> {
        if self.regions.is_empty() || self.size.0 == 0 || self.size.1 == 0 {
            return Some(format!("The map {} has no regions.", self.name));
        }
        if self.regions.len() > MOST_REGIONS || self.lines.iter().map(String::len).sum::<usize>() > MOST_LINES {
            return Some(format!("The map {} is too large: at most {MOST_REGIONS} regions.", self.name));
        }
        self.outlines().err()
    }

    /// What finds a region by what the data calls it.
    pub fn finder(&self) -> Finder {
        let mut keys: HashMap<String, Option<usize>> = HashMap::new();
        // A code first, then the name, then the others: a name of one never hides the code of another. Two regions with
        // the same one are found by neither.
        for round in 0..3 {
            let mut now: HashMap<String, Option<usize>> = HashMap::new();
            for (i, r) in self.regions.iter().enumerate() {
                let of: Vec<&str> = match round {
                    0 => vec![r.code.as_str(), r.code.split_once('-').map_or("", |c| c.1)],
                    1 => vec![r.name.as_str()],
                    _ => r.also.iter().map(String::as_str).collect(),
                };
                for k in of.into_iter().map(key).filter(|k| !k.is_empty()) {
                    now.entry(k).and_modify(|x| if *x != Some(i) { *x = None }).or_insert(Some(i));
                }
            }
            for (k, v) in now {
                keys.entry(k).or_insert(v);
            }
        }
        Finder(keys)
    }
}

/// The map `visual` draws, by its name.
pub fn key_of(visual: &Visual) -> &str {
    visual.map.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(pack::WORLD)
}

/// The areas `insight`'s map visuals draw, by the name each gives: its own, or the product's.
pub fn drawn(insight: &Insight) -> Areas {
    let mut out = Areas::new();
    for v in insight.pages.iter().flat_map(|p| &p.visuals).filter(|v| v.kind == VisualKind::Map) {
        let key = key_of(v);
        if !out.contains_key(key) {
            out.extend(insight.maps.get(key).cloned().or_else(|| pack::area(key)).map(|a| (key.to_string(), a)));
        }
    }
    out
}

/// The map that knows the most of `values`, when it knows more than half of them: what a map visual of a field with them
/// starts with. One of the insight's `own` goes before the product's; of two that know as many, the one with fewer
/// regions they are not of.
pub fn fitting(values: &[String], own: &Areas) -> Option<String> {
    let asked: Vec<&String> = values.iter().filter(|v| !v.trim().is_empty()).collect();
    let known = |area: &Area| {
        let finder = area.finder();
        asked.iter().filter(|v| finder.find(v).is_some()).count()
    };
    let best = |all: &mut dyn Iterator<Item = (String, usize, usize)>| all.max_by(|a, b| (a.1, std::cmp::Reverse(a.2)).cmp(&(b.1, std::cmp::Reverse(b.2)))).filter(|b| b.1 * 2 > asked.len()).map(|b| b.0);
    best(&mut own.iter().map(|(k, a)| (k.clone(), known(a), a.regions.len())))
        .or_else(|| best(&mut pack::list().filter_map(|(k, _, n)| pack::area(k).map(|a| (k.to_string(), known(&a), n)))))
}

/// The words that say what a region is, which data and maps write or leave out.
const KINDS: [&str; 11] = ["stateof", "estadode", "estadodo", "estadoda", "provinceof", "provinciade", "provinciadi", "departamentode", "regionof", "regionde", "distritode"];

/// How a name is compared: without marks, capitals or what kind of region it is, and a number without its zeros.
fn key(name: &str) -> String {
    let f = fold(name);
    let f = KINDS.iter().find_map(|k| f.strip_prefix(k)).filter(|r| !r.is_empty()).unwrap_or(&f);
    if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) {
        return f.trim_start_matches('0').to_string();
    }
    f.to_string()
}

/// Finds an area's regions by name or code.
pub struct Finder(HashMap<String, Option<usize>>);

impl Finder {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.0.get(&key(name)).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_it_was_written() {
        let line = [(0, 0), (6000, 3000), (5999, 3001), (0, 6000), (0, 6000), (17, 1)];
        assert_eq!(read(&written(&line)).unwrap(), line.map(|p| (f64::from(p.0), f64::from(p.1))));
        assert_eq!(read(""), Some(Vec::new()));
        // A number cut short, a point with half its place, another alphabet and a number with no end.
        for bad in ["g", "A", "é", "!!", "gggggggggggggg"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    /// Every map of the product opens: its rings close, stay on its grid and have some room inside, and each of its regions
    /// is found by its own name or its own code.
    #[test]
    fn every_map_of_the_product_is_whole() {
        let (mut keys, mut lost) = (std::collections::BTreeSet::new(), Vec::new());
        for (key, name, n) in pack::list() {
            assert!(keys.insert(key), "{key} twice");
            let area = pack::area(key).unwrap_or_else(|| panic!("{key} is not read"));
            assert_eq!((area.name.as_str(), area.regions.len(), area.problem()), (name, n, None), "{key}");
            let (w, h) = (f64::from(area.size.0) + 1.0, f64::from(area.size.1) + 1.0);
            let finder = area.finder();
            for (region, rings) in area.regions.iter().zip(area.outlines().unwrap()) {
                assert!(!rings.is_empty(), "{key}: {} has no outline", region.name);
                for r in &rings {
                    let of = |f: fn(&Point) -> f64| r.iter().map(f).fold(f64::MIN, f64::max) - r.iter().map(f).fold(f64::MAX, f64::min);
                    assert!(r.first() == r.last(), "{key}: {} is open", region.name);
                    assert!(r.len() > 3 || of(|p| p.0).max(of(|p| p.1)) < 4.0, "{key}: {} is a line", region.name);
                    assert!(r.iter().all(|p| p.0 >= -1.0 && p.1 >= -1.0 && p.0 <= w && p.1 <= h), "{key}: {} leaves the map", region.name);
                }
                if finder.find(&region.name).is_none() && finder.find(&region.code).is_none() {
                    lost.push(format!("{key}: {} {}", region.name, region.code));
                }
            }
        }
        assert!(lost.is_empty(), "{lost:?}");
        assert!(keys.len() > 200 && ["world", "europe", "south-america", "US", "BR", "FR.regions"].iter().all(|k| keys.contains(k)), "{keys:?}");
    }

    /// Places as data has them, on the map each is of.
    #[test]
    fn a_place_is_found_as_data_names_it() {
        for (key, places) in [
            ("US", &["California", "CA", "US-CA", "new york", "State of Ohio", "District of Columbia"][..]),
            ("BR", &["São Paulo", "SAO PAULO", "SP", "BR-RJ", "Rio Grande do Sul"]),
            ("world", &["Australia", "Brazil", "BR", "BRA", "United States", "USA", "Germany", "Japan"]),
            ("DE", &["Bayern", "Bavaria", "DE-BY"]),
        ] {
            let area = pack::area(key).unwrap();
            let finder = area.finder();
            for p in places {
                assert!(finder.find(p).is_some(), "{p} on {key}");
            }
            assert_eq!((finder.find("Atlantis"), finder.find("")), (None, None));
        }
        let us = pack::area("US").unwrap();
        assert_eq!((us.finder().find("CA"), us.finder().find("ca")), (us.finder().find("California"), us.finder().find("California")));
    }

    #[test]
    fn the_map_that_fits_knows_the_most_and_little_else() {
        let fit = |v: &[&str]| fitting(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &Areas::new());
        assert_eq!(fit(&["Texas", "Ohio", "Utah"]).as_deref(), Some("US"));
        assert_eq!(fit(&["Bahia", "Ceará", "Pará", ""]).as_deref(), Some("BR"));
        assert_eq!(fit(&["Brazil", "Japan", "Kenya"]).as_deref(), Some("world"));
        assert_eq!(fit(&["France", "Spain", "Italy"]).as_deref(), Some("europe"));
        assert_eq!((fit(&["Web", "Retail"]), fit(&[""]), fit(&[])), (None, None, None));
    }
}
