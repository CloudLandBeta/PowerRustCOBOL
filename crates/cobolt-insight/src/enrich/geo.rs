// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The geographic reference pack (spec 118 T10): countries and their subdivisions, from Unicode CLDR 49 and the
//! IANA time zone database 2026f (`assets/insight-reference/geo/SOURCES.md` names each file and its SHA-256).
//!
//! A value is matched by its code first, then by any of its names folded ([`super::fold`]): a country's names in
//! the six languages it answers in, and in 26 more for matching only (`aliases`). A name that two
//! countries (or two subdivisions) share matches neither, so a lookup never answers a guess; a value that matches
//! nothing answers NULL in every column.

use super::{column, fold, read_csv, Provenance};
use crate::flow::{Provider, ProviderColumn};
use crate::formula::Value;
use crate::model::ColumnType;
use std::collections::HashMap;
use std::sync::OnceLock;

const COUNTRIES: &str = include_str!("../../../../assets/insight-reference/geo/countries.csv");
const SUBDIVISIONS: &str = include_str!("../../../../assets/insight-reference/geo/subdivisions.csv");

/// The pack's country columns, in the CSV's order, and the name each takes as a provider output. `aliases` follows
/// them in the file: more names, for matching only.
const COUNTRY_COLUMNS: [(&str, &str); 16] = [
    ("code", "country_code"),
    ("code3", "country_code3"),
    ("numeric", "country_numeric"),
    ("name", "country_name"),
    ("name_es", "country_name_es"),
    ("name_pt", "country_name_pt"),
    ("name_ja", "country_name_ja"),
    ("name_zh", "country_name_zh"),
    ("name_fr", "country_name_fr"),
    ("region_code", "region_code"),
    ("region", "region_name"),
    ("subregion_code", "subregion_code"),
    ("subregion", "subregion_name"),
    ("currency", "currency"),
    ("time_zone", "time_zone"),
    ("time_zones", "time_zones"),
];

/// The grid of `places.txt` ([`super::place`]), and the code there of a place whose country ISO 3166 does not say.
pub const STEPS_PER_DEGREE: f64 = 200.0;
pub const UNNAMED: &str = "?";

/// The outputs of `geo.subdivision`: the subdivision's three columns, then its country's name.
const SUBDIVISION_OUTPUTS: [&str; 4] = ["subdivision_code", "subdivision_name", "country_code", "country_name"];

fn sources() -> Vec<Provenance> {
    vec![
        Provenance {
            name: "Unicode CLDR".into(),
            release: "49.0.0".into(),
            licence: "Unicode-3.0".into(),
            url: "https://github.com/unicode-org/cldr-json".into(),
            attribution: None,
        },
        Provenance {
            name: "IANA time zone database".into(),
            release: "2026f".into(),
            licence: "LicenseRef-Public-Domain".into(),
            url: "https://www.iana.org/time-zones".into(),
            attribution: None,
        },
    ]
}

/// [`sources`], and where the outlines are from.
pub(super) fn place_sources() -> Vec<Provenance> {
    let mut all = sources();
    all.push(Provenance {
        name: "Natural Earth".into(),
        release: "2026-12-26".into(),
        licence: "LicenseRef-Public-Domain".into(),
        url: "https://www.naturalearthdata.com".into(),
        attribution: None,
    });
    all
}

/// A table's rows and the keys that find them; a key two rows share finds none.
pub(super) struct Index {
    rows: Vec<Vec<String>>,
    keys: HashMap<String, Option<usize>>,
}

impl Index {
    fn new() -> Index {
        Index { rows: Vec::new(), keys: HashMap::new() }
    }

    fn key(&mut self, k: String, row: usize) {
        self.keys.entry(k).and_modify(|r| if *r != Some(row) { *r = None }).or_insert(Some(row));
    }

    pub(super) fn by_code(&self, code: &str) -> Option<&[String]> {
        self.find(&code_key(&code.replace('-', "")))
    }

    fn find(&self, k: &str) -> Option<&[String]> {
        self.keys.get(k).copied().flatten().map(|r| self.rows[r].as_slice())
    }
}

/// The keys of the three kinds, so that a name never shadows a code: `c:br`, `n:076`, `t:brasil`.
fn code_key(code: &str) -> String {
    format!("c:{}", code.to_ascii_lowercase())
}

fn name_key(name: &str) -> Option<String> {
    let f = fold(name);
    (!f.is_empty()).then(|| format!("t:{f}"))
}

pub(super) fn countries() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let (header, rows) = read_csv(COUNTRIES).expect("the pack's countries.csv");
        assert!(COUNTRY_COLUMNS.iter().zip(&header).all(|((c, _), h)| c == h), "countries.csv's columns");
        let aliases = COUNTRY_COLUMNS.len();
        let mut ix = Index::new();
        for (i, r) in rows.into_iter().enumerate() {
            ix.key(code_key(&r[0]), i);
            if !r[1].is_empty() {
                ix.key(code_key(&r[1]), i);
            }
            if !r[2].is_empty() {
                ix.key(format!("n:{}", r[2]), i);
            }
            let names = r[3..9].iter().map(String::as_str).chain(r[aliases].split('|'));
            for k in names.filter_map(name_key).collect::<Vec<_>>() {
                ix.key(k, i);
            }
            ix.rows.push(r[..aliases].to_vec());
        }
        ix
    })
}

pub(super) fn subdivisions() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let (header, rows) = read_csv(SUBDIVISIONS).expect("the pack's subdivisions.csv");
        assert_eq!(header, ["code", "country", "name"], "subdivisions.csv's columns");
        let countries = countries();
        let mut ix = Index::new();
        for (i, r) in rows.into_iter().enumerate() {
            ix.key(code_key(&r[0].replace('-', "")), i);
            if let Some(k) = name_key(&r[2]) {
                ix.key(k, i);
            }
            let country = countries.find(&code_key(&r[1])).map(|c| c[3].clone()).unwrap_or_default();
            ix.rows.push(vec![r[0].clone(), r[2].clone(), r[1].clone(), country]);
        }
        ix
    })
}

pub(super) fn text(v: &Value) -> Option<String> {
    match v {
        Value::Text(t) => Some(t.trim().to_string()).filter(|t| !t.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub(super) fn answer(row: Option<&[String]>, width: usize) -> Vec<Value> {
    match row {
        Some(r) => r.iter().map(|v| if v.is_empty() { Value::Null } else { Value::Text(v.clone()) }).collect(),
        None => vec![Value::Null; width],
    }
}

/// `geo.country`: a country from its code or its name.
pub struct Country;

impl Country {
    /// The country a value names: a 2- or 3-letter code, a numeric code (`76` or `076`), or a name.
    pub fn find(value: &str) -> Option<&'static [String]> {
        let ix = countries();
        let v = value.trim();
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
            return v.parse::<u32>().ok().and_then(|n| ix.find(&format!("n:{n:03}")));
        }
        if (v.len() == 2 || v.len() == 3) && v.chars().all(|c| c.is_ascii_alphabetic()) {
            if let Some(r) = ix.find(&code_key(v)) {
                return Some(r);
            }
        }
        name_key(v).and_then(|k| ix.find(&k))
    }
}

impl Provider for Country {
    fn name(&self) -> &str {
        "geo.country"
    }
    fn about(&self) -> String {
        "A country's codes, names in six languages, UN region, currency and time zones, from its code or its name in any of 32 languages.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("country".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        COUNTRY_COLUMNS.iter().map(|(_, o)| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        sources()
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        Ok(answer(inputs.first().and_then(text).as_deref().and_then(Country::find), COUNTRY_COLUMNS.len()))
    }
}

/// `geo.subdivision`: a state, province or other ISO 3166-2 subdivision from its code or its name.
pub struct Subdivision;

impl Subdivision {
    /// The subdivision a value names: its code (`BR-SP`, `br-sp` or `BRSP`) or a name no other subdivision has.
    pub fn find(value: &str) -> Option<&'static [String]> {
        let ix = subdivisions();
        let v = value.trim();
        let compact: String = v.chars().filter(|c| !matches!(c, '-' | ' ' | '_')).collect();
        if compact.len() >= 3 && compact.len() <= 6 && compact.chars().all(|c| c.is_ascii_alphanumeric()) && compact[..2].chars().all(|c| c.is_ascii_alphabetic()) {
            if let Some(r) = ix.find(&code_key(&compact)) {
                return Some(r);
            }
        }
        name_key(v).and_then(|k| ix.find(&k))
    }
}

impl Provider for Subdivision {
    fn name(&self) -> &str {
        "geo.subdivision"
    }
    fn about(&self) -> String {
        "A state or province's ISO 3166-2 code, name and country, from its code or its name.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("subdivision".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        SUBDIVISION_OUTPUTS.iter().map(|o| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        sources()
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        Ok(answer(inputs.first().and_then(text).as_deref().and_then(Subdivision::find), SUBDIVISION_OUTPUTS.len()))
    }
}
