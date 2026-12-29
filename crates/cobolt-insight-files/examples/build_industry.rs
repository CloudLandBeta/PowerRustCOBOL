// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Builds the industry reference pack (spec 118 T11) that `industry.naics` and `industry.sic` read, from three files of
//! the United States Census Bureau (works of the US government, public domain):
//!
//! - `2-6 digit_2022_Codes.xlsx`: every code of NAICS 2022 with its title;
//! - `1987_SIC_to_2002_NAICS.xls`: every four-digit industry of SIC 1987 with its title and notes;
//! - `sic88_97.txt`: SIC 1987 as County Business Patterns prints it, with its divisions, major groups and groups.
//!
//! ```text
//! cargo run -p cobolt-insight-files --example build_industry -- <folder with the three files> <out folder>
//! ```
//!
//! It writes `naics.csv` and `sic.csv`. `SOURCES.md` beside them (written by hand) has the SHA-256 of each file read;
//! with the same files the CSVs come out the same.

use calamine::{open_workbook_auto, Data, Reader};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Major groups County Business Patterns leaves out, since it counts no farm, railroad, post office, household or
/// government office: their titles in the SIC Manual of 1987, and the manual's code for what no industry fits.
const FROM_THE_MANUAL: [(&str, &str); 14] = [
    ("01", "Agricultural production, crops"),
    ("02", "Agricultural production, livestock and animal specialties"),
    ("40", "Railroad transportation"),
    ("43", "United States Postal Service"),
    ("88", "Private households"),
    ("91", "Executive, legislative, and general government, except finance"),
    ("92", "Justice, public order, and safety"),
    ("93", "Public finance, taxation, and monetary policy"),
    ("94", "Administration of human resource programs"),
    ("95", "Administration of environmental quality and housing programs"),
    ("96", "Administration of economic programs"),
    ("97", "National security and international affairs"),
    ("99", "Nonclassifiable establishments"),
    ("9999", "Nonclassifiable establishments"),
];

/// The divisions of SIC 1987: the last major group of each, its letter and its title.
const DIVISIONS: [(&str, &str, &str); 11] = [
    ("09", "A", "Agriculture, forestry, and fishing"),
    ("14", "B", "Mining"),
    ("17", "C", "Construction"),
    ("39", "D", "Manufacturing"),
    ("49", "E", "Transportation, communications, electric, gas, and sanitary services"),
    ("51", "F", "Wholesale trade"),
    ("59", "G", "Retail trade"),
    ("67", "H", "Finance, insurance, and real estate"),
    ("89", "I", "Services"),
    ("97", "J", "Public administration"),
    ("99", "K", "Nonclassifiable establishments"),
];

fn cell(c: Option<&Data>) -> String {
    let text = match c {
        Some(Data::Float(n)) => format!("{n:.0}"),
        Some(d) => d.to_string(),
        None => String::new(),
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first sheet's rows, after its headings.
fn sheet(path: &Path) -> Vec<Vec<String>> {
    let mut book = open_workbook_auto(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let first = book.sheet_names().first().cloned().expect("a sheet");
    let range = book.worksheet_range(&first).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    range.rows().skip(1).map(|r| (0..4).map(|i| cell(r.get(i))).collect()).collect()
}

/// One CSV field, quoted when it has to be.
fn field(s: &str) -> String {
    if s.contains([',', '"']) {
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

fn naics(dir: &Path) -> (String, usize) {
    let mut out = line(&["code", "title"]);
    let mut n = 0;
    for r in sheet(&dir.join("2-6 digit_2022_Codes.xlsx")).iter().filter(|r| !r[1].is_empty()) {
        assert!(r[1].chars().all(|c| c.is_ascii_digit() || c == '-') && !r[2].is_empty(), "a row of NAICS: {r:?}");
        out.push_str(&line(&[&r[1], &r[2]]));
        n += 1;
    }
    (out, n)
}

/// A title of the concordance without the notes in brackets that say which part of the industry a row is about, and
/// with `n.e.c.` written as County Business Patterns writes it.
fn without_notes(title: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0usize);
    for c in title.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",");
    let words = words.trim_end_matches([',', ' ', '-', ';']).to_string();
    ["Not Elsewhere Classified", "NEC", "N.E.C.", "nec"].iter().fold(words, |w, n| match w.strip_suffix(n) {
        Some(head) if head.ends_with([' ', ',']) => format!("{}, n.e.c.", head.trim_end_matches([' ', ','])),
        _ => w,
    })
}

fn sic(dir: &Path) -> (String, usize) {
    // The titles County Business Patterns prints: `1000` a major group, `1010` a group, `1041` an industry.
    let path = dir.join("sic88_97.txt");
    let text = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    for l in String::from_utf8_lossy(&text).lines().filter(|l| l.len() > 6) {
        let (code, title) = (&l[..4], l[4..].trim());
        if !code.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let code = if code.ends_with("00") { &code[..2] } else { code.strip_suffix('0').unwrap_or(code) };
        titles.insert(code.to_string(), title.to_string());
    }
    for (code, title) in FROM_THE_MANUAL {
        titles.entry(code.to_string()).or_insert_with(|| title.to_string());
    }
    // The industries: the concordance's title, the shortest of its rows (the others say more about a part of the
    // industry). County Business Patterns has no title for an industry that is the only one of its group.
    let mut industries: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in sheet(&dir.join("1987_SIC_to_2002_NAICS.xls")) {
        if let Ok(n) = r[0].parse::<u32>() {
            industries.entry(format!("{n:04}")).or_default().push(without_notes(&r[1]));
        }
    }
    for (code, names) in &industries {
        let shortest = names.iter().filter(|n| !n.is_empty()).min_by_key(|n| (n.len(), n.to_string()));
        if let Some(t) = shortest {
            if let Some(was) = titles.insert(code.clone(), t.clone()).filter(|_| std::env::var_os("COMPARE").is_some()) {
                println!("{code}\t{was}\t{t}");
            }
        }
    }
    let mut out = line(&["code", "title", "division", "division_title"]);
    for (code, title) in &titles {
        let (_, letter, division) = DIVISIONS.iter().find(|(last, ..)| &code[..2] <= *last).expect("a division");
        assert!(titles.contains_key(&code[..2]), "{code} has no major group");
        out.push_str(&line(&[code, title, letter, division]));
    }
    (out, titles.len())
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let [dir, out] = &args[..] else {
        eprintln!("usage: build_industry <folder with the three files> <out folder>");
        std::process::exit(2);
    };
    std::fs::create_dir_all(out).expect("out folder");
    for (file, (csv, n)) in [("naics.csv", naics(dir)), ("sic.csv", sic(dir))] {
        std::fs::write(out.join(file), csv).unwrap_or_else(|e| panic!("{file}: {e}"));
        println!("{file}: {n} codes");
    }
}
