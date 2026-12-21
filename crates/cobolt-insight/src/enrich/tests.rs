// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

use super::geo::{Country, Subdivision};
use super::*;
use crate::formula::Value;

fn look(p: &dyn Provider, input: &str, column: &str) -> Option<String> {
    let at = p.outputs().iter().position(|o| o.name == column).unwrap_or_else(|| panic!("{} has no {column}", p.name()));
    match &p.lookup(&[Value::Text(input.into())]).unwrap()[at] {
        Value::Text(t) => Some(t.clone()),
        Value::Null => None,
        v => panic!("{v:?}"),
    }
}

fn provider(name: &str) -> &'static dyn Provider {
    *builtin().iter().find(|p| p.name() == name).unwrap()
}

#[test]
fn a_country_is_found_by_any_code_or_name_and_answers_its_reference_columns() {
    let c = provider("geo.country");
    for input in ["BR", "br", "BRA", "76", "076", "Brazil", "Brasil", "brésil", "ブラジル", "巴西", " BRAZIL "] {
        assert_eq!(look(c, input, "country_code").as_deref(), Some("BR"), "{input}");
    }
    assert_eq!(look(c, "BR", "region_name").as_deref(), Some("Americas"));
    assert_eq!(look(c, "BR", "subregion_name").as_deref(), Some("South America"));
    assert_eq!(look(c, "BR", "currency").as_deref(), Some("BRL"));
    assert_eq!(look(c, "PT", "time_zone").as_deref(), None, "Portugal has three zones, so none is the one");
    assert!(look(c, "PT", "time_zones").unwrap().contains("Europe/Lisbon"));
    assert_eq!(look(c, "Japan", "time_zone").as_deref(), Some("Asia/Tokyo"));
    assert_eq!(look(c, "México", "country_name_pt").as_deref(), Some("México"));
    assert_eq!(look(c, "Mexico", "country_code3").as_deref(), Some("MEX"), "accents fold");
    assert_eq!(look(c, "Côte d’Ivoire", "country_code").as_deref(), Some("CI"));
    assert_eq!(look(c, "UK", "country_code").as_deref(), Some("GB"), "CLDR's short name");
    assert_eq!(look(c, "Germany", "region_name").as_deref(), Some("Europe"));
}

#[test]
fn what_names_no_country_answers_null_and_never_a_guess() {
    let c = provider("geo.country");
    for input in ["", "ZZ", "EU", "Atlantis", "999"] {
        assert_eq!(look(c, input, "country_code"), None, "{input}");
    }
    assert_eq!(c.lookup(&[Value::Null]).unwrap(), vec![Value::Null; c.outputs().len()]);
    assert_eq!(look(c, "Congo", "country_code").as_deref(), Some("CG"), "ISO's short name, and Spanish's and Portuguese's");
    assert_eq!(look(c, "Congo - Kinshasa", "country_code").as_deref(), Some("CD"));
}

#[test]
fn a_subdivision_is_found_by_its_code_or_a_name_no_other_has() {
    let s = provider("geo.subdivision");
    for input in ["BR-SP", "br-sp", "BRSP", "São Paulo", "Sao Paulo"] {
        assert_eq!(look(s, input, "subdivision_code").as_deref(), Some("BR-SP"), "{input}");
    }
    assert_eq!(look(s, "US-CA", "subdivision_name").as_deref(), Some("California"));
    assert_eq!(look(s, "US-CA", "country_name").as_deref(), Some("United States"));
    assert_eq!(look(s, "Distrito Federal", "subdivision_code"), None, "Brazil's and Mexico's: ambiguous");
    assert_eq!(look(s, "BR-DF", "subdivision_name").as_deref(), Some("Federal District"));
    assert_eq!(look(s, "XX-99", "subdivision_code"), None);
}

#[test]
fn the_pack_holds_every_country_with_its_codes_and_region() {
    for code in ["US", "CN", "IN", "NG", "AU", "AQ", "XK", "VA", "SS"] {
        let r = Country::find(code).unwrap_or_else(|| panic!("{code}"));
        assert!(!r[1].is_empty() && !r[3].is_empty() && !r[10].is_empty(), "{code}: {r:?}");
    }
    assert!(Subdivision::find("GB-ENG").is_some());
    // Every country has a 3-letter code, a name in each language, a region and a subregion.
    let (header, rows) = read_csv(include_str!("../../../../assets/insight-reference/geo/countries.csv")).unwrap();
    assert_eq!(rows.len(), 250);
    for r in &rows {
        for (i, h) in header.iter().enumerate().filter(|(_, h)| ["code3", "name", "name_es", "name_pt", "name_ja", "name_zh", "name_fr", "region", "subregion"].contains(&h.as_str())) {
            assert!(!r[i].is_empty(), "{} has no {h}", r[0]);
        }
    }
}

#[test]
fn the_catalogue_tells_the_studio_what_each_provider_reads_adds_and_answers_from() {
    let c = catalogue(builtin());
    let geo = &c[0];
    assert_eq!(geo["name"], "geo.country");
    assert_eq!(geo["tier"], 1);
    assert_eq!(geo["inputs"][0]["name"], "country");
    assert_eq!(geo["outputs"].as_array().unwrap().len(), 16);
    assert_eq!(geo["outputs"][0]["sensitivity"], "none");
    assert_eq!(geo["sources"][0]["licence"], "Unicode-3.0");
    assert_eq!(c[1]["name"], "geo.subdivision");
}

#[test]
fn csv_reads_quotes_commas_and_line_breaks_and_refuses_ragged_rows() {
    let (h, rows) = read_csv("a,b\r\n\"x, y\",\"say \"\"hi\"\"\"\n\"two\nlines\",\n").unwrap();
    assert_eq!(h, ["a", "b"]);
    assert_eq!(rows, [vec!["x, y".to_string(), "say \"hi\"".into()], vec!["two\nlines".into(), String::new()]]);
    assert_eq!(read_csv("a,b\n1\n").unwrap_err(), "Row 2 has 1 fields; the header has 2.");
    assert!(read_csv("a\n\"open").is_err());
    assert_eq!(fold("Côte d’Ivoire"), "cotedivoire");
    assert_eq!(fold("Åland Islands"), "alandislands");
    assert_eq!(fold("日本"), "日本");
}
