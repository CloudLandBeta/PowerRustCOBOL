// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The sensitivity classifier (spec 118 R20, R25): what a column's name and values say about the care it needs.
//!
//! It is tier 1 and rule-based: nothing leaves the Backend, and the same column always gets the same answer.
//!
//! - **By name** ([`by_name`]): `email`, `customer_phone`, `dateOfBirth` and `cpf` are *personal*. `diagnosis`,
//!   `religion` and `ethnicity` are *special*. A flow reads a source column this way when its data source declares
//!   no sensitivity, so an older source is covered too.
//! - **By values** ([`by_values`]): most of a sample looks like email addresses, phone numbers, payment card
//!   numbers (Luhn), IBANs (mod 97), Brazilian CPFs (their check digits), US social security numbers or IP
//!   addresses. Values are read only when a source is added, from the rows it shows: the result is written into
//!   the data source as the column's declared sensitivity, where the developer sees it and may change it.
//!
//! A finding only ever raises a column. It never lowers one the developer declared: a declaration, even `none`,
//! is the developer's word and stands ([`declared_or_named`]).

use crate::model::{Column, Sensitivity};

/// What the classifier found, and from what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub sensitivity: Sensitivity,
    /// What the column seems to hold, in English, plural: `email addresses`, `health data`.
    pub what: &'static str,
    pub evidence: Evidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    Name,
    /// So many of so many non-empty values matched.
    Values { matched: usize, of: usize },
}

impl Finding {
    /// One sentence for the developer: why the column was given its sensitivity.
    pub fn reason(&self) -> String {
        match self.evidence {
            Evidence::Name => format!("Its name says it holds {}, so it is {}.", self.what, self.sensitivity.word()),
            Evidence::Values { matched, of } => format!("{matched} of its {of} sample values look like {}, so it is {}.", self.what, self.sensitivity.word()),
        }
    }
}

/// A source column's sensitivity in a flow: its declaration, else its name's reading, else none.
pub fn declared_or_named(c: &Column) -> Sensitivity {
    c.sensitivity.unwrap_or_else(|| by_name(&c.name).map(|f| f.sensitivity).unwrap_or_default())
}

/// The higher of what a column's name and its sample values say; the name's when both say the same.
pub fn column<'a>(name: &str, values: impl IntoIterator<Item = &'a str>) -> Option<Finding> {
    let named = by_name(name);
    let valued = by_values(values);
    match (named, valued) {
        (Some(n), Some(v)) if v.sensitivity > n.sensitivity => Some(v),
        (Some(n), _) => Some(n),
        (None, v) => v,
    }
}

// ---------------------------------------------------------------------------------------------
// Names

/// A name's words, lower case: `customerEmail_2` → `customer`, `email`, `2`.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if !ch.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        cur.extend(ch.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Words that may stand before or after a telling word without changing what the column holds
/// (`home_phone`, `phone_number`, `email_2`).
const AROUND: [&str; 31] = [
    "number", "num", "no", "nr", "address", "addr", "line", "id", "code", "value", "home", "work", "mobile", "contact",
    "customer", "client", "primary", "personal", "business", "main", "alt", "user", "billing", "shipping", "condition",
    "status", "record", "records", "data", "info", "notes",
];

/// A telling word or phrase, written as its words glued (`dateofbirth`), and whether it tells only when it is the
/// whole name, give or take [`AROUND`] words (`mobile` and `address` do; `mobile_app_version` is not a phone).
struct Rule {
    glued: &'static [&'static str],
    whole: bool,
    sensitivity: Sensitivity,
    what: &'static str,
}

const P: Sensitivity = Sensitivity::Personal;
const S: Sensitivity = Sensitivity::Special;

const RULES: &[Rule] = &[
    // Special categories (GDPR art. 9 and 10).
    Rule { glued: &["health"], whole: true, sensitivity: S, what: "health data" },
    Rule { glued: &["medical", "diagnosis", "diagnoses", "disease", "allergy", "allergies", "medication", "prescription", "disability", "pregnancy", "bloodtype"], whole: false, sensitivity: S, what: "health data" },
    Rule { glued: &["religion", "religious", "faith"], whole: false, sensitivity: S, what: "religious beliefs" },
    Rule { glued: &["ethnicity", "ethnic", "ethnicorigin"], whole: false, sensitivity: S, what: "ethnic origin" },
    Rule { glued: &["race"], whole: true, sensitivity: S, what: "racial origin" },
    Rule { glued: &["sexualorientation", "sexuality"], whole: false, sensitivity: S, what: "sexual orientation" },
    Rule { glued: &["politicalparty", "politicalopinion", "politicalview", "politicalviews", "political"], whole: false, sensitivity: S, what: "political opinions" },
    Rule { glued: &["tradeunion", "unionmember", "unionmembership"], whole: false, sensitivity: S, what: "trade union membership" },
    Rule { glued: &["biometric", "biometrics", "fingerprint", "faceprint", "retina", "iris"], whole: false, sensitivity: S, what: "biometric data" },
    Rule { glued: &["genetic", "genome", "dna"], whole: false, sensitivity: S, what: "genetic data" },
    Rule { glued: &["criminalrecord", "conviction", "convictions", "offence", "offense"], whole: false, sensitivity: S, what: "criminal records" },
    // Personal data.
    Rule { glued: &["email", "emailaddress", "mail", "mailaddress"], whole: true, sensitivity: P, what: "email addresses" },
    Rule { glued: &["phone", "telephone", "phonenumber", "cellphone", "mobilephone", "whatsapp", "msisdn"], whole: true, sensitivity: P, what: "phone numbers" },
    Rule { glued: &["mobile", "cell", "fax", "tel"], whole: true, sensitivity: P, what: "phone numbers" },
    Rule { glued: &["ssn", "socialsecurity", "socialsecuritynumber", "nationalid", "nationalidentity", "passport", "passportnumber", "cpf", "nino", "nin", "dni", "nie", "nif", "curp", "taxid", "idcard", "driverslicense", "driverlicense", "drivinglicence", "driverlicence"], whole: false, sensitivity: P, what: "personal identification numbers" },
    Rule { glued: &["dateofbirth", "birthdate", "birthday", "dob", "birthdt", "birthplace", "placeofbirth"], whole: false, sensitivity: P, what: "dates or places of birth" },
    Rule { glued: &["born"], whole: true, sensitivity: P, what: "dates of birth" },
    Rule {
        glued: &[
            "firstname", "lastname", "surname", "givenname", "familyname", "fullname", "middlename", "maidenname", "forename", "personname", "customername", "contactname", "employeename", "patientname", "clientname", "membername", "studentname", "username",
        ],
        whole: false,
        sensitivity: P,
        what: "people's names",
    },
    Rule { glued: &["street", "streetaddress", "homeaddress", "addressline", "address"], whole: true, sensitivity: P, what: "postal addresses" },
    Rule { glued: &["ip", "ipaddress", "ipv4", "ipv6", "clientip", "remoteip", "ipaddr"], whole: true, sensitivity: P, what: "IP addresses" },
    Rule { glued: &["creditcard", "cardnumber", "cardno", "pan", "cvv", "cvc", "iban", "bankaccount", "accountnumber"], whole: false, sensitivity: P, what: "payment card or bank account numbers" },
    Rule { glued: &["salary", "wage", "wages", "payroll"], whole: false, sensitivity: P, what: "pay" },
    Rule { glued: &["gender", "sex"], whole: true, sensitivity: P, what: "gender" },
];

/// What a column's name says: the most sensitive rule its words meet.
pub fn by_name(name: &str) -> Option<Finding> {
    let w = words(name);
    if w.is_empty() {
        return None;
    }
    let mut best: Option<&Rule> = None;
    for rule in RULES {
        if rule_meets(rule, &w) && best.is_none_or(|b| rule.sensitivity > b.sensitivity) {
            best = Some(rule);
        }
    }
    best.map(|r| Finding { sensitivity: r.sensitivity, what: r.what, evidence: Evidence::Name })
}

fn rule_meets(rule: &Rule, w: &[String]) -> bool {
    // Every run of consecutive words, glued; for a `whole` rule, the run must be all but AROUND words.
    for i in 0..w.len() {
        let mut glued = String::new();
        for j in i..w.len() {
            glued.push_str(&w[j]);
            if !rule.glued.contains(&glued.as_str()) {
                continue;
            }
            if !rule.whole || w[..i].iter().chain(&w[j + 1..]).all(|x| AROUND.contains(&x.as_str()) || x.chars().all(|c| c.is_ascii_digit())) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Values

/// The share of a sample's non-empty values that must match for the sample to say what the column holds.
const SHARE: f64 = 0.8;
/// A sample smaller than this says nothing.
const MIN_VALUES: usize = 3;

/// Whether one value looks like one kind of personal data.
type Test = fn(&str) -> bool;

/// What a column's sample values say, when most of them look alike. Every such finding is *personal*.
pub fn by_values<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<Finding> {
    let vals: Vec<&str> = values.into_iter().map(str::trim).filter(|v| !v.is_empty()).collect();
    if vals.len() < MIN_VALUES {
        return None;
    }
    let tests: [(&'static str, Test); 7] = [
        ("email addresses", is_email),
        ("payment card numbers", is_card),
        ("IBANs", is_iban),
        ("Brazilian CPF numbers", is_cpf),
        ("US social security numbers", is_ssn),
        ("IP addresses", is_ip),
        ("phone numbers", is_phone),
    ];
    for (what, test) in tests {
        let matched = vals.iter().filter(|v| test(v)).count();
        if matched as f64 >= SHARE * vals.len() as f64 {
            return Some(Finding { sensitivity: Sensitivity::Personal, what, evidence: Evidence::Values { matched, of: vals.len() } });
        }
    }
    None
}

fn is_email(v: &str) -> bool {
    let Some((local, domain)) = v.split_once('@') else { return false };
    let ok_local = !local.is_empty() && local.len() <= 64 && !local.contains(char::is_whitespace);
    let labels: Vec<&str> = domain.split('.').collect();
    ok_local
        && labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && labels.last().is_some_and(|t| t.chars().count() >= 2 && t.chars().all(char::is_alphabetic))
}

/// The digits of a value made of digits and the separators allowed, or nothing.
fn digits_only(v: &str, separators: &[char]) -> Option<Vec<u32>> {
    let mut d = Vec::new();
    for c in v.chars() {
        match c.to_digit(10) {
            Some(n) => d.push(n),
            None if separators.contains(&c) => {}
            None => return None,
        }
    }
    Some(d)
}

fn luhn(d: &[u32]) -> bool {
    let sum: u32 = d.iter().rev().enumerate().map(|(i, &n)| if i % 2 == 1 { if n * 2 > 9 { n * 2 - 9 } else { n * 2 } } else { n }).sum();
    sum.is_multiple_of(10)
}

fn is_card(v: &str) -> bool {
    digits_only(v, &[' ', '-']).is_some_and(|d| (13..=19).contains(&d.len()) && d.iter().any(|&n| n != d[0]) && luhn(&d))
}

fn is_iban(v: &str) -> bool {
    let s: String = v.chars().filter(|c| *c != ' ').collect::<String>().to_ascii_uppercase();
    if !(15..=34).contains(&s.len()) || !s.is_ascii() {
        return false;
    }
    let b = s.as_bytes();
    if !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..4].iter().all(u8::is_ascii_digit) || !b.iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    // Move the first four to the end, letters to 10–35, and take it mod 97 a digit at a time.
    let mut rem: u32 = 0;
    for &c in b[4..].iter().chain(&b[..4]) {
        let n = if c.is_ascii_digit() { (c - b'0') as u32 } else { (c - b'A') as u32 + 10 };
        rem = if n >= 10 { (rem * 100 + n) % 97 } else { (rem * 10 + n) % 97 };
    }
    rem == 1
}

fn is_cpf(v: &str) -> bool {
    let Some(d) = digits_only(v, &['.', '-']) else { return false };
    if d.len() != 11 || d.iter().all(|&n| n == d[0]) {
        return false;
    }
    let check = |len: usize| {
        let sum: u32 = d[..len].iter().enumerate().map(|(i, &n)| n * (len as u32 + 1 - i as u32)).sum();
        let r = (sum * 10) % 11;
        if r == 10 { 0 } else { r }
    };
    check(9) == d[9] && check(10) == d[10]
}

fn is_ssn(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 11 && b[3] == b'-' && b[6] == b'-' && b.iter().enumerate().all(|(i, c)| i == 3 || i == 6 || c.is_ascii_digit()) && &b[..3] != b"000" && &b[..3] != b"666" && b[0] != b'9'
}

fn is_ip(v: &str) -> bool {
    v.parse::<std::net::IpAddr>().is_ok()
}

/// A phone number as people write one: 7 to 15 digits, with a leading `+`, or with the separators of a phone
/// (`(11) 98765-4321`, `555 123 4567`). A bare run of digits is more likely an ID, and a date is a date.
fn is_phone(v: &str) -> bool {
    let Some(d) = digits_only(v, &[' ', '-', '(', ')', '.', '+', '/']) else { return false };
    if !(7..=15).contains(&d.len()) || v[1..].contains('+') {
        return false;
    }
    let plus = v.starts_with('+');
    let separated = v.contains([' ', '-', '(', ')', '.']);
    let looks_like_date = {
        let parts: Vec<&str> = v.split(['-', '/', '.']).collect();
        parts.len() == 3 && parts.iter().all(|p| (1..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()))
    };
    // `###.###.###-##` is a CPF's shape, valid or not.
    let cpf_shaped = v.len() == 14 && v.char_indices().all(|(i, c)| match i {
        3 | 7 => c == '.',
        11 => c == '-',
        _ => c.is_ascii_digit(),
    });
    (plus || separated) && !looks_like_date && !cpf_shaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Option<(Sensitivity, &'static str)> {
        by_name(name).map(|f| (f.sensitivity, f.what))
    }

    #[test]
    fn a_name_tells_personal_and_special_columns() {
        for n in ["email", "customer_email", "EmailAddress", "e_mail", "home_phone", "phoneNumber", "mobile", "mobile_no", "cpf", "SSN", "date_of_birth", "dob", "birthDate", "first_name", "LastName", "surname", "ip_address", "client_ip", "iban", "card_number", "salary", "gender", "address", "street"] {
            assert_eq!(named(n).map(|f| f.0), Some(Sensitivity::Personal), "{n}");
        }
        for n in ["diagnosis", "health_condition", "health", "religion", "ethnicity", "race", "sexual_orientation", "trade_union_member", "fingerprint", "criminal_record"] {
            assert_eq!(named(n).map(|f| f.0), Some(Sensitivity::Special), "{n}");
        }
    }

    #[test]
    fn a_name_that_only_contains_a_telling_word_says_nothing() {
        for n in ["name", "product_name", "region", "mobile_app_version", "cell_count", "address_count_total", "race_track_length", "revenue", "margin_pct", "order_date", "sex_ratio_index", "email_campaign_opens", "ip_country", "phone_type", "system_health"] {
            assert_eq!(named(n), None, "{n}");
        }
        // A word the rule needs as a word, not as a part of one.
        assert_eq!(named("shipping_address"), Some((Sensitivity::Personal, "postal addresses")));
        assert_eq!(named("ipsum"), None);
    }

    #[test]
    fn the_values_tell_what_the_name_does_not() {
        let f = by_values(["ana@example.com", "bo@example.org", "", "cy@mail.example.co.uk", "dee@x.io"]).unwrap();
        assert_eq!((f.what, f.evidence), ("email addresses", Evidence::Values { matched: 4, of: 4 }));
        assert_eq!(f.reason(), "4 of its 4 sample values look like email addresses, so it is personal.");
        assert_eq!(by_values(["4111 1111 1111 1111", "5500-0000-0000-0004", "340000000000009"]).unwrap().what, "payment card numbers");
        assert_eq!(by_values(["GB82 WEST 1234 5698 7654 32", "DE89370400440532013000", "FR1420041010050500013M02606"]).unwrap().what, "IBANs");
        assert_eq!(by_values(["529.982.247-25", "111.444.777-35", "52998224725"]).unwrap().what, "Brazilian CPF numbers");
        assert_eq!(by_values(["123-45-6789", "219-09-9999", "078-05-1120"]).unwrap().what, "US social security numbers");
        assert_eq!(by_values(["10.0.0.1", "2001:db8::1", "192.168.1.20"]).unwrap().what, "IP addresses");
        assert_eq!(by_values(["+55 11 98765-4321", "(11) 3456-7890", "+1 415 555 0100"]).unwrap().what, "phone numbers");
    }

    #[test]
    fn values_that_only_resemble_personal_data_say_nothing() {
        for sample in [
            vec!["1001", "1002", "1003", "1004"],
            vec!["2026-01-02", "2026-02-03", "2026-03-04"],
            vec!["12/01/2026", "13/01/2026", "14/01/2026"],
            vec!["4111 1111 1111 1112", "1234 5678 9012 3456", "1111 2222 3333 4445"],
            vec!["529.982.247-26", "111.111.111-11", "123.456.789-00"],
            vec!["North", "South", "East"],
            vec!["ana@example.com", "not an email", "also not", "nope"],
            vec!["a@b.c"],
        ] {
            assert_eq!(by_values(sample.iter().copied()), None, "{sample:?}");
        }
    }

    #[test]
    fn a_declaration_stands_and_the_higher_finding_wins() {
        let mut c = Column { name: "email".into(), from: None, kind: crate::model::ColumnType::Text, length: None, declared: None, index: None, hidden: false, sensitivity: None };
        assert_eq!(declared_or_named(&c), Sensitivity::Personal);
        c.sensitivity = Some(Sensitivity::Unrestricted);
        assert_eq!(declared_or_named(&c), Sensitivity::Unrestricted, "the developer's word");
        c.name = "notes".into();
        c.sensitivity = None;
        assert_eq!(declared_or_named(&c), Sensitivity::Unrestricted);
        let f = column("contact", ["ana@example.com", "bo@example.org", "cy@example.net"]).unwrap();
        assert_eq!(f.evidence, Evidence::Values { matched: 3, of: 3 });
        let f = column("diagnosis", ["ana@example.com", "bo@example.org", "cy@example.net"]).unwrap();
        assert_eq!((f.sensitivity, f.evidence), (Sensitivity::Special, Evidence::Name));
        assert_eq!(column("email", ["x"]).unwrap().reason(), "Its name says it holds email addresses, so it is personal.");
    }
}
