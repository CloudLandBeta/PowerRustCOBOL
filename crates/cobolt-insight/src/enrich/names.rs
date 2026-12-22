// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `name.organization` (spec 118 R20): a company's name made comparable. Tier 1, rules only.
//!
//! - **Legal form.** A trailing legal form (`Inc.`, `Ltd`, `GmbH`, `S.A. de C.V.`, `Ltda`, `Sp. z o.o.`…), and
//!   the Japanese, Chinese and Korean ones before or after the name (`株式会社`, `有限公司`, `주식회사`), is taken
//!   off and answered on its own, in one spelling (`S.A.`, `SA` and `S/A` are `SA`).
//! - **Case.** A name written all in capitals or all in lower case is put in title case, connecting words
//!   (`of`, `and`, `de`, `da`…) in lower case, and, from capitals, the two- and three-letter words that are no
//!   connecting word kept in capitals (`IBM`, `BP`). A name in mixed case keeps its case: the writer chose it.
//! - **Punctuation.** Spaces are collapsed, stray quotes and trailing commas, periods and dashes dropped.
//! - **Key.** The name, folded ([`super::fold`]), without its legal form, a leading `the`, or `&` and `and`, so
//!   `ACME WIDGETS, LTD.` and `Acme Widgets Limited` have one key to join or count on.
//!
//! A two-letter form that is also a word (`ME`, `AS`, `AB`, `SA`…) is a legal form only when written with its dots
//! or slash (`S.A.`, `S/A`), or in capitals after a name that is not all capitals: `Call Me` and `ACME AS` keep their
//! last word. The forms are this file's own list, written by hand; ISO 20275 (GLEIF's Entity Legal Forms, CC0) is
//! the fuller reference a later release may read instead.

use super::{column, fold, Provenance};
use crate::flow::{Provider, ProviderColumn};
use crate::formula::Value;
use crate::model::ColumnType;

/// A legal form: how it is answered, its spellings folded, and whether it is also a word (see the module's notes).
struct Form {
    canonical: &'static str,
    folded: &'static [&'static str],
    word_too: bool,
}

const fn f(canonical: &'static str, folded: &'static [&'static str], word_too: bool) -> Form {
    Form { canonical, folded, word_too }
}

/// Whether a folded word is a legal form and nothing else.
pub(super) fn is_form(word: &str) -> bool {
    FORMS.iter().any(|f| !f.word_too && f.folded.contains(&word))
}

/// Trailing legal forms. Longer spellings are tried first, whatever their order here.
const FORMS: &[Form] = &[
    // English-speaking countries.
    f("Inc", &["inc", "incorporated"], false),
    f("Corp", &["corp", "corporation"], false),
    f("LLC", &["llc"], false),
    f("LLP", &["llp"], false),
    f("LP", &["lp"], true),
    f("Ltd", &["ltd", "limited"], false),
    f("PLC", &["plc"], false),
    f("Pty Ltd", &["ptyltd", "proprietarylimited", "pty"], false),
    f("Pvt Ltd", &["pvtltd", "privatelimited"], false),
    f("ULC", &["ulc"], false),
    // German-speaking countries.
    f("GmbH & Co. KG", &["gmbhcokg"], false),
    f("GmbH", &["gmbh"], false),
    f("UG", &["ughaftungsbeschrankt"], false),
    f("AG", &["ag"], true),
    f("KG", &["kg"], true),
    f("OHG", &["ohg"], false),
    f("e.V.", &["ev"], true),
    f("SE", &["se"], true),
    // French, Spanish, Portuguese, Italian.
    f("SA de CV", &["sadecv"], false),
    f("SAS", &["sas"], true),
    f("SASU", &["sasu"], false),
    f("SARL", &["sarl"], false),
    f("EURL", &["eurl"], false),
    f("SNC", &["snc"], true),
    f("SA", &["sa"], true),
    f("SL", &["sl"], true),
    f("SLU", &["slu"], true),
    f("Ltda", &["ltda"], false),
    f("EIRELI", &["eireli"], false),
    f("ME", &["me"], true),
    f("EPP", &["epp"], true),
    f("MEI", &["mei"], true),
    f("SpA", &["spa"], true),
    f("Srl", &["srl"], false),
    // Benelux, the Nordic countries, central Europe.
    f("BV", &["bv"], true),
    f("NV", &["nv"], true),
    f("VOF", &["vof"], false),
    f("AB", &["ab"], true),
    f("AS", &["as"], true),
    f("ASA", &["asa"], true),
    f("ApS", &["aps"], true),
    f("Oy", &["oy"], true),
    f("Oyj", &["oyj"], false),
    f("Sp. z o.o.", &["spzoo"], false),
    f("s.r.o.", &["sro"], true),
    f("Kft", &["kft"], false),
    f("Zrt", &["zrt"], false),
    f("Nyrt", &["nyrt"], false),
    // Asia.
    f("KK", &["kk", "kabushikikaisha"], true),
    f("GK", &["godokaisha"], false),
    f("Sdn Bhd", &["sdnbhd"], false),
    f("Bhd", &["bhd", "berhad"], false),
    f("Tbk", &["tbk"], false),
];

/// Forms written without spaces before or after the name: `株式会社トヨタ`, `トヨタ株式会社`, `华为技术有限公司`.
const CJK_FORMS: &[(&str, &str)] = &[
    ("株式会社", "KK"),
    ("有限会社", "YK"),
    ("合同会社", "GK"),
    ("股份有限公司", "Co., Ltd."),
    ("有限公司", "Co., Ltd."),
    ("주식회사", "Co., Ltd."),
    ("(주)", "Co., Ltd."),
    ("㈜", "Co., Ltd."),
];

/// Words kept in lower case inside a title-cased name.
const CONNECTORS: &[&str] = &["of", "and", "the", "for", "de", "da", "do", "das", "dos", "del", "la", "le", "les", "du", "des", "y", "e", "et", "und", "van", "von", "der", "den", "di", "a", "an", "in", "on", "at", "to"];

/// A name, normalized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organization {
    pub name: String,
    pub key: String,
    pub legal_form: Option<&'static str>,
}

/// `ACME WIDGETS, LTD.` → `Acme Widgets`, key `acmewidgets`, legal form `Ltd`. None for a blank value.
pub fn organization(raw: &str) -> Option<Organization> {
    let cleaned = clean(raw);
    if cleaned.is_empty() {
        return None;
    }
    let (rest, legal_form) = strip_cjk(&cleaned).or_else(|| strip_form(&cleaned)).unwrap_or((cleaned.clone(), None));
    let rest = tidy_end(&rest);
    let rest = if rest.is_empty() { cleaned } else { rest };
    let name = recase(&rest);
    let words: Vec<&str> = name.split_whitespace().collect();
    let keyed: Vec<&str> = words.iter().enumerate().filter(|(i, w)| !(*i == 0 && w.eq_ignore_ascii_case("the") && words.len() > 1) && **w != "&" && !w.eq_ignore_ascii_case("and")).map(|(_, w)| *w).collect();
    let key = fold(&keyed.join(" "));
    Some(Organization { key: if key.is_empty() { fold(&name) } else { key }, name, legal_form })
}

/// Spaces collapsed, quotes around it and stray marks at its end gone.
fn clean(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let unquoted = collapsed.trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '«' | '»'));
    tidy_end(&unquoted.replace(" ,", ","))
}

fn tidy_end(s: &str) -> String {
    s.trim().trim_end_matches([',', ';', '-', '–', '—', ' ']).trim().to_string()
}

fn strip_cjk(s: &str) -> Option<(String, Option<&'static str>)> {
    for (form, canonical) in CJK_FORMS {
        if let Some(rest) = s.strip_suffix(form).or_else(|| s.strip_prefix(form)) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some((rest.to_string(), Some(canonical)));
            }
        }
    }
    None
}

/// The longest trailing run of words (up to six) that is a legal form, taken off.
fn strip_form(s: &str) -> Option<(String, Option<&'static str>)> {
    // Words with the commas that end them kept apart, so `Acme, Inc.` reads `Acme` `Inc.`.
    let words: Vec<&str> = s.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return None;
    }
    let all_caps = |text: &str| text.chars().any(char::is_alphabetic) && !text.chars().any(char::is_lowercase);
    for n in (1..=6.min(words.len() - 1)).rev() {
        let tail = &words[words.len() - n..];
        let head = &words[..words.len() - n];
        let joined = tail.join(" ");
        let folded = fold(&joined);
        let Some(form) = FORMS.iter().find(|f| f.folded.contains(&folded.as_str())) else { continue };
        if form.word_too {
            let marked = joined.contains(['.', '/']);
            let capital_after_mixed = all_caps(&joined) && !all_caps(&head.join(" "));
            if !marked && !capital_after_mixed {
                continue;
            }
        }
        // Cut the original text where the head's last word ends.
        let last = head[head.len() - 1];
        let cut = s.rfind(last).map(|i| i + last.len())?;
        let prefix = s[..cut].to_string();
        // `rfind` may land in the tail when the head's last word appears there too; then the split is wrong.
        if fold(&s[cut..]) != folded {
            continue;
        }
        return Some((prefix, Some(form.canonical)));
    }
    None
}

/// Title case for a name written all in capitals or all in lower case; any other name as it is.
fn recase(s: &str) -> String {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    let cased = letters.iter().any(|c| c.is_uppercase() || c.is_lowercase());
    let upper = cased && letters.iter().all(|c| !c.is_lowercase());
    let lower = cased && letters.iter().all(|c| !c.is_uppercase());
    if !upper && !lower {
        return s.to_string();
    }
    s.split(' ')
        .enumerate()
        .map(|(i, w)| {
            let lw = w.to_lowercase();
            if i > 0 && CONNECTORS.contains(&lw.as_str()) {
                return lw;
            }
            let letters = w.chars().filter(|c| c.is_alphabetic()).count();
            if upper && (2..=3).contains(&letters) && !CONNECTORS.contains(&lw.as_str()) {
                return w.to_string();
            }
            title_word(&lw)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `coca-cola` → `Coca-Cola`, `o'neil` → `O'Neil`.
fn title_word(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    let mut start = true;
    for c in w.chars() {
        if start && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            start = false;
        } else {
            out.push(c);
            if matches!(c, '-' | '\'' | '’' | '/' | '.') {
                start = true;
            }
        }
    }
    out
}

const OUTPUTS: [&str; 3] = ["organization_name", "organization_key", "legal_form"];

/// `name.organization`: a company's name normalized, its key for joining and counting, and its legal form.
pub struct OrganizationName;

impl Provider for OrganizationName {
    fn name(&self) -> &str {
        "name.organization"
    }
    fn about(&self) -> String {
        "A company's name with its case and punctuation tidied and its legal form (Inc, Ltd, GmbH, SA, Ltda…) taken off, a key to join or count on, and the legal form.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("name".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        OUTPUTS.iter().map(|o| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        vec![Provenance {
            name: "PowerRustCOBOL's legal-form list".into(),
            release: "2.1.227".into(),
            licence: "Apache-2.0".into(),
            url: "crates/cobolt-insight/src/enrich/names.rs".into(),
            attribution: None,
        }]
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        let text = match inputs.first() {
            Some(Value::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        Ok(match text.and_then(organization) {
            Some(o) => vec![Value::Text(o.name), Value::Text(o.key), o.legal_form.map_or(Value::Null, |f| Value::Text(f.into()))],
            None => vec![Value::Null; OUTPUTS.len()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(s: &str) -> (String, String, Option<&'static str>) {
        let o = organization(s).unwrap();
        (o.name, o.key, o.legal_form)
    }

    #[test]
    fn a_legal_form_is_taken_off_and_answered_in_one_spelling() {
        let cases: &[(&str, &str, Option<&str>)] = &[
            ("ACME WIDGETS, LTD.", "Acme Widgets", Some("Ltd")),
            ("Acme Widgets Limited", "Acme Widgets", Some("Ltd")),
            ("Acme, Inc.", "Acme", Some("Inc")),
            ("Globex Corporation", "Globex", Some("Corp")),
            ("Initech LLC", "Initech", Some("LLC")),
            ("Siemens AG", "Siemens", Some("AG")),
            ("Muster GmbH & Co. KG", "Muster", Some("GmbH & Co. KG")),
            ("Petróleo Brasileiro S.A.", "Petróleo Brasileiro", Some("SA")),
            ("Padaria do João Ltda.", "Padaria do João", Some("Ltda")),
            ("Comercial Silva S/A", "Comercial Silva", Some("SA")),
            ("Grupo Bimbo, S.A. de C.V.", "Grupo Bimbo", Some("SA de CV")),
            ("Fiat S.p.A.", "Fiat", Some("SpA")),
            ("Philips N.V.", "Philips", Some("NV")),
            ("Nokia Oyj", "Nokia", Some("Oyj")),
            ("Allegro Sp. z o.o.", "Allegro", Some("Sp. z o.o.")),
            ("Telstra Pty Ltd", "Telstra", Some("Pty Ltd")),
            ("トヨタ自動車株式会社", "トヨタ自動車", Some("KK")),
            ("株式会社トヨタ", "トヨタ", Some("KK")),
            ("华为技术有限公司", "华为技术", Some("Co., Ltd.")),
        ];
        for (input, name, form) in cases {
            let (n, _, f) = norm(input);
            assert_eq!((n.as_str(), f), (*name, *form), "{input}");
        }
    }

    #[test]
    fn a_word_that_is_also_a_form_stays_unless_it_is_marked() {
        assert_eq!(norm("Call Me"), ("Call Me".into(), "callme".into(), None));
        assert_eq!(norm("Day Spa").2, None);
        assert_eq!(norm("ACME AS").2, None, "all in capitals: AS may be a word");
        assert_eq!(norm("Equinor ASA").2, Some("ASA"), "in capitals after a mixed-case name");
        assert_eq!(norm("Volvo AB").2, Some("AB"));
        assert_eq!(norm("Limited").0, "Limited", "nothing would be left");
        assert_eq!(norm("Inc"), ("Inc".into(), "inc".into(), None));
    }

    #[test]
    fn case_and_punctuation_are_tidied_and_the_key_joins_spellings() {
        assert_eq!(norm("  BANK OF AMERICA   CORP ").0, "Bank of America");
        assert_eq!(norm("IBM CORP").0, "IBM");
        assert_eq!(norm("the coca-cola company").0, "The Coca-Cola Company");
        assert_eq!(norm("\"McDonald's Corporation\"").0, "McDonald's", "mixed case keeps its case");
        assert_eq!(norm("O'NEIL & SONS LTD").0, "O'Neil & Sons");
        let key = |s: &str| norm(s).1;
        assert_eq!(key("ACME WIDGETS, LTD."), key("Acme Widgets Limited"));
        assert_eq!(key("Johnson & Johnson"), key("Johnson and Johnson"));
        assert_eq!(key("The Acme Company"), key("Acme Company"));
        assert_eq!(key("Société Générale S.A."), "societegenerale");
        assert_eq!(organization("   "), None);
    }

    #[test]
    fn the_provider_answers_null_for_what_is_not_a_name() {
        let p = OrganizationName;
        assert_eq!(p.lookup(&[Value::Null]).unwrap(), vec![Value::Null; 3]);
        assert_eq!(p.lookup(&[Value::Text("Initech LLC".into())]).unwrap(), vec![Value::Text("Initech".into()), Value::Text("initech".into()), Value::Text("LLC".into())]);
        assert_eq!(p.lookup(&[Value::Text("Initech".into())]).unwrap()[2], Value::Null);
    }
}
