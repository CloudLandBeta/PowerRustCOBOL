// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **JSON Patch** (RFC 6902) over JSON Pointers (RFC 6901), the form every change to an insight's draft
//! takes (spec 117 §3.4 `insight_apply_patch`, T33): `add`, `remove`, `replace`, `move`, `copy` and
//! `test`. A patch is applied whole or not at all: [`apply`] works on a copy and hands it back only when
//! every operation succeeded. A refusal names the operation by its place in the patch.

use serde_json::Value;

/// Applies `patch` (an array of operations) to a copy of `doc`. `Err` names the first operation that
/// failed and why; `doc` is untouched either way.
pub fn apply(doc: &Value, patch: &Value) -> Result<Value, String> {
    let ops = patch.as_array().ok_or("a patch is an array of operations")?;
    let mut out = doc.clone();
    for (i, op) in ops.iter().enumerate() {
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        let path = op.get("path").and_then(Value::as_str);
        let shown = format!("patch[{i}] ({name} {})", path.unwrap_or("?"));
        one(&mut out, op, name, path).map_err(|e| format!("{shown}: {e}"))?;
    }
    Ok(out)
}

fn one(doc: &mut Value, op: &Value, name: &str, path: Option<&str>) -> Result<(), String> {
    let path = path.ok_or("no \"path\"")?;
    let to = pointer(path)?;
    let value = || op.get("value").cloned().ok_or_else(|| "no \"value\"".to_string());
    let from = || -> Result<Vec<String>, String> { pointer(op.get("from").and_then(Value::as_str).ok_or("no \"from\"")?) };
    match name {
        "add" => add(doc, &to, value()?),
        "remove" => remove(doc, &to).map(drop),
        "replace" => {
            let v = value()?;
            *get_mut(doc, &to)? = v;
            Ok(())
        }
        "move" => {
            let from = from()?;
            if to.len() > from.len() && to[..from.len()] == from[..] {
                return Err("a value cannot be moved into itself".into());
            }
            let v = remove(doc, &from)?;
            add(doc, &to, v)
        }
        "copy" => {
            let v = get(doc, &from()?)?.clone();
            add(doc, &to, v)
        }
        "test" => {
            let v = value()?;
            if *get(doc, &to)? == v {
                Ok(())
            } else {
                Err("the value is not the one the patch expects".into())
            }
        }
        "" => Err("no \"op\"".into()),
        other => Err(format!("\"{other}\" is not an operation (add, remove, replace, move, copy, test)")),
    }
}

/// A JSON Pointer's reference tokens: `""` is the whole document, `/a~1b/0` is `["a/b", "0"]`.
pub fn pointer(text: &str) -> Result<Vec<String>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let rest = text.strip_prefix('/').ok_or_else(|| format!("\"{text}\" is not a JSON Pointer (it starts with /)"))?;
    Ok(rest.split('/').map(|t| t.replace("~1", "/").replace("~0", "~")).collect())
}

/// An array index: digits without a leading zero.
fn index(token: &str, len: usize, append: bool) -> Result<usize, String> {
    if append && token == "-" {
        return Ok(len);
    }
    let ok = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit()) && (token == "0" || !token.starts_with('0'));
    let i: usize = if ok { token.parse().map_err(|_| format!("\"{token}\" is not an array index"))? } else { return Err(format!("\"{token}\" is not an array index")) };
    let max = if append { len } else { len.saturating_sub(1) };
    if i > max || (!append && len == 0) {
        return Err(format!("index {i} is past the end of an array of {len}"));
    }
    Ok(i)
}

fn get<'a>(doc: &'a Value, path: &[String]) -> Result<&'a Value, String> {
    let mut at = doc;
    for t in path {
        at = match at {
            Value::Object(m) => m.get(t).ok_or_else(|| format!("no member \"{t}\""))?,
            Value::Array(a) => &a[index(t, a.len(), false)?],
            _ => return Err(format!("\"{t}\" is inside a value that has no members")),
        };
    }
    Ok(at)
}

fn get_mut<'a>(doc: &'a mut Value, path: &[String]) -> Result<&'a mut Value, String> {
    let mut at = doc;
    for t in path {
        at = match at {
            Value::Object(m) => m.get_mut(t).ok_or_else(|| format!("no member \"{t}\""))?,
            Value::Array(a) => {
                let i = index(t, a.len(), false)?;
                &mut a[i]
            }
            _ => return Err(format!("\"{t}\" is inside a value that has no members")),
        };
    }
    Ok(at)
}

fn add(doc: &mut Value, path: &[String], value: Value) -> Result<(), String> {
    let Some((last, parent)) = path.split_last() else {
        *doc = value;
        return Ok(());
    };
    match get_mut(doc, parent)? {
        Value::Object(m) => {
            m.insert(last.clone(), value);
            Ok(())
        }
        Value::Array(a) => {
            let i = index(last, a.len(), true)?;
            a.insert(i, value);
            Ok(())
        }
        _ => Err(format!("\"{last}\" cannot be added to a value that has no members")),
    }
}

fn remove(doc: &mut Value, path: &[String]) -> Result<Value, String> {
    let (last, parent) = path.split_last().ok_or("the whole document cannot be removed")?;
    match get_mut(doc, parent)? {
        Value::Object(m) => m.remove(last).ok_or_else(|| format!("no member \"{last}\"")),
        Value::Array(a) => {
            let i = index(last, a.len(), false)?;
            Ok(a.remove(i))
        }
        _ => Err(format!("\"{last}\" is inside a value that has no members")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(doc: Value, patch: Value) -> Value {
        apply(&doc, &patch).unwrap()
    }

    /// RFC 6902 appendix A, the cases a patch of an insight meets.
    #[test]
    fn every_operation_does_what_the_rfc_says() {
        assert_eq!(ok(json!({"foo": "bar"}), json!([{"op": "add", "path": "/baz", "value": "qux"}])), json!({"foo": "bar", "baz": "qux"}));
        assert_eq!(ok(json!({"foo": ["bar", "baz"]}), json!([{"op": "add", "path": "/foo/1", "value": "qux"}])), json!({"foo": ["bar", "qux", "baz"]}));
        assert_eq!(ok(json!({"foo": ["bar"]}), json!([{"op": "add", "path": "/foo/-", "value": ["abc"]}])), json!({"foo": ["bar", ["abc"]]}));
        assert_eq!(ok(json!({"baz": "qux", "foo": "bar"}), json!([{"op": "remove", "path": "/baz"}])), json!({"foo": "bar"}));
        assert_eq!(ok(json!({"foo": ["bar", "qux", "baz"]}), json!([{"op": "remove", "path": "/foo/1"}])), json!({"foo": ["bar", "baz"]}));
        assert_eq!(ok(json!({"baz": "qux"}), json!([{"op": "replace", "path": "/baz", "value": "boo"}])), json!({"baz": "boo"}));
        assert_eq!(
            ok(json!({"foo": {"bar": "baz", "waldo": "fred"}, "qux": {"corge": "grault"}}), json!([{"op": "move", "from": "/foo/waldo", "path": "/qux/thud"}])),
            json!({"foo": {"bar": "baz"}, "qux": {"corge": "grault", "thud": "fred"}})
        );
        assert_eq!(ok(json!({"foo": ["all", "grass", "cows", "eat"]}), json!([{"op": "move", "from": "/foo/1", "path": "/foo/3"}])), json!({"foo": ["all", "cows", "eat", "grass"]}));
        assert_eq!(ok(json!({"a": {"b": 1}}), json!([{"op": "copy", "from": "/a", "path": "/c"}])), json!({"a": {"b": 1}, "c": {"b": 1}}));
        assert_eq!(ok(json!({"/": 1, "m~n": 2}), json!([{"op": "replace", "path": "/~1", "value": 3}, {"op": "remove", "path": "/m~0n"}])), json!({"/": 3}));
        assert_eq!(ok(json!({"a": 1}), json!([{"op": "replace", "path": "", "value": [1]}])), json!([1]));
        assert_eq!(ok(json!({"baz": "qux", "foo": ["a", 2, "c"]}), json!([{"op": "test", "path": "/foo", "value": ["a", 2, "c"]}])), json!({"baz": "qux", "foo": ["a", 2, "c"]}));
    }

    /// A refused patch names the operation, and changes nothing even after earlier operations succeeded.
    #[test]
    fn a_patch_is_applied_whole_or_not_at_all() {
        let doc = json!({"pages": [{"name": "A"}]});
        let cases = [
            (json!([{"op": "replace", "path": "/pages/0/name", "value": "B"}, {"op": "remove", "path": "/pages/5"}]), "patch[1] (remove /pages/5): index 5 is past the end of an array of 1"),
            (json!([{"op": "test", "path": "/pages/0/name", "value": "Z"}]), "patch[0] (test /pages/0/name): the value is not the one the patch expects"),
            (json!([{"op": "add", "path": "/pages/01", "value": 1}]), "patch[0] (add /pages/01): \"01\" is not an array index"),
            (json!([{"op": "add", "path": "/pages/2", "value": 1}]), "patch[0] (add /pages/2): index 2 is past the end of an array of 1"),
            (json!([{"op": "replace", "path": "/missing", "value": 1}]), "patch[0] (replace /missing): no member \"missing\""),
            (json!([{"op": "move", "from": "/pages", "path": "/pages/0/x"}]), "patch[0] (move /pages/0/x): a value cannot be moved into itself"),
            (json!([{"op": "frob", "path": "/x"}]), "patch[0] (frob /x): \"frob\" is not an operation (add, remove, replace, move, copy, test)"),
            (json!([{"op": "add", "path": "x", "value": 1}]), "patch[0] (add x): \"x\" is not a JSON Pointer (it starts with /)"),
            (json!([{"op": "add", "path": "/y"}]), "patch[0] (add /y): no \"value\""),
            (json!([{"op": "remove", "path": ""}]), "patch[0] (remove ): the whole document cannot be removed"),
            (json!({"op": "add"}), "a patch is an array of operations"),
        ];
        for (patch, why) in cases {
            assert_eq!(apply(&doc, &patch).unwrap_err(), why);
        }
        assert_eq!(doc, json!({"pages": [{"name": "A"}]}));
    }
}
