// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Makes `places.txt`, what `geo.coordinates` finds a country and a subdivision in, from one of Natural Earth's files
//! (public domain): `ne_10m_admin_1_states_provinces.geojson`.
//!
//! ```text
//! cargo run --release -p cobolt-insight --example build_places -- <folder with it> <out folder>
//! ```
//!
//! `assets/insight-reference/geo/SOURCES.md` has its SHA-256; with the same file the pack comes out the same.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cobolt_insight::enrich::geo::{STEPS_PER_DEGREE, UNNAMED};
use cobolt_insight::enrich::{fold, read_csv};
use cobolt_insight::maps::build::{in_degrees, polygons, Shape};
use serde_json::Value;

/// How far a line may move, in steps of the grid: about a kilometer, less than the source's own detail.
const MOVES: f64 = 2.0;

/// Territories with an ISO country code of their own, which Natural Earth has under another country's or none.
const TERRITORIES: [(&str, &str); 17] = [
    ("FR-GF", "GF"),
    ("FR-GP", "GP"),
    ("FR-MQ", "MQ"),
    ("FR-RE", "RE"),
    ("FR-YT", "YT"),
    ("FR-973", "GF"),
    ("FR-971", "GP"),
    ("FR-972", "MQ"),
    ("FR-974", "RE"),
    ("FR-976", "YT"),
    ("NO-21", "SJ"),
    ("NO-X01~", "BV"),
    ("NL-BQ1", "BQ"),
    ("NL-BQ2", "BQ"),
    ("NL-BQ3", "BQ"),
    ("-99-X14~", "CX"),
    ("-99-X15~", "CC"),
];

/// Codes that have changed since, of regions whose names here and in the reference pack are written differently.
const CHANGED: [(&str, &str); 42] = [
    ("CZ-JC", "CZ-31"),
    ("CZ-JM", "CZ-64"),
    ("CZ-KA", "CZ-41"),
    ("CZ-KR", "CZ-52"),
    ("CZ-LI", "CZ-51"),
    ("CZ-MO", "CZ-80"),
    ("CZ-OL", "CZ-71"),
    ("CZ-PA", "CZ-53"),
    ("CZ-PL", "CZ-32"),
    ("CZ-PR", "CZ-10"),
    ("CZ-ST", "CZ-20"),
    ("CZ-US", "CZ-42"),
    ("CZ-VY", "CZ-63"),
    ("CZ-ZL", "CZ-72"),
    ("EE-49", "EE-50"),
    ("EE-51", "EE-52"),
    ("EE-65", "EE-64"),
    ("EE-67", "EE-68"),
    ("EE-70", "EE-71"),
    ("EE-78", "EE-79"),
    ("EE-82", "EE-81"),
    ("EE-86", "EE-87"),
    ("FR-75", "FR-75C"),
    ("PH-MNL", "PH-00"),
    ("PL-DS", "PL-02"),
    ("PL-KP", "PL-04"),
    ("PL-LB", "PL-08"),
    ("PL-LD", "PL-10"),
    ("PL-LU", "PL-06"),
    ("PL-MA", "PL-12"),
    ("PL-MZ", "PL-14"),
    ("PL-OP", "PL-16"),
    ("PL-PD", "PL-20"),
    ("PL-PK", "PL-18"),
    ("PL-PM", "PL-22"),
    ("PL-SK", "PL-26"),
    ("PL-SL", "PL-24"),
    ("PL-WN", "PL-28"),
    ("PL-WP", "PL-30"),
    ("PL-ZP", "PL-32"),
    ("TW-TPQ", "TW-NWT"),
    ("ZA-NL", "ZA-KZN"),
];

/// Codes of an older list, or of Natural Earth's own, whose region is called as a smaller or another one is today: the
/// districts of Luxembourg as three of its cantons, Monaco as its old town.
const NOT_BY_NAME: [&str; 7] = ["AE-X01~", "AU-X02~", "LU-D", "LU-G", "LU-L", "MC-X01~", "SI-05"];

/// Codes that are right though their names here and in the reference pack are written differently (`Vinnytsya` and
/// `Podillia`): all of Ukraine's, and these.
const RIGHT: [&str; 2] = ["BY-MA", "FI-19"];

fn text<'a>(p: &'a Value, key: &str) -> &'a str {
    p[key].as_str().unwrap_or_default().trim()
}

/// Whether two folded names are of one place: one is in the other, or they start alike (`genova`, `genoa`).
fn alike(a: &str, b: &str) -> bool {
    let start = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    !a.is_empty() && !b.is_empty() && (a.contains(b) || b.contains(a) || start >= 4)
}

/// The one subdivision of `country` called exactly by one of `names`: `Kuyavia-Pomerania` is not `Pomerania`.
fn named<'a>(all: &'a BTreeMap<String, (String, String)>, country: &str, names: &[String]) -> Option<&'a str> {
    let mut of = all.iter().filter(|(_, (c, name))| c == country && names.iter().any(|n| n.len() > 3 && n == name));
    let (first, more) = (of.next(), of.next());
    first.filter(|_| more.is_none()).map(|(code, _)| code.as_str())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else { panic!("build_places <folder with the file> <out folder>") };
    let table = |name: &str| read_csv(&std::fs::read_to_string(Path::new(to).join(name)).expect(name)).expect(name).1;
    let countries: BTreeSet<String> = table("countries.csv").into_iter().map(|r| r[0].clone()).collect();
    let subdivisions: BTreeMap<String, (String, String)> = table("subdivisions.csv").into_iter().map(|r| (r[0].clone(), (r[1].clone(), fold(&r[2])))).collect();

    let path = Path::new(from).join("ne_10m_admin_1_states_provinces.geojson");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).expect("GeoJSON");
    let features = file["features"].as_array().expect("features");
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    for f in features {
        *times.entry(text(&f["properties"], "iso_3166_2")).or_default() += 1;
    }

    // Each region by what a point in it is told: a subdivision, only a country, or nothing.
    let mut places: BTreeMap<String, Shape> = BTreeMap::new();
    let (mut told, mut left, mut moved) = (0, Vec::new(), Vec::new());
    for f in features {
        let p = &f["properties"];
        let iso = text(p, "iso_3166_2");
        let iso = CHANGED.iter().find(|(old, _)| *old == iso).map_or(iso, |(_, now)| *now);
        // ISO 3166-2 says whose a region is; Natural Earth draws who holds it.
        let country = match TERRITORIES.iter().find(|(c, _)| *c == iso) {
            Some((_, c)) => *c,
            None if iso.starts_with("UA-") => "UA",
            None => text(p, "iso_a2"),
        };
        let country = if countries.contains(country) { country } else { UNNAMED };
        let names: Vec<String> = ["name", "name_en", "gn_name", "woe_name", "name_local", "name_es", "name_fr", "name_pt", "name_de", "name_it", "name_pl", "name_tr"]
            .iter()
            .map(|k| text(p, k))
            .chain(text(p, "name_alt").split('|'))
            .map(fold)
            .collect();
        // A code of an older list may be another place's today: the names must agree, unless the code is that of a larger
        // region several of these are parts of.
        let of = subdivisions.get(iso).filter(|(c, _)| c == country);
        let sure = |name: &str| times.get(iso).is_none_or(|n| *n > 1) || country == "UA" || RIGHT.contains(&iso) || names.iter().any(|n| alike(n, name));
        let code = match of {
            Some((_, name)) if sure(name) => iso,
            // A code that has changed since: the one subdivision of the country with one of these names.
            _ if NOT_BY_NAME.contains(&iso) => country,
            _ => named(&subdivisions, country, &names).unwrap_or(country),
        };
        if code != country {
            told += 1;
        } else {
            left.push(format!("{iso} {}", text(p, "name")));
        }
        if !iso.is_empty() && code != iso && code != country {
            moved.push(format!("{iso}>{code} {}", text(p, "name")));
        }
        places.entry(code.to_string()).or_insert_with(|| Shape { code: code.into(), ..Shape::default() }).polygons.extend(polygons(&f["geometry"]));
    }
    let have: BTreeSet<&str> = places.keys().map(|c| &c[..c.len().min(2)]).collect();
    println!("{told} of {} regions have a subdivision; {} do not: {}", features.len(), left.len(), left.join(", "));
    println!("found by name: {}", moved.join(", "));
    println!("no place in: {}", countries.iter().filter(|c| !have.contains(c.as_str())).cloned().collect::<Vec<_>>().join(", "));
    let shapes: Vec<Shape> = places.into_values().collect();
    let area = in_degrees(&shapes, STEPS_PER_DEGREE, MOVES).expect("the places");
    let mut out = String::from("# Where countries and subdivisions are, made by crates/cobolt-insight/examples/build_places.rs from Natural Earth (public domain). Do not edit.\n");
    out.push_str(&serde_json::to_string(&area).expect("an area is JSON"));
    out.push('\n');
    let to = Path::new(to).join("places.txt");
    std::fs::write(&to, &out).unwrap_or_else(|e| panic!("{}: {e}", to.display()));
    println!("{}: {} bytes, {} places", to.display(), out.len(), area.regions.len());
}
