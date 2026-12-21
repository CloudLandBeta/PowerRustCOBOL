// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Builds the geographic reference pack (spec 118 T10) that the tier 1 enrichment providers read, from:
//!
//! - Unicode CLDR's JSON (Unicode License v3): `codeMappings.json`, `territoryContainment.json`,
//!   `currencyData.json`, `metaZones.json`, `primaryZones.json`, `territories-<lang>.json` for the IDE's six
//!   languages and for the 26 more of [`MATCH_LANGS`], and `subdivisions-en.json`;
//! - the IANA time zone database's `iso3166.tab`, `zone.tab` and compiled zone files (public domain).
//!
//! ```text
//! cargo run -p cobolt-insight --example build_reference -- <cldr folder> <zoneinfo folder> <tzdata version> <out folder>
//! ```
//!
//! It writes `countries.csv` and `subdivisions.csv`. `SOURCES.md` beside them (written by hand) names the release
//! of each source and the SHA-256 of each file read; rebuild with the same files and the CSVs come out the same.

use cobolt_insight::enrich::fold;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const LANGS: [&str; 5] = ["es", "pt", "ja", "zh", "fr"];

/// More languages whose names a country is found by, for matching only: they are not columns of the pack.
const MATCH_LANGS: [&str; 26] = [
    "ar", "bn", "ca", "cs", "da", "de", "el", "fa", "fi", "he", "hi", "hu", "id", "it", "ko", "ms", "nb", "nl", "pl", "ro", "ru", "sv", "th", "tr", "uk", "vi",
];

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

/// CLDR names a zone by its older ID where tzdata has renamed it (`Europe/Kiev`, `Europe/Kyiv`). The two are one
/// zone when tzdata links them, so their compiled files are the same bytes; `zones` are `zone.tab`'s IDs.
fn tz_id(zoneinfo: &Path, cldr_id: &str, zones: &[String]) -> Option<String> {
    if zones.iter().any(|z| z == cldr_id) {
        return Some(cldr_id.to_string());
    }
    let bytes = std::fs::read(zoneinfo.join(cldr_id)).ok()?;
    let same: Vec<&String> = zones.iter().filter(|z| std::fs::read(zoneinfo.join(z.as_str())).ok().as_ref() == Some(&bytes)).collect();
    match same[..] {
        [z] => Some(z.clone()),
        _ => None,
    }
}

/// The zones of CLDR's `metazoneInfo` and the metazones each uses today (no `_to`), by CLDR zone ID.
fn current_metazones(tree: &Value, prefix: &str, out: &mut BTreeMap<String, BTreeSet<String>>) {
    for (k, v) in tree.as_object().into_iter().flatten() {
        let id = format!("{prefix}{k}");
        match v {
            Value::Array(uses) => {
                let now = uses.iter().map(|u| &u["usesMetazone"]).filter(|u| u.get("_to").is_none()).filter_map(|u| u["_mzone"].as_str());
                out.insert(id, now.map(str::to_string).collect());
            }
            _ => current_metazones(v, &format!("{id}/"), out),
        }
    }
}

/// The main time zone of a country with several: the one CLDR's `primaryZones` names, else, when all its zones
/// keep one metazone's time today, the zone CLDR maps that metazone to for the country (or for the world, if that
/// zone is the country's). None when neither says: a guess would be worse than no answer.
fn main_zone(
    zoneinfo: &Path, country: &str, zones: &[String], primary: &Value, metazone_of: &BTreeMap<String, BTreeSet<String>>,
    map_zone: &BTreeMap<(String, String), String>,
) -> Option<String> {
    if let Some(p) = primary[country].as_str() {
        return tz_id(zoneinfo, p, zones);
    }
    // Each zone.tab zone's metazones today, through the CLDR ID that is the same zone.
    let mut kept: BTreeSet<&BTreeSet<String>> = BTreeSet::new();
    for z in zones {
        let now = match metazone_of.get(z) {
            Some(now) => now,
            None => metazone_of.iter().find(|(k, _)| tz_id(zoneinfo, k, std::slice::from_ref(z)).is_some())?.1,
        };
        kept.insert(now);
    }
    let [one] = kept.into_iter().collect::<Vec<_>>()[..] else { return None };
    let [mz] = one.iter().collect::<Vec<_>>()[..] else { return None };
    let zone = map_zone.get(&(mz.clone(), country.to_string())).or_else(|| map_zone.get(&(mz.clone(), "001".to_string())))?;
    tz_id(zoneinfo, zone, zones)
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
    let more: Vec<BTreeMap<String, String>> = MATCH_LANGS.iter().map(|l| names(&cldr, l)).collect();
    let primary = read_json(&cldr, "primaryZones.json")["supplemental"]["primaryZones"].clone();
    let mz = read_json(&cldr, "metaZones.json");
    let mut metazone_of = BTreeMap::new();
    current_metazones(&mz["supplemental"]["metaZones"]["metazoneInfo"]["timezone"], "", &mut metazone_of);
    let map_zone: BTreeMap<(String, String), String> = mz["supplemental"]["metaZones"]["metazones"]
        .as_array()
        .expect("metazones")
        .iter()
        .map(|e| &e["mapZone"])
        .map(|m| ((m["_other"].as_str().unwrap_or_default().to_string(), m["_territory"].as_str().unwrap_or_default().to_string()), m["_type"].as_str().unwrap_or_default().to_string()))
        .collect();

    // A country is a territory of ISO 3166-1 (or Kosovo, which CLDR and most data use as XK) that M49 places.
    let countries: BTreeSet<String> = parent.keys().filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_uppercase())).filter(|c| iso.contains_key(*c) || *c == "XK").cloned().collect();
    // The names a country is shown by (its six languages, CLDR's other English names, ISO's): a name of another
    // language that is one of these for another country is left out, so it can never hide that country.
    let own_names = |c: &str| -> BTreeSet<String> {
        let alt = en.iter().filter(|(k, _)| k.starts_with(&format!("{c}-alt-"))).map(|(_, v)| v);
        let shown = en.get(c).into_iter().chain(others.iter().filter_map(|m| m.get(c))).chain(alt).chain(iso.get(c));
        shown.map(|n| fold(n)).filter(|f| !f.is_empty()).collect()
    };
    let mut shown_by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for c in &countries {
        for f in own_names(c) {
            shown_by.entry(f).or_default().insert(c.clone());
        }
    }
    let (mut main_zones, mut more_names) = (0, 0);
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
        let single = match &z[..] {
            [one] => one.clone(),
            _ => main_zone(&zoneinfo, c, &z, &primary, &metazone_of, &map_zone).inspect(|_| main_zones += 1).unwrap_or_default(),
        };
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
        let mut known = own_names(c);
        for m in &more {
            let alt = m.iter().filter(|(k, _)| k.starts_with(&format!("{c}-alt-"))).map(|(_, v)| v);
            // A short form of two or three Latin letters (Romanian's `RU` for the United Kingdom) reads as a code.
            let names = m.get(c).into_iter().chain(alt).filter(|n| n.chars().count() > 3 || !n.chars().all(|ch| ch.is_ascii_alphabetic()));
            for n in names {
                let f = fold(n);
                let elsewhere = shown_by.get(&f).is_some_and(|cs| cs.iter().any(|o| o != c));
                if !f.is_empty() && !elsewhere && known.insert(f) {
                    aliases.insert(n.clone());
                    more_names += 1;
                }
            }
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
    println!("{} countries ({main_zones} with a main zone among several, {more_names} names of other languages), {n} subdivisions, tzdata {tzversion}", countries.len());
}
