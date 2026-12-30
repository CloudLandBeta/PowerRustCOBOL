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
    assert_eq!(look(c, "PT", "time_zone").as_deref(), Some("Europe/Lisbon"), "three zones; CLDR's primary one");
    assert!(look(c, "PT", "time_zones").unwrap().contains("Atlantic/Azores"));
    assert_eq!(look(c, "UA", "time_zone").as_deref(), Some("Europe/Kyiv"), "CLDR's Europe/Kiev, as tzdata names it");
    assert_eq!(look(c, "AR", "time_zone").as_deref(), Some("America/Argentina/Buenos_Aires"), "one metazone");
    assert_eq!(look(c, "US", "time_zone"), None, "several zones and no main one: no guess");
    assert_eq!(look(c, "BR", "time_zone"), None);
    assert_eq!(look(c, "Japan", "time_zone").as_deref(), Some("Asia/Tokyo"));
    assert_eq!(look(c, "México", "country_name_pt").as_deref(), Some("México"));
    assert_eq!(look(c, "Mexico", "country_code3").as_deref(), Some("MEX"), "accents fold");
    assert_eq!(look(c, "Côte d’Ivoire", "country_code").as_deref(), Some("CI"));
    assert_eq!(look(c, "UK", "country_code").as_deref(), Some("GB"), "CLDR's short name");
    assert_eq!(look(c, "Germany", "region_name").as_deref(), Some("Europe"));
    for input in ["Deutschland", "Germania", "Niemcy", "Германия", "ألمانيا", "독일", "जर्मनी"] {
        assert_eq!(look(c, input, "country_code").as_deref(), Some("DE"), "{input}: a name of another language");
    }
    assert_eq!(look(c, "Deutschland", "country_name").as_deref(), Some("Germany"), "it answers in the six languages");
    assert_eq!(look(c, "Regno Unito", "country_code").as_deref(), Some("GB"));
    assert_eq!(look(c, "RU", "country_code").as_deref(), Some("RU"), "Romanian's short name for the UK is not kept");
    assert_eq!(look(c, "Kongo", "country_code"), None, "both Congos' name in other languages");
}

#[test]
fn a_name_of_another_language_never_hides_a_country_by_its_shown_names() {
    let (header, rows) = read_csv(include_str!("../../../../assets/insight-reference/geo/countries.csv")).unwrap();
    let shown: Vec<usize> = ["name", "name_es", "name_pt", "name_ja", "name_zh", "name_fr"].iter().map(|h| header.iter().position(|x| x == h).unwrap()).collect();
    let mut by_name: std::collections::HashMap<String, std::collections::BTreeSet<&str>> = Default::default();
    for r in &rows {
        for &i in &shown {
            by_name.entry(super::fold(&r[i])).or_default().insert(&r[0]);
        }
    }
    for r in &rows {
        for &i in &shown {
            let f = super::fold(&r[i]);
            if !f.is_empty() && by_name[&f].len() == 1 {
                assert_eq!(Country::find(&r[i]).map(|x| x[0].as_str()), Some(r[0].as_str()), "{}: {}", header[i], r[i]);
            }
        }
    }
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

/// What `geo.coordinates` tells of a point: its country, subdivision and time zone.
fn at(lat: &str, lon: &str) -> [Option<String>; 3] {
    let p = provider("geo.coordinates");
    let dec = |v: &str| Value::Number(crate::decimal::Dec::parse(v).unwrap());
    let row = p.lookup(&[dec(lat), dec(lon)]).unwrap();
    ["country_code", "subdivision_code", "time_zone"].map(|c| match &row[p.outputs().iter().position(|o| o.name == c).unwrap()] {
        Value::Text(t) => Some(t.clone()),
        Value::Null => None,
        v => panic!("{v:?}"),
    })
}

#[test]
fn a_place_is_found_by_its_latitude_and_longitude() {
    for (lat, lon, country, subdivision, zone, city) in [
        ("-22.9068", "-43.1729", "BR", "BR-RJ", None, "Rio de Janeiro"),
        ("-23.5505", "-46.6333", "BR", "BR-SP", None, "São Paulo"),
        ("40.7128", "-74.0060", "US", "", None, "New York, across the river from New Jersey"),
        ("36.1699", "-115.1398", "US", "US-NV", None, "Las Vegas"),
        ("21.3069", "-157.8583", "US", "US-HI", None, "Honolulu"),
        ("61.2181", "-149.9003", "US", "US-AK", None, "Anchorage"),
        ("40.4168", "-3.7038", "ES", "ES-M", Some("Europe/Madrid"), "Madrid"),
        ("48.8566", "2.3522", "FR", "FR-75C", Some("Europe/Paris"), "Paris"),
        ("35.6762", "139.6503", "JP", "JP-13", Some("Asia/Tokyo"), "Tokyo"),
        ("39.9042", "116.4074", "CN", "CN-BJ", Some("Asia/Shanghai"), "Beijing"),
        ("-33.8688", "151.2093", "AU", "AU-NSW", None, "Sydney"),
        ("46.4825", "30.7233", "UA", "UA-51", Some("Europe/Kyiv"), "Odesa"),
        ("44.95", "34.10", "UA", "UA-43", Some("Europe/Kyiv"), "Simferopol, by ISO 3166-2"),
        ("18.4655", "-66.1057", "PR", "", Some("America/Puerto_Rico"), "San Juan"),
        ("4.9224", "-52.3135", "GF", "", Some("America/Cayenne"), "Cayenne"),
        ("43.7384", "7.4246", "", "", None, "Monaco, all of it near France"),
    ] {
        let want = [country, subdivision].map(|s| Some(s.to_string()).filter(|s| !s.is_empty()));
        let [c, s, z] = at(lat, lon);
        assert_eq!([c, s], want, "{city}");
        assert_eq!(z.as_deref(), zone, "{city}");
    }
}

#[test]
fn a_point_near_a_border_or_at_sea_is_not_guessed() {
    assert_eq!(at("0", "0"), [None, None, None], "the middle of the ocean");
    assert_eq!(at("35.19", "33.36"), [None, None, None], "Nicosia, on the line across Cyprus");
    assert_eq!(at("9.56", "44.06"), [None, None, None], "Hargeisa, whose country ISO 3166 does not say");
    assert_eq!(at("31.75", "-106.487"), [None, None, None], "El Paso, by the river");
    assert_eq!(at("-23.99", "-46.25")[0].as_deref(), Some("BR"), "just off Santos");
    assert_eq!(at("91", "0"), [None, None, None]);
    assert_eq!(at("0", "181"), [None, None, None]);
    let p = provider("geo.coordinates");
    assert!(p.lookup(&[Value::Null, Value::Null]).unwrap().iter().all(|v| *v == Value::Null));
    assert!(p.lookup(&[Value::Text("north".into()), Value::Text("4".into())]).unwrap().iter().all(|v| *v == Value::Null));
}

/// Every place's own inside says its code back, or nothing where it is all border.
#[test]
fn the_outlines_are_whole_and_fast_to_ask() {
    let t = std::time::Instant::now();
    let mut found = std::collections::BTreeSet::new();
    let mut asked = 0;
    for lat in (-88..90).step_by(2) {
        for lon in (-180..180).step_by(4) {
            asked += 1;
            if let Some((c, _)) = super::place::find(f64::from(lat) + 0.37, f64::from(lon) + 0.61) {
                found.insert(c);
            }
        }
    }
    println!("{asked} points in {:?}, {} countries", t.elapsed(), found.len());
    assert!(found.len() > 100, "{found:?}");
    for c in ["BR", "US", "CA", "RU", "CN", "AU", "IN", "AR", "ZA", "AQ", "GL"] {
        assert!(found.contains(c), "{c}");
    }
}

#[test]
fn an_industry_is_found_by_its_naics_code_or_title() {
    let n = provider("industry.naics");
    for input in ["541511", " 541511 ", "Custom Computer Programming Services", "custom computer-programming services"] {
        assert_eq!(look(n, input, "naics_code").as_deref(), Some("541511"), "{input}");
    }
    assert_eq!(look(n, "541511", "naics_sector").as_deref(), Some("Professional, Scientific, and Technical Services"));
    assert_eq!(look(n, "541511", "naics_subsector_code").as_deref(), Some("541"));
    assert_eq!(look(n, "541511", "naics_group").as_deref(), Some("Computer Systems Design and Related Services"));
    // Three sectors have several two-digit numbers.
    for input in ["31", "32", "33", "31-33", "Manufacturing"] {
        assert_eq!(look(n, input, "naics_code").as_deref(), Some("31-33"), "{input}");
    }
    assert_eq!(look(n, "336411", "naics_sector_code").as_deref(), Some("31-33"));
    assert_eq!(look(n, "31", "naics_subsector"), None, "a sector has no subsector");
    assert_eq!(look(n, "336", "naics_group_code"), None, "nor a subsector a group");
    // One title for a level and the only one below it: the most detailed answers.
    assert_eq!(look(n, "Soybean Farming", "naics_code").as_deref(), Some("111110"));
    assert_eq!(look(n, "111110", "naics_title").as_deref(), Some("Soybean Farming"));
    let number = n.lookup(&[Value::Number(crate::decimal::Dec::from_i64(722511))]).unwrap();
    assert_eq!(number[0], Value::Text("722511".into()), "a column of numbers");
}

#[test]
fn an_industry_is_found_by_its_sic_code_or_title() {
    let s = provider("industry.sic");
    assert_eq!(look(s, "7371", "sic_title").as_deref(), Some("Computer Programming Services"));
    assert_eq!(look(s, "7371", "sic_group_code").as_deref(), Some("737"));
    assert_eq!(look(s, "7371", "sic_major_group").as_deref(), Some("Business services"));
    assert_eq!(look(s, "7371", "sic_division_code").as_deref(), Some("I"));
    assert_eq!(look(s, "Computer programming services", "sic_code").as_deref(), Some("7371"));
    assert_eq!(look(s, "0111", "sic_title").as_deref(), Some("Wheat"));
    assert_eq!(look(s, "111", "sic_code").as_deref(), Some("0111"), "a column of numbers lost the zero");
    assert_eq!(look(s, "131", "sic_code"), None, "group 131, or cotton's 0131: no guess");
    assert_eq!(look(s, "9999", "sic_division").as_deref(), Some("Nonclassifiable establishments"));
    assert_eq!(look(s, "4011", "sic_major_group").as_deref(), Some("Railroad transportation"));
}

#[test]
fn what_names_no_industry_answers_null_and_never_a_guess() {
    for (p, column, inputs) in [
        ("industry.naics", "naics_code", ["", "454110", "99999", "7", "Unicorns", "5415110"]),
        ("industry.sic", "sic_code", ["", "7", "0000", "Unicorns", "73710", "-"]),
    ] {
        for input in inputs {
            assert_eq!(look(provider(p), input, column), None, "{p}: {input}");
        }
        assert_eq!(provider(p).lookup(&[Value::Null]).unwrap(), vec![Value::Null; 8]);
    }
}

#[test]
fn the_industry_pack_holds_every_code_each_under_its_groups() {
    let (_, naics) = read_csv(include_str!("../../../../assets/insight-reference/industry/naics.csv")).unwrap();
    assert_eq!((naics.len(), naics.iter().filter(|r| r[0].len() == 6).count()), (2125, 1012));
    let (_, sic) = read_csv(include_str!("../../../../assets/insight-reference/industry/sic.csv")).unwrap();
    assert_eq!(sic.iter().filter(|r| r[0].len() == 4).count(), 1004 + 1, "the industries of SIC 1987, and 9999");
    for (name, rows, upper) in [
        ("naics", &naics, &["naics_sector", "naics_subsector", "naics_group"][..]),
        ("sic", &sic, &["sic_division", "sic_major_group"][..]),
    ] {
        let p = provider(&format!("industry.{name}"));
        // Three digits that are a group and, with the zero a number loses, an industry: neither answers.
        let two_ways = |code: &str| name == "sic" && code.len() == 3 && rows.iter().any(|r| r[0] == format!("0{code}"));
        for r in rows {
            let want = (!two_ways(&r[0])).then(|| r[1].clone());
            assert_eq!(look(p, &r[0], &format!("{name}_title")), want, "{r:?}");
            if r[0].len() >= 4 && !r[0].contains('-') {
                assert!(upper.iter().all(|c| look(p, &r[0], c).is_some()), "{r:?} has a level without a title");
            }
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

mod tables {
    use super::super::table::{RefTable, Table};
    use crate::flow::{Provider, Sensitivity};
    use crate::formula::Value;
    use crate::model::ColumnType;

    fn table(cref: &str, csv: &str) -> Result<Table, String> {
        Table::new(RefTable::from_toml(cref)?, csv.as_bytes())
    }

    const POSTAL: &str = r#"
format = 1
name = "postal_regions"
label = "Postal code to sales region"
file = "postal_regions.csv"
key = ["postal_code"]
source = "Finance, the 2026 territory plan"
licence = "LicenseRef-Internal"
release = "2026-12-01"

[[columns]]
name = "quota"
type = "decimal"

[[columns]]
name = "manager"
sensitivity = "personal"
"#;

    const POSTAL_CSV: &str = "postal_code,region,quota,manager\n01000,South-East,1250.50,Ana Souza\n20000, Rio ,900,Bruno Lima\n,Nowhere,1,X\n";

    fn get(t: &Table, inputs: &[&str]) -> Vec<Value> {
        t.lookup(&inputs.iter().map(|i| Value::Text(i.to_string())).collect::<Vec<_>>()).unwrap()
    }

    /// Spec 118 T12, T18: a column the descriptor does not give a sensitivity is as sensitive as its name says, as a
    /// data source's is, and what its rows say too is what adding the table proposes; a level given stands, even none.
    #[test]
    fn an_undeclared_column_is_read_by_its_name_and_its_rows_propose_more() {
        let cref = "format = 1\nname = \"contacts\"\nfile = \"contacts.csv\"\nkey = [\"code\"]\n\n[[columns]]\nname = \"phone\"\nsensitivity = \"none\"\n";
        let csv = "code,email,phone,reach\nA,a@x.com,+55 21 99999-0000,b@y.org\nB,c@x.com,+55 21 98888-0000,d@y.org\nC,e@x.com,+55 21 97777-0000,f@y.org\n";
        let t = table(cref, csv).unwrap();
        let levels: Vec<(String, Sensitivity)> = t.outputs().into_iter().map(|o| (o.name, o.sensitivity)).collect();
        assert_eq!(levels, [("email".into(), Sensitivity::Personal), ("phone".into(), Sensitivity::Unrestricted), ("reach".into(), Sensitivity::Unrestricted)]);
        let proposed: Vec<(String, Sensitivity)> = t.proposed().into_iter().map(|(n, f)| (n, f.sensitivity)).collect();
        assert_eq!(proposed, [("email".into(), Sensitivity::Personal), ("reach".into(), Sensitivity::Personal)], "phone's none stands");
    }

    #[test]
    fn a_table_is_found_by_its_key_and_answers_typed_columns_with_their_sensitivity() {
        let t = table(POSTAL, POSTAL_CSV).unwrap();
        assert_eq!(t.name(), "ref.postal_regions");
        assert_eq!(t.inputs(), [("postal_code".to_string(), ColumnType::Text)]);
        let outs = t.outputs();
        assert_eq!(outs.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["region", "quota", "manager"]);
        assert_eq!((outs[1].ty, outs[2].sensitivity, outs[0].sensitivity), (ColumnType::Decimal, Sensitivity::Personal, Sensitivity::Unrestricted));
        let row = get(&t, &[" 01000 "]);
        assert_eq!(row[0], Value::Text("South-East".into()));
        assert_eq!(row[1].to_text().as_deref(), Some("1250.5"));
        assert_eq!(get(&t, &["99999"]), vec![Value::Null; 3]);
        assert_eq!(get(&t, &[""]), vec![Value::Null; 3], "the blank key row is never found");
        assert_eq!(t.len(), 2);
        let s = &t.sources()[0];
        assert_eq!((s.name.as_str(), s.release.as_str(), s.licence.as_str()), ("Finance, the 2026 territory plan", "2026-12-01", "LicenseRef-Internal"));
        assert_eq!(t.about(), "Postal code to sales region");
    }

    #[test]
    fn folded_and_multi_column_keys() {
        let t = table(
            "format = 1\nname = \"rates\"\nfile = \"rates.csv\"\nkey = [\"country\", \"state\"]\nmatch = \"folded\"\n",
            "country,state,rate\nBrasil,São Paulo,18\nBrasil,Rio de Janeiro,20\n",
        )
        .unwrap();
        assert_eq!(t.inputs().len(), 2);
        assert_eq!(get(&t, &["BRASIL", "sao paulo"])[0], Value::Text("18".into()));
        assert_eq!(get(&t, &["Brasil", "Minas"])[0], Value::Null);
    }

    #[test]
    fn an_ip_range_table_finds_the_range_an_address_is_in() {
        let t = table(
            "format = 1\nname = \"ip_country\"\nfile = \"ip_country.csv\"\nkey = [\"ip_range_start\", \"ip_range_end\"]\nmatch = \"ip_range\"\nlicence = \"PDDL-1.0\"\n",
            "ip_range_start,ip_range_end,country_code\n1.0.0.0,1.0.0.255,AU\n1.0.1.0,1.0.3.255,CN\n2001:200::,2001:200:ffff:ffff:ffff:ffff:ffff:ffff,JP\n",
        )
        .unwrap();
        assert_eq!(t.inputs(), [("ip".to_string(), ColumnType::Text)]);
        for (ip, want) in [("1.0.0.7", Some("AU")), ("1.0.2.200", Some("CN")), ("1.0.4.1", None), ("0.0.0.1", None), ("2001:200::1", Some("JP")), ("::ffff:1.0.0.9", Some("AU")), ("not an ip", None)] {
            assert_eq!(get(&t, &[ip])[0].to_text().as_deref(), want, "{ip}");
        }
    }

    const WATCHED: &str = "format = 1\nname = \"watched\"\nfile = \"watched.csv\"\nkey = [\"party\"]\nmatch = \"screening\"\nrelease = \"2026-12-18\"\n";
    const WATCHED_CSV: &str = "party,entry,programs\n\"ZORVANE MARITIME CO., LTD.\",101,ALPHA\nZorvane Shipping,101,ALPHA\n\"VOSTRIKEN, Pavlo\",102,BETA\n\"VOSTRIKEN, Pavlo\",103,GAMMA\n";

    /// Spec 118 AC5: a listed name is flagged, with the list's date; one that is not listed carries the date too, so
    /// it is seen to have been screened; a blank one was not.
    #[test]
    fn a_screening_table_flags_a_listed_name_with_the_lists_date() {
        let t = table(WATCHED, WATCHED_CSV).unwrap();
        assert_eq!(t.inputs(), [("name".to_string(), ColumnType::Text)]);
        let outs = t.outputs();
        assert_eq!(outs.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["listed", "match_score", "listed_name", "entry", "programs", "list_date"]);
        assert!(outs.iter().filter(|o| ["listed", "match_score", "listed_name", "list_date"].contains(&o.name.as_str())).all(|o| o.sensitivity == Sensitivity::Internal));
        let text = |inputs: &[&str]| get(&t, inputs).iter().map(|v| v.to_text().unwrap_or_default()).collect::<Vec<_>>();
        assert_eq!(text(&["Zorvane Maritime"]), ["true", "100", "ZORVANE MARITIME CO., LTD.", "101", "ALPHA", "2026-12-18"]);
        assert_eq!(text(&["Pavlo Vostriken"]), ["true", "100", "VOSTRIKEN, Pavlo", "102", "BETA", "2026-12-18"], "two entries of one name: the first");
        assert_eq!(text(&["Northwind Traders"]), ["false", "", "", "", "", "2026-12-18"]);
        assert_eq!(get(&t, &["  "]), vec![Value::Null; 6]);
        assert_eq!(t.lookup(&[Value::Null]).unwrap(), vec![Value::Null; 6]);
        assert!(t.proposed().iter().all(|(n, _)| n != "listed_name"));
    }

    #[test]
    fn a_screening_tables_descriptor_is_checked() {
        let with = |line: &str| RefTable::from_toml(&format!("{WATCHED}{line}\n"));
        assert_eq!(with("threshold = 95").unwrap().threshold, Some(95));
        assert!(with("threshold = 20").unwrap_err().contains("from 60 to 100"));
        assert!(RefTable::from_toml(&format!("{}threshold = 90\n", WATCHED.replace("screening", "folded"))).unwrap_err().contains("only a screening table"));
        assert!(RefTable::from_toml(&WATCHED.replace("2026-12-18", "December")).unwrap_err().contains("the list's date"));
        assert!(RefTable::from_toml(&WATCHED.replace("[\"party\"]", "[\"party\", \"entry\"]")).unwrap_err().contains("one column"));
        assert!(table(WATCHED, "party,Listed\nA,1\n").unwrap_err().contains("rename it"));
    }

    #[test]
    fn a_table_that_could_answer_twice_or_was_changed_is_refused() {
        let dup = table(POSTAL, "postal_code,region,quota,manager\n01000,A,1,x\n01000,B,2,y\n").unwrap_err();
        assert_eq!(dup, "postal_regions.csv: rows 2 and 3 have the same key, 01000; a lookup must find one row.");
        let ip = "format = 1\nname = \"ip\"\nfile = \"ip.csv\"\nkey = [\"a\", \"b\"]\nmatch = \"ip_range\"\n";
        assert!(table(ip, "a,b,c\n1.0.0.0,1.0.0.255,AU\n1.0.0.128,1.0.1.0,CN\n").unwrap_err().contains("rows 2 and 3 overlap"));
        assert!(table(ip, "a,b,c\n1.0.0.9,1.0.0.1,AU\n").unwrap_err().contains("is not a range"));
        let signed = format!("{POSTAL}\nsha256 = \"{}\"\n", "0".repeat(64)).replace("\n[[columns]]", "\nsha256 = \"\"\n[[columns]]");
        assert!(RefTable::from_toml(&signed).is_err(), "sha256 twice");
        let signed = POSTAL.replacen("release = \"2026-12-01\"", &format!("release = \"2026-12-01\"\nsha256 = \"{}\"", "0".repeat(64)), 1);
        assert!(table(&signed, POSTAL_CSV).unwrap_err().contains("is not the file that was installed"));
        assert!(table(&POSTAL.replace("name = \"manager\"", "name = \"boss\""), POSTAL_CSV).unwrap_err().contains("has no column boss"));
        assert!(table(&POSTAL.replace("[\"postal_code\"]", "[\"zip\"]"), POSTAL_CSV).unwrap_err().contains("has no column zip"));
        assert!(RefTable::from_toml(&POSTAL.replace("postal_regions\"\nlabel", "Postal\"\nlabel")).unwrap_err().contains("lower case"));
        assert!(RefTable::from_toml(&POSTAL.replace("postal_regions.csv", "../x.csv")).is_err());
        assert!(RefTable::from_toml(&POSTAL.replace("format = 1", "format = 2")).is_err());
        assert!(RefTable::from_toml(&format!("{POSTAL}\nsurprise = 1\n").replace("\n[[columns]]\nname = \"quota\"", "\nsurprise2 = 1\n[[columns]]\nname = \"quota\"")).is_err());
    }

    #[test]
    fn a_flow_enriches_from_a_project_table_and_carries_it_to_the_run() {
        use crate::flow::{Curated, Flow};
        use std::sync::Arc;
        let providers = crate::enrich::Providers::with_tables(vec![Arc::new(table(POSTAL, POSTAL_CSV).unwrap())]);
        let ds = vec![crate::model::DataSource::from_toml(include_str!("../../tests/fixtures/TARGETS.cdsrc")).unwrap()];
        let f = Flow::from_json(
            r#"{ "format": 1, "name": "zones", "nodes": [
                { "id": "t", "kind": "source", "source": "TARGETS" },
                { "id": "k", "kind": "calculate", "inputs": ["t"], "columns": [{ "name": "zip", "formula": "IF([region] = \"East\", \"01000\", \"20000\")" }] },
                { "id": "e", "kind": "enrich", "inputs": ["k"], "provider": "ref.postal_regions", "map": { "postal_code": "zip" }, "add": { "zone": "region", "who": "manager" } },
                { "id": "out", "kind": "output", "inputs": ["e"], "fields": [{ "column": "zone", "label": "Zone", "role": "dimension" }, { "column": "who", "label": "Manager", "role": "dimension" }] } ] }"#,
        )
        .unwrap();
        let c = Curated::new(f.clone(), &ds, &providers).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(c.field("who").unwrap().sensitivity, Sensitivity::Personal, "the table's declaration reaches the curated field");
        assert!(Curated::new(f, &ds, &crate::enrich::Providers::product()).unwrap_err()[0].message.contains("no enrichment provider ref.postal_regions"));
        let mut read = |_: &str, cols: &[String]| -> Result<crate::exec::Rows, String> {
            Ok(vec![
                cols.iter().map(|c| Some(if c == "region" { "East".to_string() } else if c == "month" { "2026-01".into() } else { "1".into() })).collect(),
                cols.iter().map(|c| Some(if c == "region" { "West".to_string() } else if c == "month" { "2026-01".into() } else { "2".into() })).collect(),
            ])
        };
        let refs = c.providers.refs();
        let cx = crate::flow::FlowContext { sources: &ds, providers: &refs };
        let t = crate::flow::run(&c.flow, &c.analysis, &cx, None, &mut read, &crate::formula::EvalContext::now()).unwrap();
        let rows: Vec<Vec<Option<String>>> = t.rows;
        assert_eq!(rows, [vec![Some("South-East".to_string()), Some("Ana Souza".into())], vec![Some("Rio".to_string()), Some("Bruno Lima".into())]]);
    }
}

#[test]
fn a_source_column_is_as_sensitive_as_declared_or_named_and_a_lookup_from_it_is_too() {
    use crate::flow::{Curated, Flow};
    let ds = vec![crate::model::DataSource::from_toml(
        r#"format = 1
name = "SUPPLIERS"
kind = "csv"
path = "suppliers.csv"
[table]
name = "suppliers"
[[table.columns]]
name = "supplier"
type = "text"
[[table.columns]]
name = "owner_full_name"
type = "text"
[[table.columns]]
name = "contact_email"
type = "text"
sensitivity = "none"
[[table.columns]]
name = "spend"
type = "decimal"
sensitivity = "internal"
"#,
    )
    .unwrap()];
    let f = Flow::from_json(
        r#"{ "format": 1, "name": "spend", "nodes": [
            { "id": "s", "kind": "source", "source": "SUPPLIERS" },
            { "id": "a", "kind": "enrich", "inputs": ["s"], "provider": "name.organization", "map": { "name": "supplier" }, "add": { "company": "organization_name", "form": "legal_form" } },
            { "id": "b", "kind": "enrich", "inputs": ["a"], "provider": "name.organization", "map": { "name": "owner_full_name" }, "add": { "owner": "organization_key" } },
            { "id": "out", "kind": "output", "inputs": ["b"], "fields": [
                { "column": "company", "label": "Company", "role": "dimension" }, { "column": "form", "label": "Form", "role": "dimension" },
                { "column": "owner", "label": "Owner", "role": "dimension" }, { "column": "contact_email", "label": "Contact", "role": "dimension" },
                { "column": "spend", "label": "Spend", "role": "measure", "agg": "sum" } ] } ] }"#,
    )
    .unwrap();
    let c = Curated::new(f, &ds, &crate::enrich::Providers::product()).unwrap_or_else(|p| panic!("{p:?}"));
    let s = |n: &str| c.field(n).unwrap().sensitivity;
    assert_eq!(s("company"), Sensitivity::Unrestricted);
    assert_eq!(s("owner"), Sensitivity::Personal, "derived from a column whose name says it holds people's names");
    assert_eq!(s("contact_email"), Sensitivity::Unrestricted, "the developer declared it");
    assert_eq!(s("spend"), Sensitivity::Internal);
    let refs = c.providers.refs();
    let cx = crate::flow::FlowContext { sources: &ds, providers: &refs };
    let mut read = |_: &str, cols: &[String]| -> Result<crate::exec::Rows, String> {
        Ok(vec![cols.iter().map(|c| Some(match c.as_str() { "supplier" => "ACME WIDGETS, LTD.".to_string(), "owner_full_name" => "Ana Lima".into(), "contact_email" => "ana@example.com".into(), _ => "10".into() })).collect()])
    };
    let t = crate::flow::run(&c.flow, &c.analysis, &cx, None, &mut read, &crate::formula::EvalContext::now()).unwrap();
    assert_eq!(t.rows[0][..3], [Some("Acme Widgets".to_string()), Some("Ltd".into()), Some("analima".into())]);
}
