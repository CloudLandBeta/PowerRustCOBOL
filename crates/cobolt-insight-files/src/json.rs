// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! JSON files: one document, or JSON Lines (a value on each line), which reads as one list.
//!
//! A **table** is a list of objects, named by its path from the top: `$` for the document itself, `$.data.items`,
//! `$["a.b"].items` for a name a path could not say otherwise. A path to one object is a table of one row.
//!
//! A **column** is a member's path inside a row: `name`, `address.city`. A list inside a row is not a column; one asked
//! for by name answers its JSON.

use std::borrow::Cow;

use cobolt_insight::files::{Columns, Sink};
use serde::de::{MapAccess, Visitor};
use serde::Deserializer as _;
use serde_json::value::RawValue;

/// How deep tables are looked for, and columns.
const DEPTH: usize = 8;
/// How many tables a file is asked to list.
const MAX_TABLES: usize = 200;

/// The top of a file: its one value, or the values of a JSON Lines file.
enum Top<'a> {
    One(&'a RawValue),
    Lines(Vec<&'a RawValue>),
}

fn top(text: &str) -> Result<Top<'_>, String> {
    let mut values = Vec::new();
    for v in serde_json::Deserializer::from_str(text).into_iter::<&RawValue>() {
        values.push(v.map_err(|e| format!("it is not JSON: {e}"))?);
    }
    match values.len() {
        0 => Err("it is empty".into()),
        1 => Ok(Top::One(values[0])),
        _ => Ok(Top::Lines(values)),
    }
}

fn is_object(v: &RawValue) -> bool {
    v.get().starts_with('{')
}

fn is_list(v: &RawValue) -> bool {
    v.get().starts_with('[')
}

/// An object's members, in the file's order; of two with one name, the last counts, as every JSON reader has it.
fn members(v: &RawValue) -> Result<Vec<(Cow<'_, str>, &RawValue)>, String> {
    struct Members;
    impl<'de> Visitor<'de> for Members {
        type Value = Vec<(Cow<'de, str>, &'de RawValue)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out: Self::Value = Vec::new();
            while let Some((k, v)) = map.next_entry::<Name<'de>, &'de RawValue>()? {
                match out.iter_mut().find(|(n, _)| *n == k.0) {
                    Some(have) => have.1 = v,
                    None => out.push((k.0, v)),
                }
            }
            Ok(out)
        }
    }
    serde_json::Deserializer::from_str(v.get()).deserialize_map(Members).map_err(|e| format!("it is not JSON: {e}"))
}

/// A member's name, borrowed when the file writes it with no escape.
struct Name<'a>(Cow<'a, str>);

impl<'de> serde::Deserialize<'de> for Name<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Text;
        impl<'de> Visitor<'de> for Text {
            type Value = Name<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a name")
            }
            fn visit_borrowed_str<E>(self, s: &'de str) -> Result<Self::Value, E> {
                Ok(Name(Cow::Borrowed(s)))
            }
            fn visit_str<E>(self, s: &str) -> Result<Self::Value, E> {
                Ok(Name(Cow::Owned(s.to_string())))
            }
        }
        d.deserialize_str(Text)
    }
}

fn elements(v: &RawValue) -> Result<Vec<&RawValue>, String> {
    serde_json::from_str(v.get()).map_err(|e| format!("it is not JSON: {e}"))
}

// ── Paths ────────────────────────────────────────────────────────────────────────────────────────

/// `name` as a path says it: plain after a dot, or `["…"]` when a dot, a bracket, a quote or a space is in it.
pub(crate) fn step(path: &str, name: &str) -> String {
    let plain = !name.is_empty() && name != "$" && !name.contains(|c: char| matches!(c, '.' | '[' | ']' | '"' | '\\') || c.is_whitespace() || c.is_control());
    match (plain, path.is_empty()) {
        (true, true) => name.to_string(),
        (true, false) => format!("{path}.{name}"),
        (false, _) => format!("{path}[{}]", serde_json::Value::from(name)),
    }
}

/// The names a path goes through. A leading `$` is the top.
pub(crate) fn steps(path: &str) -> Result<Vec<String>, String> {
    let bad = || format!("“{path}” is not a path: write it as $.data.items");
    let mut rest = path.trim();
    if let Some(r) = rest.strip_prefix('$').filter(|r| r.is_empty() || r.starts_with(['.', '['])) {
        rest = r;
    }
    let mut out = Vec::new();
    let mut first = true;
    while !rest.is_empty() {
        if rest.starts_with('[') {
            let mut names = serde_json::Deserializer::from_str(&rest[1..]).into_iter::<String>();
            let name = names.next().and_then(Result::ok).ok_or_else(bad)?;
            let end = 1 + names.byte_offset();
            rest = rest[end..].strip_prefix(']').ok_or_else(bad)?;
            out.push(name);
        } else {
            let r = match rest.strip_prefix('.') {
                Some(r) => r,
                None if first => rest,
                None => return Err(bad()),
            };
            let end = r.find(['.', '[']).unwrap_or(r.len());
            if end == 0 {
                return Err(bad());
            }
            out.push(r[..end].to_string());
            rest = &r[end..];
        }
        first = false;
    }
    Ok(out)
}

/// The value `path` leads to inside `v`; `None` when a name on the way is not there.
fn walk<'a>(v: &'a RawValue, path: &[String]) -> Result<Option<&'a RawValue>, String> {
    let mut at = v;
    for name in path {
        if !is_object(at) {
            return Ok(None);
        }
        match members(at)?.into_iter().find(|(n, _)| n == name) {
            Some((_, v)) => at = v,
            None => return Ok(None),
        }
    }
    Ok(Some(at))
}

// ── Tables, columns and rows ─────────────────────────────────────────────────────────────────────

pub(crate) fn tables(text: &str) -> Result<Vec<String>, String> {
    let one = match top(text)? {
        Top::Lines(_) => return Ok(vec!["$".into()]),
        Top::One(v) => v,
    };
    let mut out = Vec::new();
    find(one, "$", 0, &mut out)?;
    // One object with no list of objects in it is one row.
    if out.is_empty() && is_object(one) {
        out.push("$".into());
    }
    if out.is_empty() {
        return Err("it has no list of objects to read rows from".into());
    }
    Ok(out)
}

fn find(v: &RawValue, path: &str, depth: usize, out: &mut Vec<String>) -> Result<(), String> {
    if out.len() >= MAX_TABLES || depth > DEPTH {
        return Ok(());
    }
    if is_list(v) {
        if elements(v)?.iter().any(|e| is_object(e)) {
            out.push(path.to_string());
        }
    } else if is_object(v) {
        for (name, inner) in members(v)? {
            find(inner, &step(path, &name), depth + 1, out)?;
        }
    }
    Ok(())
}

/// The rows at `table`: a list's objects, or the one object there.
fn rows<'a>(text: &'a str, table: &str) -> Result<Vec<&'a RawValue>, String> {
    let path = steps(table)?;
    let found = match top(text)? {
        Top::Lines(lines) if path.is_empty() => return Ok(lines),
        Top::Lines(_) => return Err(format!("it holds a value on each line, so its one table is $, not {table}")),
        Top::One(v) => walk(v, &path)?.ok_or_else(|| format!("it has no {table}"))?,
    };
    if is_list(found) {
        elements(found)
    } else if is_object(found) {
        Ok(vec![found])
    } else {
        Err(format!("{table} is not a list of objects"))
    }
}

pub(crate) fn columns(text: &str, table: &str, look: usize) -> Result<Columns, String> {
    let mut out: Columns = Vec::new();
    for row in rows(text, table)?.into_iter().filter(|r| is_object(r)).take(look) {
        gather(row, "", 0, &mut out)?;
    }
    Ok(out)
}

fn gather(v: &RawValue, path: &str, depth: usize, out: &mut Columns) -> Result<(), String> {
    for (name, inner) in members(v)? {
        let here = step(path, &name);
        if is_object(inner) {
            if depth < DEPTH {
                gather(inner, &here, depth + 1, out)?;
            }
        } else if !is_list(inner) && !out.contains(&here) {
            out.push(here);
        }
    }
    Ok(())
}

pub(crate) fn read(text: &str, table: &str, columns: &[String], sink: &mut Sink) -> Result<(), String> {
    let paths: Vec<Vec<String>> = columns.iter().map(|c| steps(c)).collect::<Result<_, _>>()?;
    for (i, row) in rows(text, table)?.into_iter().enumerate() {
        if row.get() == "null" {
            continue;
        }
        if !is_object(row) {
            return Err(format!("row {} of {table} is not an object", i + 1));
        }
        // The row's own members once, whatever the number of columns.
        let own = members(row)?;
        let mut values = Vec::with_capacity(paths.len());
        for path in &paths {
            let first = path.first().and_then(|name| own.iter().find(|(n, _)| n == name));
            values.push(match first {
                Some((_, v)) => walk(v, &path[1..])?.map(value).transpose()?.flatten(),
                None => None,
            });
        }
        sink(values)?;
    }
    Ok(())
}

fn value(v: &RawValue) -> Result<Option<String>, String> {
    let raw = v.get();
    Ok(match raw.as_bytes().first() {
        Some(b'n') | None => None,
        Some(b'"') => Some(serde_json::from_str(raw).map_err(|e| format!("it is not JSON: {e}"))?),
        Some(b'-' | b'0'..=b'9') => Some(plain_number(raw)),
        _ => Some(raw.to_string()),
    })
}

/// A number without an exponent, digit for digit: `1.25e3` is `1250`, `5E-3` is `0.005`. An exponent past what any
/// column holds is left as the file writes it, which no number column accepts.
fn plain_number(raw: &str) -> String {
    let Some((mantissa, exponent)) = raw.split_once(['e', 'E']) else { return raw.to_string() };
    let Some(exponent) = exponent.parse::<i32>().ok().filter(|e| e.abs() <= 60) else { return raw.to_string() };
    let (sign, digits) = mantissa.strip_prefix('-').map_or(("", mantissa), |m| ("-", m));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all = format!("{whole}{fraction}");
    let point = whole.len() as i32 + exponent;
    let (w, f) = if point <= 0 {
        ("0".to_string(), format!("{}{all}", "0".repeat(point.unsigned_abs() as usize)))
    } else if point as usize >= all.len() {
        (format!("{all}{}", "0".repeat(point as usize - all.len())), String::new())
    } else {
        (all[..point as usize].to_string(), all[point as usize..].to_string())
    };
    let w = w.trim_start_matches('0');
    let f = f.trim_end_matches('0');
    let w = if w.is_empty() { "0" } else { w };
    if f.is_empty() {
        format!("{sign}{w}")
    } else {
        format!("{sign}{w}.{f}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_says_every_name_and_reads_back() {
        for name in ["items", "a.b", "a b", "", "$", "x\"y", "[0]", "é"] {
            let path = step("$", name);
            assert_eq!(steps(&path).unwrap(), [name], "{path}");
            assert_eq!(steps(&step(&path, "z")).unwrap(), [name, "z"]);
            assert_eq!(steps(&step("", name)).unwrap(), [name], "a column");
        }
        assert!(steps("$").unwrap().is_empty());
        for bad in ["$..a", "a.", "$[0]", "$[\"a\"", "$[\"a\"]b", "."] {
            assert!(steps(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_number_keeps_its_digits() {
        for (raw, text) in [("12345678901234567.89", "12345678901234567.89"), ("1.25e3", "1250"), ("-5E-3", "-0.005"), ("1.2345e2", "123.45"), ("0e5", "0"), ("1e999", "1e999"), ("0.10", "0.10")] {
            assert_eq!(plain_number(raw), text, "{raw}");
        }
    }
}
