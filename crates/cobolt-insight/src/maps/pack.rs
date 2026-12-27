// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The product's own maps, made by `examples/build_boundaries.rs` from Natural Earth's files (public domain;
//! `assets/insight-reference/geo/SOURCES.md` names each): the world and its continents by country, and each country by
//! its states or provinces. `US` is a country's, by its ISO code; `FR.regions` a country's larger regions.
//!
//! What publishes an insight, and the Studio, have them all; a page has only what [`super::Area`] of each its visuals
//! draw.

use super::Area;

/// A line for each: its key, its name, how many regions, and the area.
const PACK: &str = include_str!("../../../../assets/insight-reference/geo/boundaries.txt");

/// The world by country: what a map starts with.
pub const WORLD: &str = "world";

fn lines() -> impl Iterator<Item = [&'static str; 4]> {
    PACK.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut f = l.splitn(4, '\t');
        Some([f.next()?, f.next()?, f.next()?, f.next()?])
    })
}

/// Every map there is, as its key, its name and how many regions it has: the world, the continents, and the countries.
pub fn list() -> impl Iterator<Item = (&'static str, &'static str, usize)> {
    lines().map(|[key, name, n, _]| (key, name, n.parse().unwrap_or(0)))
}

/// The map `key` names.
pub fn area(key: &str) -> Option<Area> {
    lines().find(|l| l[0].eq_ignore_ascii_case(key)).and_then(|l| serde_json::from_str(l[3]).ok())
}
