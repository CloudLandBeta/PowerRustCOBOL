// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Makes the maps the map visual draws, `boundaries.txt`, from two of Natural Earth's files (public domain), the ones
//! whose shores follow the large lakes:
//! `ne_50m_admin_0_countries_lakes.geojson` and `ne_10m_admin_1_states_provinces_lakes.geojson`.
//!
//! ```text
//! cargo run --release -p cobolt-insight --example build_boundaries -- <folder with both> <out folder>
//! ```
//!
//! `assets/insight-reference/geo/SOURCES.md` has the SHA-256 of each; with the same files the pack comes out the same.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use cobolt_insight::enrich::{fold, read_csv};
use cobolt_insight::maps::build::{area, polygons, Flat, Frame, Shape};
use cobolt_insight::maps::{Area, Point};
use serde_json::Value;

const LANGS: [&str; 6] = ["name_en", "name_es", "name_pt", "name_ja", "name_zh", "name_fr"];

/// The continents: key, name (Natural Earth's too), the point each is flat about, and the points it is seen between.
type Continent = (&'static str, &'static str, Point, &'static [Point]);
const CONTINENTS: [Continent; 6] = [
    ("africa", "Africa", (18.0, 2.0), &[(-25.5, 15.0), (58.0, -20.0), (18.0, 38.0), (18.0, -35.5)]),
    ("asia", "Asia", (90.0, 30.0), &[]),
    ("europe", "Europe", (15.0, 52.0), &[(-24.6, 65.5), (-9.8, 37.0), (44.0, 45.0), (15.0, 71.4), (24.0, 34.6)]),
    ("north-america", "North America", (-95.0, 45.0), &[]),
    ("oceania", "Oceania", (150.0, -20.0), &[(112.5, -25.0), (180.0, -17.0), (134.0, 8.0), (168.0, -47.8)]),
    ("south-america", "South America", (-60.0, -20.0), &[(-81.8, -5.0), (-34.5, -7.0), (-70.0, 13.0), (-69.0, -56.2)]),
];

/// Regions that go to a corner however near they are.
const FAR: [(&str, &[&str]); 1] = [("US", &["US-AK", "US-HI"])];

fn features(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let file: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    file["features"].as_array().expect("features").clone()
}

fn text<'a>(p: &'a Value, key: &str) -> &'a str {
    p[key].as_str().unwrap_or_default().trim()
}

/// The names there are besides `name` and `code`, each once however it is written.
fn others<'a>(name: &str, code: &str, all: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen: BTreeSet<String> = [name, code, code.split_once('-').map_or("", |c| c.1), ""].map(fold).into();
    all.into_iter().filter(|s| *s != "-99" && *s != "-1").filter(|s| seen.insert(fold(s))).map(str::to_string).collect()
}

fn put(out: &mut String, key: &str, a: &Area) {
    let json = serde_json::to_string(a).expect("an area is JSON");
    writeln!(out, "{key}\t{}\t{}\t{json}", a.name, a.regions.len()).unwrap();
}

/// Natural Earth has some regions in parts, each with the same code, or the same name and no code of its own (Australia's
/// far islands): each is one region here, called as its largest part is, so that data finds it.
fn whole(mut parts: Vec<(String, Shape)>) -> Vec<(String, Shape)> {
    let points = |s: &Shape| s.polygons.iter().flatten().map(Vec::len).sum::<usize>();
    parts.sort_by_key(|(_, s)| std::cmp::Reverse(points(s)));
    let mut out: Vec<(String, Shape)> = Vec::new();
    for (of, s) in parts {
        let same = |t: &Shape| if s.code.is_empty() || t.code.is_empty() { fold(&t.name) == fold(&s.name) } else { t.code == s.code };
        match out.iter_mut().find(|(_, t)| same(t)) {
            Some((_, t)) => {
                let names = std::iter::once(s.name.clone()).chain(s.also).filter(|n| *n != t.name && !t.also.contains(n)).collect::<Vec<_>>();
                t.also.extend(names);
                t.polygons.extend(s.polygons);
                if t.code.is_empty() {
                    t.code = s.code;
                }
            }
            None => out.push((of, s)),
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else { panic!("build_boundaries <folder with both files> <out folder>") };
    let mut out = String::from("# The map visual's areas, made by crates/cobolt-insight/examples/build_boundaries.rs from Natural Earth (public domain). Do not edit.\n");

    // The countries, with the names of the reference pack.
    let (_, rows) = read_csv(&std::fs::read_to_string(Path::new(to).join("countries.csv")).expect("countries.csv")).expect("countries.csv");
    let reference: BTreeMap<&str, &Vec<String>> = rows.iter().map(|r| (r[0].as_str(), r)).collect();
    let mut countries: Vec<(String, Shape)> = Vec::new();
    for f in features(&Path::new(from).join("ne_50m_admin_0_countries_lakes.geojson")) {
        let p = &f["properties"];
        let iso = text(p, "ISO_A2_EH");
        let known = reference.get(iso);
        let name = known.map_or(text(p, "NAME"), |r| &r[3]).to_string();
        let mut names: Vec<&str> = vec![text(p, "ISO_A3_EH")];
        names.extend(known.into_iter().flat_map(|r| r[2..9].iter().map(String::as_str)));
        names.extend(["NAME", "NAME_LONG", "FORMAL_EN", "ABBREV"].iter().map(|k| text(p, k)));
        names.extend(LANGS.iter().map(|l| text(p, &l.to_uppercase())));
        let code = if iso.len() == 2 { iso } else { "" };
        let also = others(&name, code, names);
        countries.push((text(p, "CONTINENT").to_string(), Shape { name, code: code.into(), also, polygons: polygons(&f["geometry"]) }));
    }
    let mut countries = whole(countries);
    countries.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    let world: Vec<Shape> = countries.iter().filter(|(c, _)| c != "Antarctica").map(|(_, s)| s.clone()).collect();
    put(&mut out, "world", &area("World", &world, Flat::World(11.0), Frame::default()).expect("the world"));
    for (key, name, (lon, lat), reaches) in CONTINENTS {
        // Russia is in both.
        let of = |c: &str, s: &Shape| c == name || (key == "asia" && s.code == "RU");
        let shapes: Vec<Shape> = countries.iter().filter(|(c, s)| of(c, s)).map(|(_, s)| s.clone()).collect();
        put(&mut out, key, &area(name, &shapes, Flat::About(lon, lat), Frame { reaches, ..Frame::default() }).expect(name));
    }

    // Each country by its states, and by the larger regions they are in where those are few and all of them have one.
    let mut states: BTreeMap<String, Vec<(String, Shape)>> = BTreeMap::new();
    for f in features(&Path::new(from).join("ne_10m_admin_1_states_provinces_lakes.geojson")) {
        let p = &f["properties"];
        let code = text(p, "iso_3166_2");
        // A code Natural Earth made up ends in a tilde.
        let code = if code.ends_with('~') || code.starts_with('-') { "" } else { code };
        let name = [text(p, "name"), text(p, "name_en"), code].into_iter().find(|s| !s.is_empty()).unwrap_or_default().to_string();
        if name.is_empty() || text(p, "iso_a2").len() != 2 || text(p, "iso_a2").starts_with('-') {
            continue;
        }
        let mut names: Vec<&str> = LANGS.iter().map(|l| text(p, l)).collect();
        names.extend(text(p, "name_alt").split('|').map(str::trim));
        names.extend([text(p, "postal"), text(p, "gn_name"), text(p, "abbrev")]);
        let also = others(&name, code, names);
        states.entry(text(p, "iso_a2").into()).or_default().push((text(p, "region").into(), Shape { name, code: code.into(), also, polygons: polygons(&f["geometry"]) }));
    }
    let mut named: Vec<(String, String)> = states.keys().map(|c| (reference.get(c.as_str()).map_or(c.clone(), |r| r[3].clone()), c.clone())).collect();
    named.sort();
    for (name, code) in named {
        let mut of = whole(states.remove(&code).unwrap_or_default());
        if of.len() < 2 {
            continue;
        }
        of.sort_by(|a, b| (&a.1.name, &a.1.code).cmp(&(&b.1.name, &b.1.code)));
        let far = FAR.iter().find(|(c, _)| *c == code).map_or(&[][..], |(_, f)| f);
        let shapes: Vec<Shape> = of.iter().map(|(_, s)| s.clone()).collect();
        put(&mut out, &code, &area(&name, &shapes, Flat::Mercator, Frame { far, ..Frame::default() }).unwrap_or_else(|e| panic!("{name}: {e}")));
        let mut larger: BTreeMap<&str, Shape> = BTreeMap::new();
        for (region, s) in &of {
            larger.entry(region).or_insert_with(|| Shape { name: region.clone(), ..Shape::default() }).polygons.extend(s.polygons.clone());
        }
        if larger.len() > 2 && larger.len() * 2 < of.len() && !larger.contains_key("") {
            let shapes: Vec<Shape> = larger.into_values().collect();
            put(&mut out, &format!("{code}.regions"), &area(&name, &shapes, Flat::Mercator, Frame::default()).unwrap_or_else(|e| panic!("{name}: {e}")));
        }
    }
    let to = Path::new(to).join("boundaries.txt");
    std::fs::write(&to, &out).unwrap_or_else(|e| panic!("{}: {e}", to.display()));
    println!("{}: {} bytes, {} maps", to.display(), out.len(), out.lines().count() - 1);
}
