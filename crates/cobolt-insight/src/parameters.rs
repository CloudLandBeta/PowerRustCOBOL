// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Parameters**: values an application hands to an insight in its address, `…/insights/sales/?region=North&year=2026`,
//! or in a Viewer's `Source`, `insight:sales?region=North&year=2026`. A parameter only comes in: nothing the reader does
//! on the page changes one, and the page never writes its address.
//!
//! An insight declares its parameters ([`Parameter`]): a name, a type, and whether it holds one value or a list. A filter
//! of the insight may start with what one says ([`FilterParameter`]), and a formula of a query reads one as a variable,
//! `[param:region]`. The query declares the ones its formulas read, so it can be read without the insight too, and the
//! insight's values reach it by name.
//!
//! What the address gives is text ([`Given`]). [`read`] types it by the declarations, on the page and again in the
//! Backend, and says what does not fit. It is data at every step: no parameter is ever part of a statement's text.
//! It is no lock either, since whoever has the address can change it: a row policy is what keeps rows from a reader.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::decimal::Dec;
use crate::formula::date;
use crate::model::{is_logical_name, ColumnType, FilterKind, Insight, InsightFilter};

/// The most values a list takes.
pub const MOST_VALUES: usize = 200;

/// The longest value, in characters.
pub const LONGEST_VALUE: usize = 256;

/// The most parameters an insight or a query declares.
pub const MOST: usize = 32;

/// A parameter of an insight, or of a query whose formulas read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    /// What the address calls it: lower-case letters, digits and `_`, a letter first.
    pub name: String,
    /// What the Studio calls it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    /// It holds a list of values, not one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub list: bool,
    /// What it holds when the address does not give it: nothing, one value, or for a list several.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default: Vec<String>,
}

/// The parameters a filter starts with. A list of values takes `value`; a range or a period takes `value` for that one
/// number or day, or `from` and `to`, either of which may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterParameter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl FilterParameter {
    /// Each part that names a parameter, and the name.
    pub fn named(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("value", &self.value), ("from", &self.from), ("to", &self.to)].into_iter().filter_map(|(k, v)| Some((k, v.as_deref()?)))
    }
}

/// What an address gives, by parameter name: the values, as text, in the order given.
pub type Given = BTreeMap<String, Vec<String>>;

/// The type in words, for a message.
fn word(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Text => "text",
        ColumnType::Integer => "a whole number",
        ColumnType::Decimal => "a number",
        ColumnType::Date => "a date (YYYY-MM-DD)",
        ColumnType::Boolean => "true or false",
    }
}

impl Parameter {
    /// What people call it.
    pub fn shown(&self) -> &str {
        if self.label.trim().is_empty() { &self.name } else { self.label.trim() }
    }

    /// `text` as a value of the parameter's type, written one way; `None` when it is not one.
    fn value(&self, text: &str) -> Option<String> {
        let t = text.trim();
        match self.ty {
            ColumnType::Text => (t.chars().count() <= LONGEST_VALUE).then(|| t.to_string()),
            ColumnType::Integer => Dec::parse(t).filter(|d| d.trunc() == Some(*d)).map(|d| d.to_string()),
            ColumnType::Decimal => Dec::parse(t).map(|d| d.to_string()),
            ColumnType::Date => date::parse(t).map(date::format),
            ColumnType::Boolean => match t.to_ascii_lowercase().as_str() {
                "true" | "yes" | "y" | "1" => Some("true".into()),
                "false" | "no" | "n" | "0" => Some("false".into()),
                _ => None,
            },
        }
    }

    /// The values `given` as this parameter holds them, the empty ones left out; or why it does not take them.
    pub fn read(&self, given: &[String]) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = Vec::new();
        for text in given.iter().filter(|t| !t.trim().is_empty()) {
            let v = self.value(text).ok_or_else(|| {
                let said: String = text.trim().chars().take(40).collect();
                match self.ty {
                    ColumnType::Text => format!("The parameter {} takes texts of {LONGEST_VALUE} characters at most.", self.name),
                    ty => format!("The parameter {} takes {}, and “{said}” is not one.", self.name, word(ty)),
                }
            })?;
            if !out.contains(&v) {
                out.push(v);
            }
        }
        if !self.list && out.len() > 1 {
            return Err(format!("The parameter {} takes one value, and {} were given.", self.name, out.len()));
        }
        if out.len() > MOST_VALUES {
            return Err(format!("The parameter {} takes {MOST_VALUES} values at most, and {} were given.", self.name, out.len()));
        }
        Ok(out)
    }
}

/// What is wrong with a list of parameters: where (`0.name`) and why.
pub fn problems(list: &[Parameter]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if list.len() > MOST {
        out.push((String::new(), format!("There are {} parameters; {MOST} at most.", list.len())));
    }
    for (i, p) in list.iter().enumerate() {
        if let Some(why) = name_problem(&p.name, &list[..i]) {
            out.push((format!("[{i}].name"), why));
        }
        if let Err(why) = p.read(&p.default) {
            out.push((format!("[{i}].default"), why));
        }
    }
    out
}

/// Why a parameter beside `others` cannot be called `name`.
pub fn name_problem(name: &str, others: &[Parameter]) -> Option<String> {
    if !is_logical_name(name) {
        return Some(format!("“{name}” is not a parameter's name: use lower-case letters, digits and _, a letter first."));
    }
    if crate::narrative::PARAMS.contains(&name) {
        return Some(format!("{name} is one of the parameters every insight has. Give this one another name."));
    }
    others.iter().any(|o| o.name == name).then(|| format!("Two parameters are named {name}."))
}

/// What the query part of an address gives (`region=North&region=South&year=2026`, with or without its `?`): a name
/// repeated gives a list; `+` and `%20` are a space. Names are matched without regard to case.
pub fn from_query(query: &str) -> Given {
    let mut out = Given::new();
    for pair in query.trim_start_matches('?').split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decoded(name).trim().to_ascii_lowercase();
        if is_logical_name(&name) {
            out.entry(name).or_default().push(decoded(value));
        }
    }
    out
}

/// The query part that gives `given` ([`from_query`] reads it back).
pub fn to_query(given: &Given) -> String {
    let mut out = String::new();
    for (name, v) in given.iter().flat_map(|(n, vs)| vs.iter().map(move |v| (n, v))) {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(name);
        out.push('=');
        for b in v.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

fn decoded(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
            (b'+', ..) => out.push(b' '),
            (c, ..) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `over` on top of `under`: a parameter `over` gives is its alone.
pub fn over(under: Given, over: Given) -> Given {
    let mut out = under;
    out.extend(over);
    out
}

/// What of `given` the parameters `list` declares take, typed, and what they do not, each in a sentence. A name nobody
/// declared is not theirs, and is left out without a word: an address has other things to say.
pub fn read(list: &[Parameter], given: &Given) -> (Given, Vec<String>) {
    let (mut out, mut problems) = (Given::new(), Vec::new());
    for p in list {
        match given.get(&p.name).map(|v| p.read(v)) {
            Some(Ok(v)) if !v.is_empty() => {
                out.insert(p.name.clone(), v);
            }
            Some(Err(why)) => problems.push(why),
            _ => {}
        }
    }
    (out, problems)
}

/// What the parameter `name` holds: what `given` says ([`read`]), else its default, else nothing.
pub fn held<'a>(list: &'a [Parameter], given: &'a Given, name: &str) -> &'a [String] {
    given.get(name).or_else(|| list.iter().find(|p| p.name == name).map(|p| &p.default)).map(Vec::as_slice).unwrap_or_default()
}

/// What every parameter of `list` holds, the ones with nothing left out.
pub fn all_held(list: &[Parameter], given: &Given) -> Given {
    list.iter().map(|p| (p.name.clone(), held(list, given, &p.name).to_vec())).filter(|(_, v)| !v.is_empty()).collect()
}

/// [`all_held`] for a reader of `language`: a date and an amount are written as they write them. A whole number is left as it
/// is, for it may be a year or an order's number.
pub fn told(list: &[Parameter], given: &Given, language: &str) -> Given {
    let mut out = all_held(list, given);
    let locale = crate::paper::Locale::of(language);
    for p in list {
        for v in out.get_mut(&p.name).into_iter().flatten() {
            match p.ty {
                ColumnType::Date => *v = crate::paper::format::value(v, crate::model::PaperFormat::Date, locale, None),
                ColumnType::Decimal => *v = crate::decimal::Dec::parse(v).map_or_else(|| v.clone(), |n| locale.number(n, None)),
                _ => {}
            }
        }
    }
    out
}

/// The values, the start and the end `filter` takes from its parameters; `None` when it has none or they hold nothing, and
/// it starts with its own default.
pub fn start_of(filter: &InsightFilter, list: &[Parameter], given: &Given) -> Option<(Vec<String>, Option<String>, Option<String>)> {
    let p = filter.param.as_ref()?;
    let of = |name: &Option<String>| name.as_deref().map(|n| held(list, given, n).to_vec()).unwrap_or_default();
    let one = |name: &Option<String>| of(name).into_iter().next();
    let values = of(&p.value);
    let out = match filter.kind {
        FilterKind::Values => (values, None, None),
        FilterKind::Range | FilterKind::Period => match values.into_iter().next() {
            Some(v) => (Vec::new(), Some(v.clone()), Some(v)),
            None => (Vec::new(), one(&p.from), one(&p.to)),
        },
    };
    (!out.0.is_empty() || out.1.is_some() || out.2.is_some()).then_some(out)
}

/// What is wrong with the parameters `filter` names: the part, and why.
pub fn filter_problems(filter: &InsightFilter, list: &[Parameter]) -> Vec<(&'static str, String)> {
    let Some(link) = &filter.param else { return Vec::new() };
    let mut out = Vec::new();
    let ends = link.from.is_some() || link.to.is_some();
    if link.value.is_none() && !ends {
        out.push(("value", "It names no parameter. Leave \"param\" out for a filter that has none.".to_string()));
    }
    if link.value.is_some() && ends {
        out.push(("value", "\"value\" stands alone: it gives both ends.".to_string()));
    }
    if filter.kind == FilterKind::Values && ends {
        out.push(("from", "A list of values takes \"value\", not \"from\" and \"to\".".to_string()));
    }
    for (part, name) in link.named() {
        let Some(p) = list.iter().find(|p| p.name == name) else {
            let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
            out.push((part, format!("{name} is not a parameter of the insight (parameters: {}).", if names.is_empty() { "none".into() } else { names.join(", ") })));
            continue;
        };
        if let Some(why) = misfit(filter.kind, p) {
            out.push((part, why));
        }
    }
    out
}

/// Why a filter of `kind` cannot start with `p`.
pub fn misfit(kind: FilterKind, p: &Parameter) -> Option<String> {
    let fits = match kind {
        FilterKind::Values => true,
        FilterKind::Range => matches!(p.ty, ColumnType::Integer | ColumnType::Decimal),
        FilterKind::Period => p.ty == ColumnType::Date,
    };
    if !fits {
        return Some(format!("A {} starts with {}; the parameter {} is {}.", kind.name(), if kind == FilterKind::Range { "a number" } else { "a date" }, p.name, word(p.ty)));
    }
    (p.list && kind != FilterKind::Values).then(|| format!("A {} starts with one value or two ends; the parameter {} holds a list.", kind.name(), p.name))
}

/// The patch that adds `new` to the insight's parameters.
pub fn add_patch(insight: &Insight, new: &Parameter) -> serde_json::Value {
    if insight.parameters.is_empty() {
        serde_json::json!([{ "op": "add", "path": "/parameters", "value": [new] }])
    } else {
        serde_json::json!([{ "op": "add", "path": "/parameters/-", "value": new }])
    }
}
