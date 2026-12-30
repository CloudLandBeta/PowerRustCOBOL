// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Enrichment providers (spec 118 §4.5): what an Enrich step can add to a row, and from what.
//!
//! A provider declares the values it reads, the columns it adds with their types and sensitivity, its tier, and the
//! data it answers from ([`crate::flow::Provider`]). This module holds the ones the product ships, all tier 1: they
//! answer from reference data compiled into the Backend, so nothing leaves it.
//!
//! - `geo.country` ([`geo`]): a country from its code (2- or 3-letter, numeric) or its name in the IDE's six
//!   languages, to its codes, names, UN region, currency and time zones.
//! - `geo.subdivision`: a state or province from its ISO 3166-2 code or its name, to its code, name and country.
//! - `geo.coordinates` ([`place`]): the country and the subdivision a latitude and a longitude are in.
//! - `industry.naics` and `industry.sic` ([`industry`]): an industry from its code or its title, to its title and the
//!   groups it belongs to.
//! - `name.organization` ([`names`]): a company's name tidied, without its legal form, a key to join on, and the
//!   legal form.
//!
//! - `ref.<name>` ([`table`]): a reference table of the project's own, `insights/reference/<name>.cref` and its CSV.
//!   One that screens names against a list is compared as [`screening`] says.
//! - `web.<name>` ([`connector`]): an outside service, tier 3, `insights/reference/<name>.cconn`. It is asked only while a
//!   materialized query is refreshed.
//! - `ai.<name>` ([`model`]): a language model, tier 2, a `.cconn` with `[model]`. The same rules hold.
//!
//! The Studio never runs a provider: the IDE checks a flow and answers [`catalogue`] for the palette, so the
//! reference data is linked only where a lookup can run.

pub mod connector;
pub mod geo;
pub mod industry;
pub mod model;
pub mod names;
pub mod place;
pub mod screening;
pub mod table;

use crate::flow::{Provider, Sensitivity};
use crate::model::ColumnType;
use serde_json::{json, Value};
use std::sync::Arc;

/// Where a provider's lookups run (R19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// In the Backend, from reference data: nothing leaves it.
    Reference,
    /// The project's AI providers: the values the step names are sent to the model.
    Model,
    /// An external vendor, through the governed REST connector.
    Vendor,
}

impl Tier {
    pub fn number(self) -> u8 {
        match self {
            Tier::Reference => 1,
            Tier::Model => 2,
            Tier::Vendor => 3,
        }
    }
}

/// One source of a provider's data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub name: String,
    /// The release read (`49.0.0`, `2026f`).
    pub release: String,
    /// An SPDX identifier.
    pub licence: String,
    pub url: String,
    /// What must be shown beside an enriched value, for a licence that asks for it (spec Q2).
    pub attribution: Option<String>,
}

static GEO_COUNTRY: geo::Country = geo::Country;
static GEO_SUBDIVISION: geo::Subdivision = geo::Subdivision;
static GEO_COORDINATES: place::Coordinates = place::Coordinates;
static NAME_ORGANIZATION: names::OrganizationName = names::OrganizationName;
static INDUSTRY_NAICS: industry::Naics = industry::Naics;
static INDUSTRY_SIC: industry::Sic = industry::Sic;
static BUILTIN: [&dyn Provider; 6] = [&GEO_COUNTRY, &GEO_SUBDIVISION, &GEO_COORDINATES, &INDUSTRY_NAICS, &INDUSTRY_SIC, &NAME_ORGANIZATION];

/// The providers the product ships.
pub fn builtin() -> &'static [&'static dyn Provider] {
    &BUILTIN
}

/// A provider shared between the checks and the runs that use it.
pub type Shared = Arc<dyn Provider + Send>;

/// The providers a project, or one of its versions, offers: the product's, then its reference tables
/// ([`table::Table`]). Cheap to clone; a curated dataset keeps the set it was checked against, so the Backend runs it
/// with the same.
#[derive(Clone)]
pub struct Providers {
    list: Arc<Vec<Shared>>,
}

impl Providers {
    /// The product's providers alone.
    pub fn product() -> Providers {
        Providers::with_tables(Vec::new())
    }

    /// The product's providers and the project's tables.
    pub fn with_tables(tables: Vec<Arc<table::Table>>) -> Providers {
        Providers::with(tables, Vec::new())
    }

    /// The product's providers, the project's tables and its connectors.
    pub fn with(tables: Vec<Arc<table::Table>>, connectors: Vec<Arc<connector::Connector>>) -> Providers {
        let mut list: Vec<Shared> = vec![
            Arc::new(geo::Country),
            Arc::new(geo::Subdivision),
            Arc::new(place::Coordinates),
            Arc::new(industry::Naics),
            Arc::new(industry::Sic),
            Arc::new(names::OrganizationName),
        ];
        list.extend(tables.into_iter().map(|t| t as Shared));
        list.extend(connectors.into_iter().map(|c| c as Shared));
        Providers { list: Arc::new(list) }
    }

    /// The same providers with every connector live: what a refresh runs with. `root` is the Backend's folder.
    pub fn live(&self, outside: &Arc<dyn connector::Outside>, root: &std::path::Path) -> Providers {
        let list = self
            .list
            .iter()
            .map(|p| match p.connector() {
                Some(c) => Arc::new(connector::Live { connector: c.clone(), outside: outside.clone(), root: root.to_path_buf() }) as Shared,
                None => p.clone(),
            })
            .collect();
        Providers { list: Arc::new(list) }
    }

    /// As a flow check reads them.
    pub fn refs(&self) -> Vec<&dyn Provider> {
        self.list.iter().map(|p| p.as_ref() as &dyn Provider).collect()
    }
}

impl Default for Providers {
    fn default() -> Providers {
        Providers::product()
    }
}

impl std::fmt::Debug for Providers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.list.iter().map(|p| p.name())).finish()
    }
}

/// Two sets are the same when they offer the same providers by name.
impl PartialEq for Providers {
    fn eq(&self, other: &Providers) -> bool {
        self.list.len() == other.list.len() && self.list.iter().zip(other.list.iter()).all(|(a, b)| a.name() == b.name())
    }
}

impl Eq for Providers {}

fn type_word(t: ColumnType) -> &'static str {
    match t {
        ColumnType::Text => "text",
        ColumnType::Integer => "integer",
        ColumnType::Decimal => "decimal",
        ColumnType::Date => "date",
        ColumnType::Boolean => "boolean",
    }
}

/// The providers as the Studio's palette and inspector show them.
pub fn catalogue(providers: &[&dyn Provider]) -> Value {
    Value::Array(
        providers
            .iter()
            .map(|p| {
                json!({
                    "name": p.name(),
                    "tier": p.tier().number(),
                    "sendsTo": p.sends_to(),
                    "about": p.about(),
                    "inputs": p.inputs().iter().map(|(n, t)| json!({"name": n, "type": type_word(*t)})).collect::<Vec<_>>(),
                    "outputs": p.outputs().iter().map(|o| json!({"name": o.name, "type": type_word(o.ty), "sensitivity": o.sensitivity.word()})).collect::<Vec<_>>(),
                    "sources": p.sources().iter().map(|s| json!({"name": s.name, "release": s.release, "licence": s.licence, "url": s.url, "attribution": s.attribution})).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// Reads CSV as RFC 4180 writes it: a header, then rows; a quoted field may hold commas, quotes (doubled) and line
/// breaks. Every row has the header's number of fields, or the text is refused.
pub fn read_csv(text: &str) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let mut header: Option<Vec<String>> = None;
    let mut body = Vec::new();
    each_row(text, ',', |r| match &header {
        None => header = Some(r),
        Some(_) => body.push(r),
    })?;
    Ok((header.ok_or("The file is empty.")?, body))
}

/// Reads delimited text as [`read_csv`] does, its fields separated by `delimiter`, giving each row in turn, the header
/// first: for a file too large to hold as rows. Every row given has the header's number of fields.
pub fn each_row(text: &str, delimiter: char, mut row_read: impl FnMut(Vec<String>)) -> Result<(), String> {
    let mut width = None;
    let mut line = 0usize;
    let mut give = |row: Vec<String>| {
        line += 1;
        let want = *width.get_or_insert(row.len());
        if row.len() != want {
            return Err(format!("Row {line} has {} fields; the header has {want}.", row.len()));
        }
        row_read(row);
        Ok(())
    };
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            c if c == delimiter => row.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                give(std::mem::take(&mut row))?;
                any = false;
            }
            c => field.push(c),
        }
    }
    if quoted {
        return Err("A quoted field is not closed.".into());
    }
    if any {
        row.push(field);
        give(row)?;
    }
    Ok(())
}

/// A name as lookups compare it: lower case, without accents, spaces or punctuation (`Côte d’Ivoire` →
/// `cotedivoire`). Letters of other scripts are kept as they are.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mapped: &str = match c {
            'À'..='Å' | 'à'..='å' | 'Ā'..='ą' => "a",
            'Ç' | 'ç' | 'Ć'..='č' => "c",
            'Ď'..='đ' | 'Ð' | 'ð' => "d",
            'È'..='Ë' | 'è'..='ë' | 'Ē'..='ě' => "e",
            'Ĝ'..='ģ' => "g",
            'Ĥ'..='ħ' => "h",
            'Ì'..='Ï' | 'ì'..='ï' | 'Ĩ'..='ı' => "i",
            'Ĵ' | 'ĵ' => "j",
            'Ķ' | 'ķ' => "k",
            'Ĺ'..='ł' => "l",
            'Ñ' | 'ñ' | 'Ń'..='ŉ' => "n",
            'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' | 'Ō'..='ő' => "o",
            'Œ' | 'œ' => "oe",
            'Æ' | 'æ' => "ae",
            'Ŕ'..='ř' => "r",
            'Ś'..='š' | 'Ș' | 'ș' => "s",
            'ß' => "ss",
            'Ţ'..='ŧ' | 'Ț' | 'ț' => "t",
            'Þ' | 'þ' => "th",
            'Ù'..='Ü' | 'ù'..='ü' | 'Ũ'..='ų' => "u",
            'Ŵ' | 'ŵ' => "w",
            'Ý' | 'ý' | 'ÿ' | 'Ŷ'..='Ÿ' => "y",
            'Ź'..='ž' => "z",
            c if c.is_alphanumeric() => {
                out.extend(c.to_lowercase());
                continue;
            }
            _ => continue,
        };
        out.push_str(mapped);
    }
    out
}

/// A provider's column, as the declarations write it.
pub(crate) fn column(name: &str, ty: ColumnType) -> crate::flow::ProviderColumn {
    crate::flow::ProviderColumn { name: name.into(), ty, sensitivity: Sensitivity::Unrestricted }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod connector_tests;
#[cfg(test)]
mod model_tests;
