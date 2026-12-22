// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The official sanctions lists** (spec 118 T13, R20): a list's file, as its publisher writes it, turned into a
//! reference table that screens names (`match = "screening"`, [`cobolt_insight::enrich::screening`]).
//!
//! - [`List::Ofac`]: the Specially Designated Nationals list of the US Treasury's OFAC, `SDN.XML` or `SDN_XML.ZIP`.
//! - [`List::Eu`]: the EU's consolidated list of persons, groups and entities subject to financial sanctions, the CSV
//!   of format 1.1.
//!
//! No list ships with the product: a list changes every few days, so each project installs its own, from a file the
//! developer downloaded ([`table`]) or by asking for the download ([`download`]). The table has one row per name of an
//! entry (`name`, `name_type`, `party_type`, `programs`, `entry`), the date the publisher gives the list as its
//! release, and the SHA-256 of the file it was made from in its source. A file that is another list, that was cut
//! short, or that has no date is refused, and nothing is written.
//!
//! The UN Security Council's list is not offered: the UN's site allows personal, non-commercial use only. A developer
//! who may use it adds it with `reference_add` as any list of names.

use std::io::Read;

use cobolt_insight::enrich::table::Match;
use quick_xml::events::Event;

use crate::insight_reference::NewTable;

/// The most a list's file may be, packed or not: today's are 30 and 35 MB.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// A list the product knows how to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Ofac,
    Eu,
}

impl List {
    pub const ALL: [List; 2] = [List::Ofac, List::Eu];

    /// Its dataset word and its table's name: the provider is `ref.<name>`.
    pub fn name(self) -> &'static str {
        match self {
            List::Ofac => "sanctions_ofac",
            List::Eu => "sanctions_eu",
        }
    }

    pub fn from_name(name: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.name() == name)
    }

    /// The list's own name.
    pub fn title(self) -> &'static str {
        match self {
            List::Ofac => "OFAC Specially Designated Nationals (SDN) list",
            List::Eu => "EU consolidated list of financial sanctions",
        }
    }

    /// The publisher's address of the file this reads.
    pub fn url(self) -> &'static str {
        match self {
            List::Ofac => "https://sanctionslistservice.ofac.treas.gov/api/PublicationPreview/exports/SDN_XML.ZIP",
            // The address data.europa.eu publishes for everyone; its last part is no secret.
            List::Eu => "https://webgate.ec.europa.eu/fsd/fsf/public/files/csvFullSanctionsList_1_1/content?token=dG9rZW4tMjAxNw",
        }
    }

    /// The publisher's page about the list.
    pub fn page(self) -> &'static str {
        match self {
            List::Ofac => "https://sanctionslist.ofac.treas.gov/Home/static/sdn.html",
            List::Eu => "https://data.europa.eu/data/datasets/consolidated-list-of-persons-groups-and-entities-subject-to-eu-financial-sanctions",
        }
    }
}

/// One name of one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    name: String,
    /// `name`, `alias`, `former name` or `weak alias` (one the publisher calls weak or of low quality).
    name_type: &'static str,
    /// `person`, `organization`, `vessel` or `aircraft`.
    party_type: &'static str,
    programs: String,
    entry: String,
}

/// Downloads a list's file from its publisher. It goes to the network: only when the developer asks.
pub fn download(list: List) -> Result<Vec<u8>, String> {
    download_from(list.url())
}

/// [`download`] from another address: the tests' stand-in.
pub fn download_from(url: &str) -> Result<Vec<u8>, String> {
    // The EU's server has been seen to take two minutes.
    let mut builder = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(600)).user_agent("PowerRustCOBOL (Insight reference data)");
    if let Ok(connector) = native_tls::TlsConnector::new() {
        builder = builder.tls_connector(std::sync::Arc::new(connector));
    }
    let response = builder.build().get(url).call().map_err(|e| e.to_string())?;
    let length = response.header("Content-Length").and_then(|l| l.parse::<u64>().ok());
    let mut bytes = Vec::new();
    response.into_reader().take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{url} is larger than {} MB", MAX_BYTES / 1024 / 1024));
    }
    if length.is_some_and(|l| l != bytes.len() as u64) {
        return Err(format!("{url} was cut short: {} bytes of {}", bytes.len(), length.unwrap_or_default()));
    }
    Ok(bytes)
}

/// The table of a list's file, for [`crate::insight_reference::install`] to write.
pub fn table(list: List, file: &[u8]) -> Result<NewTable, String> {
    let (date, names) = match list {
        List::Ofac => ofac(&unpacked(file)?)?,
        List::Eu => eu(file)?,
    };
    if names.is_empty() {
        return Err(format!("The file has no name in it: it is not the {}.", list.title()));
    }
    let mut csv = String::from("name,name_type,party_type,programs,entry\n");
    let mut seen = std::collections::HashSet::new();
    for n in &names {
        // The EU repeats a name for each language that writes it the same.
        if !seen.insert((n.entry.as_str(), n.name.as_str())) {
            continue;
        }
        let cells = [n.name.as_str(), n.name_type, n.party_type, n.programs.as_str(), n.entry.as_str()];
        csv.push_str(&cells.map(cell).join(","));
        csv.push('\n');
    }
    let (licence, attribution) = match list {
        List::Ofac => ("LicenseRef-US-Government-Work", None),
        List::Eu => ("LicenseRef-European-Commission-Reuse", Some("Sanctions data: © European Union".to_string())),
    };
    let level = |name: &str, s: &str| (name.to_string(), None, Some(s.to_string()));
    Ok(NewTable {
        name: list.name().into(),
        label: Some(format!("A name screened against the {}", list.title())),
        csv: csv.into_bytes(),
        key: vec!["name".into()],
        matching: Some(Match::Screening),
        threshold: None,
        source: Some(format!("{} (file SHA-256 {})", list.title(), cobolt_insight::version::sha256_hex(file))),
        licence: Some(licence.into()),
        release: Some(date),
        url: Some(list.page().into()),
        attribution,
        columns: ["name_type", "party_type", "programs", "entry"].map(|c| level(c, "internal")).to_vec(),
    })
}

fn cell(text: &str) -> String {
    if text.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// A name on one line, its spaces single.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `a/b/year` as `year-month-day`, with the day or the month first.
fn date(text: &str, day_first: bool) -> Option<String> {
    let parts: Vec<u32> = text.trim().split('/').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let &[a, b, year] = parts.as_slice() else { return None };
    let (day, month) = if day_first { (a, b) } else { (b, a) };
    let iso = format!("{year:04}-{month:02}-{day:02}");
    cobolt_insight::formula::date::parse(&iso).map(|_| iso)
}

/// The XML of OFAC's file, which may be the ZIP it is offered in.
fn unpacked(file: &[u8]) -> Result<Vec<u8>, String> {
    if !file.starts_with(b"PK") {
        return Ok(file.to_vec());
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).map_err(|e| format!("The ZIP cannot be read: {e}"))?;
    let at = (0..zip.len()).find(|&i| zip.by_index(i).is_ok_and(|f| f.name().is_ok_and(|n| n.to_ascii_lowercase().ends_with(".xml")))).ok_or("The ZIP has no XML file in it.")?;
    let mut out = Vec::new();
    zip.by_index(at).map_err(|e| format!("The ZIP cannot be read: {e}"))?.take(MAX_BYTES + 1).read_to_end(&mut out).map_err(|e| format!("The ZIP cannot be read: {e}"))?;
    if out.len() as u64 > MAX_BYTES {
        return Err(format!("The XML in the ZIP is larger than {} MB.", MAX_BYTES / 1024 / 1024));
    }
    Ok(out)
}

/// OFAC's `SDN.XML`: its date and every name of every entry. The file says how many entries it has; one with fewer
/// was cut short.
fn ofac(xml: &[u8]) -> Result<(String, Vec<Listed>), String> {
    const NOT: &str = "The file is not OFAC's SDN list in XML (SDN.XML or SDN_XML.ZIP).";
    let text = std::str::from_utf8(xml).map_err(|_| NOT)?;
    let mut reader = quick_xml::Reader::from_str(text);
    let (mut path, mut value): (Vec<String>, String) = Default::default();
    let (mut published, mut count, mut entries) = (None, None, 0usize);
    let mut out = Vec::new();
    // The entry being read, and the name of it being read.
    let (mut uid, mut kind, mut programs): (String, String, Vec<String>) = Default::default();
    let (mut first, mut last, mut aka_type, mut category): (String, String, String, String) = Default::default();
    let mut names: Vec<(String, &'static str)> = Vec::new();
    loop {
        match reader.read_event().map_err(|e| format!("The XML cannot be read: {e}"))? {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if path.is_empty() && name != "sdnList" {
                    return Err(NOT.into());
                }
                match name.as_str() {
                    "sdnEntry" => {
                        (uid, kind, programs) = Default::default();
                        (first, last) = Default::default();
                        names.clear();
                    }
                    "aka" => (first, last, aka_type, category) = Default::default(),
                    _ => {}
                }
                path.push(name);
                value.clear();
            }
            Event::Text(t) => value.push_str(&t.unescape().map_err(|e| format!("The XML cannot be read: {e}"))?),
            Event::CData(t) => value.push_str(&String::from_utf8_lossy(&t)),
            Event::End(_) => {
                let v = tidy(&value);
                value.clear();
                let here: Vec<&str> = path.iter().map(String::as_str).collect();
                match here.as_slice() {
                    [_, _, "Publish_Date"] => published = date(&v, false),
                    [_, _, "Record_Count"] => count = v.parse::<usize>().ok(),
                    [_, "sdnEntry", "uid"] => uid = v,
                    [_, "sdnEntry", "firstName"] | [_, "sdnEntry", "akaList", "aka", "firstName"] => first = v,
                    [_, "sdnEntry", "lastName"] | [_, "sdnEntry", "akaList", "aka", "lastName"] => last = v,
                    [_, "sdnEntry", "sdnType"] => {
                        kind = v;
                        // The entry's own name is complete here: its first and last names come before its type.
                        names.push((full(&first, &last), "name"));
                    }
                    [_, "sdnEntry", "programList", "program"] => programs.push(v),
                    [_, "sdnEntry", "akaList", "aka", "type"] => aka_type = v,
                    [_, "sdnEntry", "akaList", "aka", "category"] => category = v,
                    [_, "sdnEntry", "akaList", "aka"] => {
                        let what = match (category.as_str(), aka_type.as_str()) {
                            ("weak", _) => "weak alias",
                            (_, "f.k.a.") => "former name",
                            _ => "alias",
                        };
                        names.push((full(&first, &last), what));
                    }
                    [_, "sdnEntry"] => {
                        entries += 1;
                        let party_type = match kind.as_str() {
                            "Individual" => "person",
                            "Vessel" => "vessel",
                            "Aircraft" => "aircraft",
                            _ => "organization",
                        };
                        out.extend(names.drain(..).filter(|(n, _)| !n.is_empty()).map(|(name, name_type)| Listed { name, name_type, party_type, programs: programs.join("; "), entry: uid.clone() }));
                    }
                    _ => {}
                }
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let published = published.ok_or(NOT)?;
    match count {
        Some(n) if n == entries && path.is_empty() => Ok((published, out)),
        Some(n) => Err(format!("The file was cut short: it says it has {n} entries, and {entries} are in it.")),
        None => Err(NOT.into()),
    }
}

/// `Pavlo` and `VOSTRIKEN` as `VOSTRIKEN, Pavlo`, as OFAC prints a person.
fn full(first: &str, last: &str) -> String {
    match (first.is_empty(), last.is_empty()) {
        (true, _) => last.to_string(),
        (_, true) => first.to_string(),
        _ => format!("{last}, {first}"),
    }
}

/// The EU's CSV (format 1.1): its date and every name of every entry. A row says one thing of an entry (a name, an
/// address, a birth date…); the ones with a name are read.
fn eu(file: &[u8]) -> Result<(String, Vec<Listed>), String> {
    const NOT: &str = "The file is not the EU's consolidated financial-sanctions list in CSV, format 1.1.";
    const COLUMNS: [&str; 6] = ["fileGenerationDate", "Entity_EU_ReferenceNumber", "Entity_SubjectType", "Entity_Regulation_Programme", "NameAlias_WholeName", "NameAlias_Remark"];
    let text = std::str::from_utf8(file).map_err(|_| NOT)?;
    let mut at: Option<[usize; 6]> = None;
    let (mut generated, mut out, mut not) = (None, Vec::new(), false);
    cobolt_insight::enrich::each_row(text, ';', |r| {
        let Some(at) = at else {
            let found: Vec<usize> = COLUMNS.iter().filter_map(|c| r.iter().position(|h| h == c)).collect();
            at = found.try_into().ok();
            not |= at.is_none();
            // A header that is not the list's: no row after it is read as one.
            at.get_or_insert([usize::MAX; 6]);
            return;
        };
        if not {
            return;
        }
        let get = |i: usize| r[at[i]].trim();
        if generated.is_none() {
            generated = date(get(0), true);
        }
        let name = tidy(get(4));
        if name.is_empty() {
            return;
        }
        let remark = get(5).to_ascii_lowercase();
        out.push(Listed {
            name,
            name_type: if remark.contains("low quality") || remark.contains("weak alias") {
                "weak alias"
            } else if remark.contains("formerly known as") || remark.contains("former name") {
                "former name"
            } else {
                "name"
            },
            party_type: if get(2) == "P" { "person" } else { "organization" },
            programs: get(3).to_string(),
            entry: get(1).to_string(),
        });
    })
    .map_err(|e| if not { NOT.to_string() } else { format!("The file is damaged or was cut short. {e}") })?;
    if not {
        return Err(NOT.into());
    }
    Ok((generated.ok_or(NOT)?, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invented entries in the publisher's form.
    pub(super) const OFAC: &str = r#"<?xml version="1.0" standalone="yes"?>
<sdnList xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns="https://example.test/XML">
  <publshInformation><Publish_Date>12/18/2026</Publish_Date><Record_Count>2</Record_Count></publshInformation>
  <sdnEntry><uid>101</uid><lastName>ZORVANE MARITIME &amp; SONS CO., LTD.</lastName><sdnType>Entity</sdnType>
    <programList><program>ALPHA</program><program>BETA</program></programList>
    <akaList><aka><uid>1</uid><type>a.k.a.</type><category>weak</category><lastName>ZMS</lastName></aka>
      <aka><uid>2</uid><type>f.k.a.</type><category>strong</category><lastName>QUELDRIN SHIPPING</lastName></aka></akaList>
    <addressList><address><uid>9</uid><city>Nowhere</city></address></addressList></sdnEntry>
  <sdnEntry><uid>102</uid><firstName>Pavlo</firstName><lastName>VOSTRIKEN</lastName><title>Captain</title><sdnType>Individual</sdnType>
    <programList><program>ALPHA</program></programList>
    <akaList><aka><uid>3</uid><type>a.k.a.</type><category>strong</category><firstName>Pavel</firstName><lastName>VOSTRIKEN</lastName></aka></akaList></sdnEntry>
</sdnList>"#;

    const EU: &str = "\u{feff}fileGenerationDate;Entity_EU_ReferenceNumber;Entity_Remark;Entity_SubjectType;Entity_Regulation_Programme;NameAlias_WholeName;NameAlias_Remark\r\n\
        16/12/2026;EU.1.1;\"one; two\";E;ALPHA;Zorvane  Maritime;\r\n16/12/2026;EU.1.1;;E;ALPHA;Zorvane Maritime;\r\n16/12/2026;EU.1.1;;E;ALPHA;ZM;Low quality alias\r\n\
        16/12/2026;EU.1.1;;E;ALPHA;;\r\n16/12/2026;EU.2.7;;P;BETA;\"Pavlo \"\"Pasha\"\" Vostriken\";\r\n";

    fn csv(t: &NewTable) -> String {
        String::from_utf8(t.csv.clone()).unwrap()
    }

    #[test]
    fn ofacs_names_aliases_and_date_are_read() {
        let t = table(List::Ofac, OFAC.as_bytes()).unwrap();
        assert_eq!(t.release.as_deref(), Some("2026-12-18"));
        assert_eq!(
            csv(&t),
            "name,name_type,party_type,programs,entry\n\"ZORVANE MARITIME & SONS CO., LTD.\",name,organization,ALPHA; BETA,101\nZMS,weak alias,organization,ALPHA; BETA,101\n\
             QUELDRIN SHIPPING,former name,organization,ALPHA; BETA,101\n\"VOSTRIKEN, Pavlo\",name,person,ALPHA,102\n\"VOSTRIKEN, Pavel\",alias,person,ALPHA,102\n"
        );
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("SDN.XML", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, OFAC.as_bytes()).unwrap();
        let packed = zip.finish().unwrap().into_inner();
        assert_eq!(csv(&table(List::Ofac, &packed).unwrap()), csv(&t), "the ZIP reads as the XML in it");
    }

    #[test]
    fn the_eus_names_and_date_are_read_and_a_repeated_name_once() {
        let t = table(List::Eu, EU.as_bytes()).unwrap();
        assert_eq!((t.release.as_deref(), t.attribution.is_some()), (Some("2026-12-16"), true));
        assert_eq!(
            csv(&t),
            "name,name_type,party_type,programs,entry\nZorvane Maritime,name,organization,ALPHA,EU.1.1\nZM,weak alias,organization,ALPHA,EU.1.1\n\"Pavlo \"\"Pasha\"\" Vostriken\",name,person,BETA,EU.2.7\n"
        );
    }

    #[test]
    fn a_file_that_is_another_or_was_cut_short_is_refused() {
        assert!(table(List::Ofac, EU.as_bytes()).is_err());
        assert!(table(List::Eu, OFAC.as_bytes()).unwrap_err().contains("not the EU's"));
        assert!(table(List::Ofac, b"<html><body>Sign in</body></html>").unwrap_err().contains("not OFAC's"));
        assert!(table(List::Eu, b"a;b\n1;2\n").unwrap_err().contains("not the EU's"));
        assert!(table(List::Ofac, b"PK not a zip").unwrap_err().contains("ZIP"));
        let fewer = OFAC.replace("<Record_Count>2<", "<Record_Count>3<");
        assert!(table(List::Ofac, fewer.as_bytes()).unwrap_err().contains("says it has 3 entries, and 2"));
        let cut = &OFAC[..OFAC.find("<sdnEntry><uid>102").unwrap()];
        assert!(table(List::Ofac, cut.as_bytes()).unwrap_err().contains("cut short"));
        assert!(table(List::Eu, &EU.as_bytes()[..EU.len() - 40]).unwrap_err().contains("cut short"));
    }
}
