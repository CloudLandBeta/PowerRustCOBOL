// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The industry reference pack (spec 118 T11): the codes of NAICS 2022 and SIC 1987 with their titles, from the United
//! States Census Bureau (`assets/insight-reference/industry/SOURCES.md` names each file and its SHA-256).
//!
//! A value is matched by its code, else by its title folded ([`super::fold`]). One title often names a group and the
//! only industry in it (`Soybean Farming` is 11111 and 111110): the most detailed code answers. A title that two
//! different branches share finds nothing, and so does a code of another edition: a lookup never answers a guess.

use super::geo::{answer, text};
use super::{column, fold, read_csv, Provenance};
use crate::flow::{Provider, ProviderColumn};
use crate::formula::Value;
use crate::model::ColumnType;
use std::collections::HashMap;
use std::sync::OnceLock;

const NAICS: &str = include_str!("../../../../assets/insight-reference/industry/naics.csv");
const SIC: &str = include_str!("../../../../assets/insight-reference/industry/sic.csv");

const NAICS_OUTPUTS: [&str; 8] = [
    "naics_code",
    "naics_title",
    "naics_sector_code",
    "naics_sector",
    "naics_subsector_code",
    "naics_subsector",
    "naics_group_code",
    "naics_group",
];

const SIC_OUTPUTS: [&str; 8] = [
    "sic_code",
    "sic_title",
    "sic_division_code",
    "sic_division",
    "sic_major_group_code",
    "sic_major_group",
    "sic_group_code",
    "sic_group",
];

fn census(name: &str, release: &str) -> Vec<Provenance> {
    vec![Provenance {
        name: name.into(),
        release: release.into(),
        licence: "LicenseRef-Public-Domain".into(),
        url: "https://www.census.gov/naics/".into(),
        attribution: None,
    }]
}

/// The titles by code, and the code each folded title finds; a title of two branches finds none.
struct Codes {
    titles: HashMap<String, String>,
    by_title: HashMap<String, Option<String>>,
}

impl Codes {
    fn new() -> Codes {
        Codes { titles: HashMap::new(), by_title: HashMap::new() }
    }

    fn add(&mut self, code: &str, title: &str) {
        self.titles.insert(code.to_string(), title.to_string());
        self.by_title
            .entry(fold(title))
            .and_modify(|had| {
                *had = had.take().and_then(|h| {
                    let deeper = if h.len() >= code.len() { (h.clone(), code) } else { (code.to_string(), h.as_str()) };
                    deeper.0.starts_with(deeper.1).then_some(deeper.0)
                });
            })
            .or_insert_with(|| Some(code.to_string()));
    }

    fn title(&self, code: &str) -> Option<&str> {
        self.titles.get(code).map(String::as_str)
    }

    fn by_title(&self, title: &str) -> Option<&str> {
        self.by_title.get(&fold(title)).and_then(|c| c.as_deref())
    }

    /// A code and its title, or two empty values.
    fn pair(&self, code: Option<&str>) -> [String; 2] {
        match code.and_then(|c| self.title(c).map(|t| (c, t))) {
            Some((c, t)) => [c.to_string(), t.to_string()],
            None => [String::new(), String::new()],
        }
    }
}

fn digits(v: &str) -> bool {
    !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())
}

/// NAICS, and the sector of each of its first two digits: three sectors have more than one (`31-33`).
fn naics() -> &'static (Codes, HashMap<String, String>) {
    static CODES: OnceLock<(Codes, HashMap<String, String>)> = OnceLock::new();
    CODES.get_or_init(|| {
        let (header, rows) = read_csv(NAICS).expect("the pack's naics.csv");
        assert_eq!(header, ["code", "title"], "naics.csv's columns");
        let (mut codes, mut sectors) = (Codes::new(), HashMap::new());
        for r in &rows {
            codes.add(&r[0], &r[1]);
            if let Some((a, b)) = r[0].split_once('-') {
                let range = a.parse::<u32>().expect("a sector")..=b.parse::<u32>().expect("a sector");
                sectors.extend(range.map(|n| (n.to_string(), r[0].clone())));
            } else if r[0].len() == 2 {
                sectors.insert(r[0].clone(), r[0].clone());
            }
        }
        (codes, sectors)
    })
}

/// SIC, and the letter and title of the division of each major group.
fn sic() -> &'static (Codes, HashMap<String, [String; 2]>) {
    static CODES: OnceLock<(Codes, HashMap<String, [String; 2]>)> = OnceLock::new();
    CODES.get_or_init(|| {
        let (header, rows) = read_csv(SIC).expect("the pack's sic.csv");
        assert_eq!(header, ["code", "title", "division", "division_title"], "sic.csv's columns");
        let (mut codes, mut divisions) = (Codes::new(), HashMap::new());
        for r in &rows {
            codes.add(&r[0], &r[1]);
            if r[0].len() == 2 {
                divisions.insert(r[0].clone(), [r[2].clone(), r[3].clone()]);
            }
        }
        (codes, divisions)
    })
}

/// `industry.naics`: an industry from its NAICS 2022 code, of two to six digits, or its title.
pub struct Naics;

impl Naics {
    /// The code a value names, as NAICS writes it (`31` is `31-33`).
    pub fn find(value: &str) -> Option<&'static str> {
        let (codes, sectors) = naics();
        let v = value.trim();
        if digits(v) {
            let code = if v.len() == 2 { sectors.get(v)?.as_str() } else { v };
            return codes.titles.get_key_value(code).map(|(c, _)| c.as_str());
        }
        codes.titles.get_key_value(v).map(|(c, _)| c.as_str()).or_else(|| codes.by_title(v))
    }

    fn row(code: &str) -> Vec<String> {
        let (codes, sectors) = naics();
        let part = |n: usize| (digits(code) && code.len() >= n).then(|| &code[..n]);
        let sector = sectors.get(&code[..2]).map(String::as_str);
        [codes.pair(Some(code)), codes.pair(sector), codes.pair(part(3)), codes.pair(part(4))].concat()
    }
}

impl Provider for Naics {
    fn name(&self) -> &str {
        "industry.naics"
    }
    fn about(&self) -> String {
        "An industry's NAICS 2022 code and title, with its sector, subsector and industry group, from the code or the title.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("industry".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        NAICS_OUTPUTS.iter().map(|o| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        census("North American Industry Classification System", "2022")
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        let row = inputs.first().and_then(text).as_deref().and_then(Naics::find).map(Naics::row);
        Ok(answer(row.as_deref(), NAICS_OUTPUTS.len()))
    }
}

/// `industry.sic`: an industry from its SIC 1987 code, of two to four digits, or its title.
pub struct Sic;

impl Sic {
    /// The code a value names. A column of numbers drops the zero of `0111`, so three digits are read both ways; when
    /// both are codes (`131` is a group and cotton's `0131`) neither is chosen.
    pub fn find(value: &str) -> Option<&'static str> {
        let (codes, _) = sic();
        let v = value.trim();
        let known = |c: &str| codes.titles.get_key_value(c).map(|(c, _)| c.as_str());
        if !digits(v) {
            return codes.by_title(v);
        }
        match (known(v), if v.len() == 3 { known(&format!("0{v}")) } else { None }) {
            (Some(_), Some(_)) => None,
            (a, b) => a.or(b),
        }
    }

    fn row(code: &str) -> Vec<String> {
        let (codes, divisions) = sic();
        let division = divisions.get(&code[..2]).cloned().unwrap_or_default();
        let group = (code.len() >= 3).then(|| &code[..3]);
        [codes.pair(Some(code)), division, codes.pair(Some(&code[..2])), codes.pair(group)].concat()
    }
}

impl Provider for Sic {
    fn name(&self) -> &str {
        "industry.sic"
    }
    fn about(&self) -> String {
        "An industry's SIC 1987 code and title, with its division, major group and group, from the code or the title.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("industry".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        SIC_OUTPUTS.iter().map(|o| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        census("Standard Industrial Classification", "1987")
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        let row = inputs.first().and_then(text).as_deref().and_then(Sic::find).map(Sic::row);
        Ok(answer(row.as_deref(), SIC_OUTPUTS.len()))
    }
}
