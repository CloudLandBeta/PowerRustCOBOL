// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `list_controls` — which controls a form (or every form of the project) has, and a few of their
//! properties, in rows short enough that a coding agent never has to read a whole form file.
//!
//! `describe` answers *what the developer wrote about* each control; this answers *where it is and what
//! it says*. It reads a form with the model every other tool uses ([`cobolt_forms::load_form`]), so a
//! Desktop (`.cfrm`), a Web (`.wcfrm`) and a Mobile (`.mcfrm`) form answer alike. Read-only.
//!
//! An answer never grows past what a client takes in one piece: at most `limit` rows, and never more than
//! [`MAX_ANSWER_CHARS`] characters of them. What was cut is counted (`truncated`), and `total` is always
//! the number of controls that matched, as `check`'s counts are the whole report's.

use serde_json::{json, Map, Value};

use cobolt_forms::{Control, ControlType, PropValue};
use cobolt_mcp::Tool;

use crate::root::ProjectRoot;
use crate::tools::definitions::controls_of;

/// Rows an answer holds when the caller gives no `limit`.
pub const DEFAULT_LIMIT: u64 = 200;
/// The most rows a caller can ask for.
pub const MAX_LIMIT: u64 = 2000;
/// Characters of rows an answer holds, whatever the limit: a caller that asks for a long property of
/// every control gets the rows that fit, and the count of those that did not.
pub const MAX_ANSWER_CHARS: usize = 60_000;
/// A text property longer than this is cut, and named in the row's `clipped`.
pub const MAX_VALUE_CHARS: usize = 300;

/// What a row always carries; asking for one of these in `props` adds nothing.
const ROW_FIELDS: [&str; 9] = ["id", "type", "parent", "x", "y", "w", "h", "width", "height"];
/// The properties a row shows when `props` is absent: the text a control displays.
const DEFAULT_PROPS: [&str; 2] = ["Caption", "Text"];

pub fn tool() -> Tool {
    Tool {
        name: "list_controls".into(),
        description: Some(
            "List the controls of one form (.cfrm, .wcfrm or .mcfrm), or of every form of the project, one short \
             row each: {form, id, type, parent, x, y, w, h, props} — the form's path, the control's id and \
             type, the id of the container it sits in (null when it sits on the form), its designed position \
             and size, and the properties you ask for (by default Caption and Text, the text it shows). Use it \
             instead of reading a form file to learn what a form holds: filter by `type`, by `id` (a part of \
             it, or a pattern with * and ?) and by `visible`, and name the `props` you need (Visible and \
             Enabled are answered too). `total` is how many controls matched; at most `limit` rows come \
             back, and `truncated` says how many did not — narrow the filter or raise `limit`. A text longer \
             than 300 characters is cut and named in the row's `clipped`. Read-only."
                .into(),
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Optional project-relative form (.cfrm, .wcfrm or .mcfrm); omit for every form of the project." },
                "type": { "type": "string", "description": "Optional control type, any case: Button, Label, TextBox, DataGrid, Panel…" },
                "id": { "type": "string", "description": "Optional: a part of the control's id, or a pattern with * and ? matching the whole id (BTN-*, *-SAVE). Any case." },
                "visible": { "type": "boolean", "description": "Optional: only the controls whose own Visible flag is this." },
                "props": { "type": "array", "items": { "type": "string" },
                           "description": "Optional: the property names to show in each row's props (e.g. [\"Caption\", \"FontSize\", \"Visible\"]); a control without one leaves it out. Default: Caption and Text. [] shows none." },
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT,
                           "description": "Most rows to return (default 200)." }
            },
            "additionalProperties": false
        }),
        annotations: None,
    }
}

/// What a control must be to be listed.
struct Filter {
    /// The control type, lower case.
    kind: Option<String>,
    id: Option<IdMatch>,
    visible: Option<bool>,
}

enum IdMatch {
    /// Lower case; the id contains it.
    Part(String),
    /// Lower case; a pattern with `*` and `?` that the whole id matches.
    Pattern(Vec<char>),
}

impl IdMatch {
    fn new(text: &str) -> Self {
        let lower = text.to_lowercase();
        if lower.contains('*') || lower.contains('?') {
            Self::Pattern(lower.chars().collect())
        } else {
            Self::Part(lower)
        }
    }

    fn matches(&self, id: &str) -> bool {
        let id = id.to_lowercase();
        match self {
            Self::Part(part) => id.contains(part.as_str()),
            Self::Pattern(pattern) => glob(pattern, &id.chars().collect::<Vec<_>>()),
        }
    }
}

/// `*` is any run of characters (none included), `?` is exactly one.
fn glob(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn text_arg(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned()).filter(|s| !s.is_empty())),
        Some(_) => Err(format!("'{key}' is text")),
    }
}

impl Filter {
    fn from_args(args: &Value) -> Result<Self, String> {
        let visible = match args.get("visible") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err("'visible' is true or false".to_owned()),
        };
        Ok(Self {
            kind: text_arg(args, "type")?.map(|t| t.to_lowercase()),
            id: text_arg(args, "id")?.map(|id| IdMatch::new(&id)),
            visible,
        })
    }

    /// Whether the control passes the `id` and `visible` filters (its type is judged by the caller, which
    /// needs to know whether any control had it).
    fn admits(&self, c: &Control) -> bool {
        self.visible.is_none_or(|v| c.visible == v) && self.id.as_ref().is_none_or(|m| m.matches(&c.id))
    }
}

/// The property names to show: the caller's list (an array, or text with commas), or the default.
fn requested_props(args: &Value) -> Result<Vec<String>, String> {
    let names: Vec<String> = match args.get("props") {
        None | Some(Value::Null) => DEFAULT_PROPS.iter().map(|s| (*s).to_owned()).collect(),
        Some(Value::String(s)) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect(),
        Some(Value::Array(items)) => {
            let mut names = Vec::new();
            for item in items {
                let name = item.as_str().ok_or("'props' lists property names, as text")?.trim();
                if !name.is_empty() {
                    names.push(name.to_owned());
                }
            }
            names
        }
        Some(_) => return Err("'props' is a list of property names".to_owned()),
    };
    Ok(names.into_iter().filter(|n| !ROW_FIELDS.iter().any(|f| f.eq_ignore_ascii_case(n))).collect())
}

/// One property of a control as JSON, and whether its text was cut. `Visible` and `Enabled` are fields of
/// the control, not entries of its property bag; every other name is looked up in the bag, in any case.
fn property(c: &Control, name: &str) -> Option<(Value, bool)> {
    if name.eq_ignore_ascii_case("visible") {
        return Some((json!(c.visible), false));
    }
    if name.eq_ignore_ascii_case("enabled") {
        return Some((json!(c.enabled), false));
    }
    Some(match c.get_prop(name)? {
        PropValue::Int(n) => (json!(n), false),
        PropValue::Bool(b) => (json!(b), false),
        PropValue::String(s) if s.chars().count() > MAX_VALUE_CHARS => {
            let cut: String = s.chars().take(MAX_VALUE_CHARS).collect();
            (json!(format!("{cut}…")), true)
        }
        PropValue::String(s) => (json!(s), false),
    })
}

fn row(form: &str, c: &Control, props: &[String]) -> Value {
    let mut shown = Map::new();
    let mut clipped = Vec::new();
    for name in props {
        if let Some((value, was_cut)) = property(c, name) {
            if was_cut {
                clipped.push(name.clone());
            }
            shown.insert(name.clone(), value);
        }
    }
    let mut row = json!({
        "form": form,
        "id": c.id,
        "type": c.control_type.as_str(),
        "parent": c.parent,
        "x": c.rect.x,
        "y": c.rect.y,
        "w": c.rect.w,
        "h": c.rect.h,
        "props": shown,
    });
    if !clipped.is_empty() {
        row["clipped"] = json!(clipped);
    }
    row
}

/// The rows collected so far, and what was left out.
#[derive(Default)]
struct Rows {
    rows: Vec<Value>,
    /// Characters the rows take.
    chars: usize,
    /// Controls that matched every filter, listed or not.
    total: usize,
    /// No row is added after the limit or the character budget was reached.
    full: bool,
    /// Some control had the type the caller asked for.
    type_seen: bool,
}

impl Rows {
    /// Count a matching control and list it if there is room; `make` builds its row, and is not called
    /// once the answer is full.
    fn add(&mut self, limit: usize, make: impl FnOnce() -> Value) {
        self.total += 1;
        if self.full {
            return;
        }
        let row = make();
        let size = row.to_string().len();
        // The first row is always listed, so an answer is never empty because one control is large.
        if self.rows.len() >= limit || (!self.rows.is_empty() && self.chars + size > MAX_ANSWER_CHARS) {
            self.full = true;
            return;
        }
        self.chars += size;
        self.rows.push(row);
    }
}

pub fn run(root: &ProjectRoot, args: &Value) -> Result<Value, String> {
    let filter = Filter::from_args(args)?;
    let props = requested_props(args)?;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;

    let mut found = Rows::default();
    let mut scanned = 0usize;
    let mut unreadable: Vec<Value> = Vec::new();
    let mut scan = |label: &str, form: &cobolt_forms::Form| {
        scanned += 1;
        for c in controls_of(form) {
            if let Some(kind) = &filter.kind {
                if !c.control_type.as_str().eq_ignore_ascii_case(kind) {
                    continue;
                }
                found.type_seen = true;
            }
            if filter.admits(c) {
                found.add(limit, || row(label, c, &props));
            }
        }
    };

    match text_arg(args, "path")? {
        Some(rel) => {
            let abs = root.resolve(&rel)?;
            if !abs.is_file() {
                return Err(format!("'{rel}' does not exist"));
            }
            let ext = abs.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !cobolt_compiler::project_kind::is_form_extension(ext) {
                return Err(format!("'{rel}' is not a form (.cfrm, .wcfrm or .mcfrm)"));
            }
            let form = cobolt_forms::load_form(&abs).map_err(|e| format!("the form cannot be loaded: {e}"))?;
            scan(&root.relative(&abs).unwrap_or(rel), &form);
        }
        None => {
            let view = cobolt_compiler::project_manifest_view(root.manifest())?;
            for rel in &view.forms {
                match root.resolve(rel).ok().and_then(|abs| cobolt_forms::load_form(&abs).ok()) {
                    Some(form) => scan(rel, &form),
                    None => unreadable.push(json!({ "form": rel, "error": "the form cannot be loaded" })),
                }
            }
        }
    }

    // A type nobody has, and that is no control of the product, is a slip in the name: say so, so an agent
    // does not conclude the form has none.
    if let Some(kind) = &filter.kind {
        let known = ControlType::ALL.iter().any(|t| t.as_str().eq_ignore_ascii_case(kind));
        if !found.type_seen && !known {
            return Err(format!("'{kind}' is not a control type; kb_lookup finds a control by name"));
        }
    }

    let truncated = found.total - found.rows.len();
    let mut answer = json!({
        "forms": scanned,
        "total": found.total,
        "returned": found.rows.len(),
        "controls": found.rows,
    });
    if truncated > 0 {
        answer["truncated"] = json!(truncated);
        answer["hint"] = json!("the answer was cut: narrow it with path, type, id or visible, or raise limit");
    }
    if !unreadable.is_empty() {
        answer["unreadable"] = json!(unreadable);
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, id: &str) -> bool {
        IdMatch::new(pattern).matches(id)
    }

    #[test]
    fn an_id_filter_is_a_part_of_the_id_or_a_pattern_for_the_whole_of_it() {
        // No * or ?: a part, in any case.
        assert!(matches("save", "BTN-SAVE") && matches("BTN-", "btn-save") && !matches("cancel", "BTN-SAVE"));
        // With them: the whole id.
        assert!(matches("BTN-*", "BTN-SAVE") && matches("*-save", "BTN-SAVE") && matches("B?N-S*E", "BTN-SAVE"));
        assert!(matches("TN-S", "BTN-SAVE"), "a part matches anywhere inside");
        assert!(!matches("SAVE*", "BTN-SAVE"), "a pattern is anchored at both ends");
        assert!(!matches("BTN-?", "BTN-SAVE") && matches("BTN-????", "BTN-SAVE"));
        assert!(matches("*", "") && matches("**-**", "A-B") && !matches("?", ""));
        println!("list_controls: the id filter, a part (any case) and a pattern (whole id, * and ?), 13 checks");
    }
}
