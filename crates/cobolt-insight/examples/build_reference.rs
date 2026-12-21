// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Builds the geographic reference pack (spec 118 T10) that the tier 1 enrichment providers read, from:
//!
//! - Unicode CLDR's JSON (Unicode License v3): `codeMappings.json`, `territoryContainment.json`,
//!   `currencyData.json`, `territories-<lang>.json` for the IDE's six languages and `subdivisions-en.json`;
//! - the IANA time zone database's `iso3166.tab` and `zone.tab` (public domain).
//!
//! ```text
//! cargo run -p cobolt-insight --example build_reference -- <cldr folder> <zoneinfo folder> <tzdata version> <out folder>
//! ```
//!
//! It writes `countries.csv` and `subdivisions.csv`. `SOURCES.md` beside them (written by hand) names the release
//! of each source and the SHA-256 of each file read; rebuild with the same files and the CSVs come out the same.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const LANGS: [&str; 5] = ["es", "pt", "ja", "zh", "fr"];

fn read_json(dir: &Path, name: &str) -> Value {
    let p = dir.join(name);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn read_tab(path: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| l.split('\t').map(str::to_string).collect()).collect()
}

/// One CSV field, quoted when it has to be.
fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn line(fields: &[&str]) -> String {
    let mut l = fields.iter().map(|f| field(f)).collect::<Vec<_>>().join(",");
    l.push('\n');
    l
}

fn names(dir: &Path, lang: &str) -> BTreeMap<String, String> {
    let v = read_json(dir, &format!("territories-{lang}.json"));
    let t = &v["main"][lang]["localeDisplayNames"]["territories"];
    t.as_object().expect("territories").iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [cldr, zoneinfo, tzversion, out] = &args[..] else {
        eprintln!("usage: build_reference <cldr folder> <zoneinfo folder> <tzdata version> <out folder>");
        std::process::exit(2);
    };
    let (cldr, zoneinfo, out) = (PathBuf::from(cldr), PathBuf::from(zoneinfo), PathBuf::from(out));

    // ISO 3166-1 as the time zone database lists it: the countries, with an English name.
    let iso: BTreeMap<String, String> = read_tab(&zoneinfo.join("iso3166.tab")).into_iter().map(|r| (r[0].clone(), r[1].clone())).collect();
    let mut zones: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in read_tab(&zoneinfo.join("zone.tab")) {
        zones.entry(r[0].clone()).or_default().push(r[2].clone());
    }

    // The UN M49 tree, without the groupings (EU, Latin America…) and the deprecated entries.
    let tc = read_json(&cldr, "territoryContainment.json");
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in tc["supplemental"]["territoryContainment"].as_object().expect("territoryContainment") {
        if k.contains("-status-") || v["_grouping"].as_str() == Some("true") {
            continue;
        }
        for c in v["_contains"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            parent.insert(c.to_string(), k.clone());
        }
    }
    let codes = &read_json(&cldr, "codeMappings.json")["supplemental"]["codeMappings"];
    let currencies = &read_json(&cldr, "currencyData.json")["supplemental"]["currencyData"]["region"];
    let en = names(&cldr, "en");
    let others: Vec<BTreeMap<String, String>> = LANGS.iter().map(|l| names(&cldr, l)).collect();

    // A country is a territory of ISO 3166-1 (or Kosovo, which CLDR and most data use as XK) that M49 places.
    let countries: BTreeSet<String> = parent.keys().filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_uppercase())).filter(|c| iso.contains_key(*c) || *c == "XK").cloned().collect();
    let mut csv = line(&[
        "code", "code3", "numeric", "name", "name_es", "name_pt", "name_ja", "name_zh", "name_fr", "region_code", "region", "subregion_code", "subregion",
        "currency", "time_zone", "time_zones", "aliases",
    ]);
    for c in &countries {
        let sub = parent[c].clone();
        let mut region = sub.clone();
        while let Some(p) = parent.get(&region).filter(|p| p.as_str() != "001") {
            region = p.clone();
        }
        let currency = currencies[c]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .flat_map(|o| o.iter())
            .find(|(_, d)| d.get("_to").is_none() && d["_tender"].as_str() != Some("false"))
            .map(|(code, _)| code.clone())
            .unwrap_or_default();
        let z = zones.get(c).cloned().unwrap_or_default();
        let single = if z.len() == 1 { z[0].clone() } else { String::new() };
        let name = en.get(c).cloned().unwrap_or_else(|| iso[c].clone());
        let mut aliases: BTreeSet<String> = BTreeSet::new();
        for (k, v) in &en {
            if k.starts_with(&format!("{c}-alt-")) {
                aliases.insert(v.clone());
            }
        }
        if let Some(n) = iso.get(c).filter(|n| **n != name) {
            aliases.insert(n.clone());
        }
        let localized: Vec<String> = others.iter().map(|m| m.get(c).cloned().unwrap_or_default()).collect();
        let s = |k: &str| codes[c][k].as_str().unwrap_or_default().to_string();
        let row = [
            c.clone(), s("_alpha3"), s("_numeric"), name, localized[0].clone(), localized[1].clone(), localized[2].clone(), localized[3].clone(), localized[4].clone(),
            region.clone(), en.get(&region).cloned().unwrap_or_default(), sub.clone(), en.get(&sub).cloned().unwrap_or_default(), currency, single, z.join(" "),
            aliases.into_iter().collect::<Vec<_>>().join("|"),
        ];
        csv.push_str(&line(&row.iter().map(String::as_str).collect::<Vec<_>>()));
    }

    // ISO 3166-2: CLDR writes BR-SP as "brsp".
    let sd = read_json(&cldr, "subdivisions-en.json");
    let mut subs = line(&["code", "country", "name"]);
    let mut n = 0;
    for (k, v) in sd["subdivisions"]["localeDisplayNames"]["subdivisions"].as_object().expect("subdivisions") {
        let country = k[..2].to_ascii_uppercase();
        if k.len() < 3 || !countries.contains(&country) || k.contains('-') {
            continue;
        }
        let code = format!("{country}-{}", k[2..].to_ascii_uppercase());
        subs.push_str(&line(&[&code, &country, v.as_str().unwrap_or_default()]));
        n += 1;
    }

    std::fs::create_dir_all(&out).expect("out folder");
    std::fs::write(out.join("countries.csv"), csv).expect("countries.csv");
    std::fs::write(out.join("subdivisions.csv"), subs).expect("subdivisions.csv");
    println!("{} countries, {n} subdivisions, tzdata {tzversion}", countries.len());
}
