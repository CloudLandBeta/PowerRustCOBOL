// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A step's settings** in the Data mode's inspector (spec 118 R3, R17; T16): what each kind of step does, edited in
//! place, and the formula editor.
//!
//! [`settings`] draws the editors of the selected step: a source's data source; a join's kind and its pairs of
//! matching columns; a filter's condition and a calculation's columns as formulas; an aggregate's groups and values;
//! the renames, retypes and removals of a Fields step; an Enrich step's provider, the columns it looks up and the
//! columns it adds; an Output's fields. Every editor carries `data-fset` (what it
//! changes), and `data-at` or `data-column` (which item), and [`set`] turns the page's change into one JSON Patch that
//! replaces the step. A formula is checked as it is typed by [`formula_check`], with the engine's own parser and type
//! checker, against the columns the step reads: the same code the Backend runs.

use serde_json::{json, Value};

use cobolt_insight::formula::{self, Type};
use cobolt_insight::model::ColumnType;

use crate::flow_texts::StepTexts;
use crate::parameters;
use crate::flows::{columns_of, esc, field_for, id_of, index_of, inputs_of, nodes};

const TYPES: &[&str] = &["text", "integer", "decimal", "date", "boolean"];
const HOWS: &[&str] = &["inner", "left", "right", "full"];
const OPS: &[&str] = &["sum", "count", "count_distinct", "avg", "min", "max", "first", "last"];
const AGGS: &[&str] = &["sum", "avg", "min", "max", "count"];

fn op_word(t: &StepTexts, op: &str) -> &'static str {
    match op {
        "sum" => t.op_sum,
        "count" => t.op_count,
        "count_distinct" => t.op_count_distinct,
        "avg" => t.op_avg,
        "min" => t.op_min,
        "max" => t.op_max,
        "first" => t.op_first,
        _ => t.op_last,
    }
}

fn how_word(t: &StepTexts, how: &str) -> &'static str {
    match how {
        "left" => t.how_left,
        "right" => t.how_right,
        "full" => t.how_full,
        _ => t.how_inner,
    }
}

fn type_word(t: &StepTexts, ty: Type) -> &'static str {
    match ty {
        Type::Number => t.ty_number,
        Type::Text => t.ty_text,
        Type::Date => t.ty_date,
        Type::Boolean => t.ty_boolean,
        Type::Null => t.ty_null,
    }
}

/// The `data-…` attributes that say what an editor changes.
fn attrs(what: &str, at: Option<usize>, column: Option<&str>) -> String {
    let mut s = format!(" data-fset=\"{}\"", esc(what));
    if let Some(i) = at {
        s.push_str(&format!(" data-at=\"{i}\""));
    }
    if let Some(c) = column {
        s.push_str(&format!(" data-column=\"{}\"", esc(c)));
    }
    s
}

fn select(what: &str, at: Option<usize>, column: Option<&str>, label: &str, options: &[(String, String)], chosen: &str) -> String {
    let mut s = format!("<select class=\"fsel\"{} aria-label=\"{}\">", attrs(what, at, column), esc(label));
    if !options.iter().any(|(v, _)| v == chosen) {
        // A value the step has that is no longer offered (a column gone upstream): shown, so the problem is visible.
        s.push_str(&format!("<option value=\"{0}\" selected>{0}</option>", esc(chosen)));
    }
    for (v, l) in options {
        s.push_str(&format!("<option value=\"{}\"{}>{}</option>", esc(v), if v == chosen { " selected" } else { "" }, esc(l)));
    }
    s.push_str("</select>");
    s
}

fn text_input(what: &str, at: Option<usize>, column: Option<&str>, label: &str, value: &str, placeholder: &str) -> String {
    format!(
        "<input class=\"ftext\"{} value=\"{}\" placeholder=\"{}\" aria-label=\"{}\" spellcheck=\"false\" autocomplete=\"off\">",
        attrs(what, at, column),
        esc(value),
        esc(placeholder),
        esc(label)
    )
}

fn remove_button(t: &StepTexts, what: &str, at: usize) -> String {
    format!("<button type=\"button\" class=\"ib fx\"{} title=\"{1}\" aria-label=\"{1}\">✕</button>", attrs(what, Some(at), None), esc(t.remove_item))
}

fn add_button(what: &str, label: &str) -> String {
    format!("<button type=\"button\" class=\"btn fadd\"{}>+ {}</button>", attrs(what, None, None), esc(label))
}

/// The names of the columns a step reads from its input `k`.
fn input_columns<'a>(opened: &'a Value, node: &Value, k: usize) -> &'a [Value] {
    inputs_of(node).get(k).map(|i| columns_of(&opened["analysis"], i)).unwrap_or(&[])
}

/// A sensitivity's place, lowest first: none, internal, personal, special (R25).
fn sensitivity_rank(word: Option<&str>) -> u8 {
    match word {
        Some("internal") => 1,
        Some("personal") => 2,
        Some("special") => 3,
        _ => 0,
    }
}

fn names(columns: &[Value]) -> Vec<String> {
    columns.iter().filter_map(|c| c["name"].as_str().map(String::from)).collect()
}

fn options_of(columns: &[Value]) -> Vec<(String, String)> {
    names(columns).into_iter().map(|n| (n.clone(), n)).collect()
}

fn type_of(columns: &[Value], name: &str) -> Option<String> {
    columns.iter().find(|c| c["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))).and_then(|c| c["type"].as_str().map(String::from))
}

fn numeric(ty: Option<&str>) -> bool {
    matches!(ty, Some("integer" | "decimal"))
}

/// The columns a formula of step `node` may read: its input's, then, for a calculation's column `at`, the columns
/// calculated above it, typed as the engine types them.
fn formula_columns(opened: &Value, node: &Value, at: Option<usize>) -> Vec<(String, Type)> {
    let mut cols: Vec<(String, Type)> = input_columns(opened, node, 0)
        .iter()
        .filter_map(|c| {
            let ty: ColumnType = serde_json::from_value(c["type"].clone()).ok()?;
            Some((c["name"].as_str()?.to_string(), Type::of_column(ty)))
        })
        .collect();
    if let (Some(at), Some(calcs)) = (at, node["columns"].as_array()) {
        for c in calcs.iter().take(at) {
            let name = c["name"].as_str().unwrap_or_default().to_string();
            let declared = c["type"].as_str().and_then(|t| serde_json::from_value::<ColumnType>(json!(t)).ok()).map(Type::of_column);
            let ty = declared.or_else(|| typed(opened, c["formula"].as_str().unwrap_or_default(), &cols).ok()).unwrap_or(Type::Null);
            cols.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
            cols.push((name, ty));
        }
    }
    cols
}

fn typed(opened: &Value, text: &str, cols: &[(String, Type)]) -> Result<Type, formula::FormulaError> {
    let expr = formula::with_parameters(formula::parse(text)?, &parameters::known(opened));
    formula::check(&expr, &|c| cols.iter().find(|(n, _)| n.eq_ignore_ascii_case(c)).map(|(_, t)| *t))
}

/// What the formula editor says of `text` in step `node` (`at`: a calculation's column): `(good, message)`.
fn verdict(t: &StepTexts, opened: &Value, node: &Value, at: Option<usize>, text: &str) -> (bool, String) {
    if text.trim().is_empty() {
        return (false, t.formula_empty.to_string());
    }
    match typed(opened, text, &formula_columns(opened, node, at)) {
        Err(e) => (false, e.to_string()),
        Ok(ty) if node["kind"] == "filter" && !matches!(ty, Type::Boolean | Type::Null) => (false, t.filter_not_boolean.to_string()),
        Ok(ty) => (true, t.formula_ok.replacen("{}", type_word(t, ty), 1)),
    }
}

/// `{"lang", "flow": api/flow's answer, "id", "at"?, "formula"}` → `{"ok", "text"}`: the formula as it is typed.
pub fn formula_check(arg: &Value) -> Value {
    let t = StepTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let opened = &arg["flow"];
    let Some(i) = index_of(&opened["flow"], arg["id"].as_str().unwrap_or_default()) else {
        return json!({"ok": false, "text": "no such step"});
    };
    let (ok, text) = verdict(t, opened, &nodes(&opened["flow"])[i], at_of(arg), arg["formula"].as_str().unwrap_or_default());
    json!({"ok": ok, "text": text})
}

fn formula_editor(t: &StepTexts, opened: &Value, node: &Value, what: &str, at: Option<usize>, text: &str) -> String {
    let (ok, said) = verdict(t, opened, node, at, text);
    let mut s = format!(
        "<div class=\"fformula\"><textarea class=\"fcode\"{} rows=\"3\" spellcheck=\"false\" autocomplete=\"off\" aria-label=\"{}\">{}</textarea>",
        attrs(what, at, None),
        esc(t.formula),
        esc(text)
    );
    s.push_str(&format!("<p class=\"fcheck {}\" data-check>{}</p>", if ok { "ok" } else { "bad" }, esc(&said)));
    s.push_str(&format!("<details class=\"finsert\"><summary>{}</summary><div class=\"chips\">", esc(t.insert)));
    for (name, _) in formula_columns(opened, node, at) {
        s.push_str(&format!("<button type=\"button\" class=\"chip\" data-insert=\"[{0}]\">{0}</button>", esc(&name)));
    }
    for p in parameters::known(opened) {
        s.push_str(&format!("<button type=\"button\" class=\"chip param\" data-insert=\"[param:{0}]\">param:{0}</button>", esc(&p.name)));
    }
    s.push_str("</div><div class=\"chips fns\">");
    for f in formula::FUNCTIONS {
        s.push_str(&format!("<button type=\"button\" class=\"chip fn\" data-insert=\"{f}(\">{f}</button>"));
    }
    s.push_str("</div></details></div>");
    s
}

/// The provider an Enrich step names, from api/flow's catalogue.
fn provider_of<'a>(opened: &'a Value, name: &str) -> Option<&'a Value> {
    opened["providers"].as_array()?.iter().find(|p| p["name"].as_str() == Some(name))
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// What a new Enrich step on provider `p` reads and adds, over the columns `cols` it reads: each value from the
/// column of its name, else one whose name holds it, else the first text column; and the first column the provider
/// adds that the step does not have yet. For a provider that sends the values out, only a column of the same name is
/// proposed: which others may leave is the developer's to say.
pub(crate) fn propose_enrich(p: &Value, cols: &[Value]) -> (Value, Value) {
    let names = names(cols);
    let leaves = p["sendsTo"].is_string();
    let mut map = serde_json::Map::new();
    for input in list(p, "inputs") {
        let want = input["name"].as_str().unwrap_or_default();
        let pick = names
            .iter()
            .find(|c| c.eq_ignore_ascii_case(want))
            .or_else(|| names.iter().find(|c| !leaves && c.to_ascii_lowercase().contains(&want.to_ascii_lowercase())))
            .or_else(|| names.iter().find(|c| !leaves && type_of(cols, c).as_deref() == Some("text")))
            .cloned();
        if let Some(c) = pick {
            map.insert(want.to_string(), json!(c));
        }
    }
    let mut add = serde_json::Map::new();
    if let Some(o) = list(p, "outputs").iter().filter_map(|o| o["name"].as_str()).find(|o| !names.iter().any(|c| c.eq_ignore_ascii_case(o))) {
        add.insert(o.to_string(), json!(o));
    }
    (Value::Object(map), Value::Object(add))
}

/// The settings of step `id`, for the inspector.
pub fn settings(lang: &str, opened: &Value, id: &str) -> String {
    let t = StepTexts::of(lang);
    let Some(i) = index_of(&opened["flow"], id) else { return String::new() };
    let n = &nodes(&opened["flow"])[i];
    let kind = n["kind"].as_str().unwrap_or_default();
    // `data-of`: the step an editor belongs to, read when it is written, even after the selection moved on.
    let mut s = format!("<section class=\"fsettings\" data-of=\"{}\"><h4>{}</h4>", esc(id), esc(t.settings));
    s.push_str(&format!(
        "<label class=\"frow\"><span>{}</span>{}</label>",
        esc(t.step_name),
        text_input("id", None, None, t.step_name, id, t.step_name_hint).replacen("<input", &format!("<input title=\"{}\"", esc(t.step_name_hint)), 1)
    ));
    match kind {
        "source" => {
            let sources: Vec<(String, String)> = opened["sources"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), format!("{} ({})", x["name"].as_str()?, x["table"].as_str()?)))).collect())
                .unwrap_or_default();
            s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.data_source), select("source", None, None, t.data_source, &sources, n["source"].as_str().unwrap_or_default())));
        }
        "join" => {
            let hows: Vec<(String, String)> = HOWS.iter().map(|h| (h.to_string(), how_word(t, h).to_string())).collect();
            s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.join_how), select("how", None, None, t.join_how, &hows, n["how"].as_str().unwrap_or("inner"))));
            s.push_str(&format!("<h5>{}</h5>", esc(t.keys)));
            if inputs_of(n).len() < 2 {
                s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.join_needs_two)));
            } else {
                let (left, right) = (options_of(input_columns(opened, n, 0)), options_of(input_columns(opened, n, 1)));
                s.push_str(&format!("<div class=\"fpairs\"><span class=\"fcap\">{}</span><span></span><span class=\"fcap\">{}</span><span></span>", esc(t.left), esc(t.right)));
                for (k, pair) in n["on"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                    s.push_str(&select("on-left", Some(k), None, t.left, &left, pair[0].as_str().unwrap_or_default()));
                    s.push_str("<span class=\"feq\">=</span>");
                    s.push_str(&select("on-right", Some(k), None, t.right, &right, pair[1].as_str().unwrap_or_default()));
                    s.push_str(&remove_button(t, "on-remove", k));
                }
                s.push_str("</div>");
                s.push_str(&add_button("on-add", t.add_key));
            }
        }
        "filter" => {
            s.push_str(&format!("<h5>{}</h5><p class=\"fnote\">{}</p>", esc(t.formula), esc(t.filter_hint)));
            s.push_str(&formula_editor(t, opened, n, "formula", None, n["formula"].as_str().unwrap_or_default()));
        }
        "calculate" => {
            s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.calc_hint)));
            let mut types: Vec<(String, String)> = vec![(String::new(), t.type_auto.to_string())];
            types.extend(TYPES.iter().map(|x| (x.to_string(), x.to_string())));
            for (k, c) in n["columns"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                s.push_str("<div class=\"fitem\"><div class=\"fline\">");
                s.push_str(&text_input("calc-name", Some(k), None, t.name, c["name"].as_str().unwrap_or_default(), t.name));
                s.push_str(&select("calc-type", Some(k), None, t.type_label, &types, c["type"].as_str().unwrap_or_default()));
                s.push_str(&remove_button(t, "calc-remove", k));
                s.push_str("</div>");
                s.push_str(&formula_editor(t, opened, n, "calc-formula", Some(k), c["formula"].as_str().unwrap_or_default()));
                s.push_str("</div>");
            }
            s.push_str(&add_button("calc-add", t.add_column));
        }
        "aggregate" => {
            let cols = input_columns(opened, n, 0);
            let group: Vec<&str> = n["group"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            s.push_str(&format!("<h5>{}</h5><div class=\"fchecks\">", esc(t.group_by)));
            for c in names(cols) {
                s.push_str(&format!(
                    "<label class=\"fcheckbox\"><input type=\"checkbox\"{}{}> {}</label>",
                    attrs("group", None, Some(&c)),
                    if group.iter().any(|g| g.eq_ignore_ascii_case(&c)) { " checked" } else { "" },
                    esc(&c)
                ));
            }
            s.push_str(&format!("</div><h5>{}</h5>", esc(t.values)));
            let ops: Vec<(String, String)> = OPS.iter().map(|o| (o.to_string(), op_word(t, o).to_string())).collect();
            let mut of: Vec<(String, String)> = vec![(String::new(), t.all_rows.to_string())];
            of.extend(options_of(cols));
            for (k, v) in n["values"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                s.push_str("<div class=\"fline\">");
                s.push_str(&text_input("value-name", Some(k), None, t.name, v["name"].as_str().unwrap_or_default(), t.name));
                s.push_str(&select("value-op", Some(k), None, t.summarize, &ops, v["op"].as_str().unwrap_or("count")));
                s.push_str(&select("value-column", Some(k), None, t.summarize, &of, v["column"].as_str().unwrap_or_default()));
                s.push_str(&remove_button(t, "value-remove", k));
                s.push_str("</div>");
            }
            s.push_str(&add_button("value-add", t.add_value));
        }
        "fields" => {
            s.push_str(&format!("<p class=\"fnote\">{}</p><table class=\"fcolumns fedit\"><tbody>", esc(t.fields_hint)));
            let changes = n["columns"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            let mut types: Vec<(String, String)> = vec![(String::new(), t.keep_type.to_string())];
            types.extend(TYPES.iter().map(|x| (x.to_string(), x.to_string())));
            for c in input_columns(opened, n, 0) {
                let name = c["name"].as_str().unwrap_or_default();
                let change = changes.iter().find(|x| x["column"].as_str().is_some_and(|y| y.eq_ignore_ascii_case(name)));
                let gone = change.is_some_and(|x| x["remove"].as_bool() == Some(true));
                s.push_str(&format!("<tr{}><td>{}<small>{}</small></td><td>", if gone { " class=\"gone\"" } else { "" }, esc(name), esc(c["type"].as_str().unwrap_or_default())));
                s.push_str(&text_input("field-rename", None, Some(name), t.new_name, change.and_then(|x| x["rename"].as_str()).unwrap_or_default(), t.new_name));
                s.push_str("</td><td>");
                s.push_str(&select("field-type", None, Some(name), t.type_label, &types, change.and_then(|x| x["type"].as_str()).unwrap_or_default()));
                s.push_str(&format!(
                    "</td><td><label class=\"fcheckbox\" title=\"{0}\"><input type=\"checkbox\"{1}{2} aria-label=\"{0}\"></label></td></tr>",
                    esc(t.drop_column),
                    attrs("field-remove", None, Some(name)),
                    if gone { " checked" } else { "" }
                ));
            }
            s.push_str("</tbody></table>");
        }
        "output" => {
            s.push_str(&format!("<h5>{}</h5><p class=\"fnote\">{}</p>", esc(crate::flow_texts::FlowTexts::of(lang).curated), esc(t.output_hint)));
            let cols = input_columns(opened, n, 0);
            let roles = vec![("dimension".to_string(), t.dimension.to_string()), ("measure".to_string(), t.measure.to_string())];
            let aggs: Vec<(String, String)> = AGGS.iter().map(|a| (a.to_string(), op_word(t, a).to_string())).collect();
            let formats: Vec<(String, String)> = [("", t.by_type), ("money", t.money), ("int", t.whole), ("dec", t.decimal_number), ("percent", t.percentage)].map(|(v, w)| (v.to_string(), w.to_string())).into();
            let ways = vec![("up".to_string(), t.higher.to_string()), ("down".to_string(), t.lower.to_string())];
            let fields = n["fields"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            for (k, f) in fields.iter().enumerate() {
                let column = f["column"].as_str().unwrap_or_default();
                s.push_str(&format!("<div class=\"fitem\"><div class=\"fline\"><code class=\"fcol\">{}</code><small>{}</small>", esc(column), esc(&type_of(cols, column).unwrap_or_default())));
                s.push_str(&remove_button(t, "out-remove", k));
                s.push_str("</div><div class=\"fline\">");
                s.push_str(&text_input("out-label", Some(k), None, t.label, f["label"].as_str().unwrap_or_default(), t.label));
                let role = f["role"].as_str().unwrap_or("dimension");
                s.push_str(&select("out-role", Some(k), None, t.role, &roles, role));
                if role == "measure" {
                    s.push_str(&select("out-agg", Some(k), None, t.summarize, &aggs, f["agg"].as_str().unwrap_or("sum")));
                }
                s.push_str("</div>");
                if role == "measure" {
                    s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.shown_as), select("out-format", Some(k), None, t.shown_as, &formats, f["format"].as_str().unwrap_or_default())));
                    s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.better_when), select("out-better", Some(k), None, t.better_when, &ways, f["better"].as_str().unwrap_or("up"))));
                }
                // The personal-data gate (spec 118 R26, T23): who may see a personal or special field, and why.
                let level = sensitivity_rank(cols.iter().find(|c| c["name"].as_str() == Some(column)).and_then(|c| c["sensitivity"].as_str())).max(sensitivity_rank(f["sensitivity"].as_str()));
                if level >= 2 {
                    let readers: Vec<&str> = f["readers"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                    s.push_str(&format!("<p class=\"fnote fgate\">{}</p>", esc(if level >= 3 { t.gate_special } else { t.gate_personal })));
                    s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.readers), text_input("out-readers", Some(k), None, t.readers, &readers.join(", "), t.readers_hint)));
                    if level >= 3 {
                        s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.purpose), text_input("out-purpose", Some(k), None, t.purpose, f["purpose"].as_str().unwrap_or_default(), t.purpose_hint)));
                    }
                }
                s.push_str("</div>");
            }
            let used: Vec<&str> = fields.iter().filter_map(|f| f["column"].as_str()).collect();
            let mut free: Vec<(String, String)> = vec![(String::new(), t.add_field.to_string())];
            free.extend(options_of(cols).into_iter().filter(|(c, _)| !used.iter().any(|u| u.eq_ignore_ascii_case(c))));
            if free.len() > 1 {
                s.push_str(&select("out-add", None, None, t.add_field, &free, ""));
            }
            // Spec 118 T19 (R14): when the flow's rows are computed, said for the whole flow at its Output.
            let refresh = &opened["flow"]["refresh"];
            let materialized = refresh["mode"].as_str() == Some("materialized");
            let modes = vec![("live".to_string(), t.refresh_live.to_string()), ("materialized".to_string(), t.refresh_materialized.to_string())];
            s.push_str(&format!("<h5>{}</h5>", esc(t.refresh)));
            s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.refresh), select("out-refresh", None, None, t.refresh, &modes, if materialized { "materialized" } else { "live" })));
            if materialized {
                let every = refresh["every_minutes"].as_u64().map(|m| m.to_string()).unwrap_or_default();
                s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.refresh_every), text_input("out-every", None, None, t.refresh_every, &every, t.refresh_every_hint)));
            }
            s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(if materialized { t.refresh_hint_materialized } else { t.refresh_hint_live })));
        }
        "enrich" => {
            let providers: Vec<(String, String)> = opened["providers"].as_array().map(|a| a.iter().filter_map(|p| Some((p["name"].as_str()?.to_string(), p["name"].as_str()?.to_string()))).collect()).unwrap_or_default();
            if providers.is_empty() {
                s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.no_providers)));
            }
            let chosen = n["provider"].as_str().unwrap_or_default();
            s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.provider), select("provider", None, None, t.provider, &providers, chosen)));
            if let Some(p) = provider_of(opened, chosen) {
                s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(p["about"].as_str().unwrap_or_default())));
                let mut columns: Vec<(String, String)> = vec![(String::new(), t.pick_column.to_string())];
                columns.extend(options_of(input_columns(opened, n, 0)));
                s.push_str(&format!("<h5>{}</h5>", esc(t.enrich_reads)));
                for input in list(p, "inputs") {
                    let name = input["name"].as_str().unwrap_or_default();
                    let from = n["map"][name].as_str().unwrap_or_default();
                    s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(name), select("map", None, Some(name), name, &columns, from)));
                }
                s.push_str(&format!("<h5>{}</h5><table class=\"fcolumns fedit fadds\"><tbody>", esc(t.enrich_adds)));
                let add = n["add"].as_object();
                for o in list(p, "outputs") {
                    let name = o["name"].as_str().unwrap_or_default();
                    let as_ = add.and_then(|m| m.iter().find(|(_, v)| v.as_str() == Some(name)).map(|(k, _)| k.clone()));
                    s.push_str(&format!(
                        "<tr{}><td><label class=\"fcheckbox\"><input type=\"checkbox\"{}{} aria-label=\"{}\"> {}</label></td><td>",
                        if as_.is_some() { "" } else { " class=\"off\"" },
                        attrs("add-pick", None, Some(name)),
                        if as_.is_some() { " checked" } else { "" },
                        esc(name),
                        esc(name)
                    ));
                    if let Some(a) = &as_ {
                        s.push_str(&text_input("add-name", None, Some(name), t.new_name, a, name));
                    }
                    s.push_str("</td></tr>");
                }
                s.push_str("</tbody></table>");
                if let Some(to) = p["sendsTo"].as_str() {
                    // Spec 118 R22: what leaves, to whom, and why.
                    let sent: Vec<&str> = list(p, "inputs").iter().filter_map(|i| n["map"][i["name"].as_str()?].as_str()).collect();
                    let sent = if sent.is_empty() { t.leaves_nothing.to_string() } else { sent.join(", ") };
                    s.push_str(&format!("<p class=\"fnote fleaves\">{}</p>", esc(&t.leaves.replacen("{columns}", &sent, 1).replacen("{to}", to, 1))));
                    s.push_str(&format!(
                        "<label class=\"frow\"><span>{}</span>{}</label>",
                        esc(t.purpose),
                        text_input("purpose", None, None, t.purpose, n["purpose"].as_str().unwrap_or_default(), t.sent_purpose_hint)
                    ));
                    let days = n["expiry_days"].as_u64().map(|d| d.to_string()).unwrap_or_default();
                    s.push_str(&format!("<label class=\"frow\"><span>{}</span>{}</label>", esc(t.expiry), text_input("expiry", None, None, t.expiry, &days, t.expiry_hint)));
                }
                if p["tier"].as_u64() == Some(1) {
                    s.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.stays_in_backend)));
                }
                let from: Vec<String> = list(p, "sources")
                    .iter()
                    .map(|x| {
                        // A service has no release, and a table may not say its licence.
                        let mut d = [x["name"].as_str(), x["release"].as_str()].into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
                        if let Some(l) = x["licence"].as_str().filter(|l| !l.is_empty()) {
                            d.push_str(&format!(" ({l})"));
                        }
                        if let Some(a) = x["attribution"].as_str() {
                            d.push_str(&format!(" — {a}"));
                        }
                        d
                    })
                    .collect();
                if !from.is_empty() {
                    s.push_str(&format!("<p class=\"fnote fsources\">{}</p>", esc(&t.data_from.replacen("{}", &from.join("; "), 1))));
                }
            }
        }
        "union" => {
            s.push_str(&format!("<p class=\"fnote\">{}</p><h5>{}</h5><ul class=\"freads\">", esc(t.union_hint), esc(t.reads)));
            for i in inputs_of(n) {
                s.push_str(&format!("<li>{}</li>", esc(i)));
            }
            s.push_str("</ul>");
        }
        _ => {}
    }
    s.push_str("</section>");
    s
}

fn at_of(arg: &Value) -> Option<usize> {
    arg["at"].as_u64().map(|x| x as usize).or_else(|| arg["at"].as_str().and_then(|x| x.parse().ok()))
}

/// A name not in `taken`: `base`, else `base_2`, `base_3`…
fn fresh(base: &str, taken: &[String]) -> String {
    let free = |c: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(c));
    if free(base) {
        return base.to_string();
    }
    (2..).map(|k| format!("{base}_{k}")).find(|c| free(c)).expect("a free name")
}

fn item<'a>(n: &'a mut Value, list: &str, at: Option<usize>) -> Result<&'a mut Value, String> {
    let at = at.ok_or("which item: \"at\"")?;
    n.get_mut(list).and_then(Value::as_array_mut).and_then(|a| a.get_mut(at)).ok_or_else(|| format!("no item {at} in {list}"))
}

fn remove_at(n: &mut Value, list: &str, at: Option<usize>) -> Result<(), String> {
    let at = at.ok_or("which item: \"at\"")?;
    let a = n.get_mut(list).and_then(Value::as_array_mut).ok_or_else(|| format!("no {list}"))?;
    if at >= a.len() {
        return Err(format!("no item {at} in {list}"));
    }
    a.remove(at);
    Ok(())
}

fn push(n: &mut Value, list: &str, v: Value) {
    if !n[list].is_array() {
        n[list] = json!([]);
    }
    n[list].as_array_mut().expect("an array").push(v);
}

/// Sets `key` to `value`, or removes it for "".
fn set_or_clear(o: &mut Value, key: &str, value: &str) {
    match (value.is_empty(), o.as_object_mut()) {
        (true, Some(m)) => {
            m.remove(key);
        }
        (false, _) => o[key] = json!(value),
        _ => {}
    }
}

fn one_of(value: &str, allowed: &[&str], what: &str) -> Result<(), String> {
    if allowed.contains(&value) { Ok(()) } else { Err(format!("{what}: one of {}", allowed.join(", "))) }
}

/// A step renamed: its id, every step that reads it, and its place.
fn rename(t: &StepTexts, flow: &Value, id: &str, to: &str) -> Result<Value, String> {
    let to = to.trim();
    if to == id {
        return Ok(json!({"patch": [], "id": id}));
    }
    let good = to.len() <= 64 && to.starts_with(|c: char| c.is_ascii_alphabetic()) && to.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !good {
        return Err(t.bad_step_name.into());
    }
    if index_of(flow, to).is_some() {
        return Err(t.taken_step_name.replacen("{}", to, 1));
    }
    let renamed: Vec<Value> = nodes(flow)
        .iter()
        .map(|n| {
            let mut n = n.clone();
            if id_of(&n) == id {
                n["id"] = json!(to);
            }
            // `get_mut`, not `n["inputs"]`: indexing would write `"inputs": null` into a source.
            if let Some(a) = n.get_mut("inputs").and_then(Value::as_array_mut) {
                for x in a.iter_mut().filter(|x| x.as_str() == Some(id)) {
                    *x = json!(to);
                }
            }
            n
        })
        .collect();
    let mut patch = vec![json!({"op": "replace", "path": "/nodes", "value": renamed})];
    if let Some(at) = flow["layout"].get(id) {
        let mut layout = flow["layout"].clone();
        let m = layout.as_object_mut().expect("an object");
        m.remove(id);
        m.insert(to.to_string(), at.clone());
        patch.push(json!({"op": "replace", "path": "/layout", "value": layout}));
    }
    Ok(json!({"patch": patch, "id": to}))
}

/// `{"lang", "flow": api/flow's answer, "id", "what", "value", "at"?, "column"?, "checked"?}`: one change to step `id`.
/// Answers `{"patch", "id"}` (`id` the step's name after the change).
pub fn set(arg: &Value) -> Result<Value, String> {
    let t = StepTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let opened = &arg["flow"];
    let flow = &opened["flow"];
    let id = arg["id"].as_str().unwrap_or_default();
    let i = index_of(flow, id).ok_or("no such step")?;
    let what = arg["what"].as_str().unwrap_or_default();
    let value = arg["value"].as_str().unwrap_or_default();
    let at = at_of(arg);
    let column = arg["column"].as_str().unwrap_or_default();
    if what == "id" {
        return rename(t, flow, id, value);
    }
    let before = &nodes(flow)[i];
    let kind = before["kind"].as_str().unwrap_or_default();
    let owner = match what {
        "source" => "source",
        "how" | "on-left" | "on-right" | "on-add" | "on-remove" => "join",
        "formula" => "filter",
        w if w.starts_with("calc-") => "calculate",
        w if w == "group" || w.starts_with("value-") => "aggregate",
        w if w.starts_with("field-") => "fields",
        w if w.starts_with("out-") => "output",
        "provider" | "map" | "add-pick" | "add-name" | "purpose" | "expiry" => "enrich",
        other => return Err(format!("{other} is not a setting")),
    };
    if owner != kind {
        return Err(format!("{what} is a setting of a {owner} step, and {id} is a {kind} step"));
    }
    // Spec 118 T19: the flow's refresh, set at its Output, is the flow's own: a patch of `/refresh`, not of the step.
    if what == "out-refresh" || what == "out-every" {
        let had = flow.get("refresh").filter(|r| !r.is_null());
        let wanted = match what {
            "out-refresh" => {
                one_of(value, &["live", "materialized"], "refresh")?;
                (value == "materialized").then(|| json!({"mode": "materialized", "every_minutes": had.and_then(|r| r["every_minutes"].as_u64()).unwrap_or(60)}))
            }
            _ => {
                let v = value.trim();
                if v.is_empty() {
                    Some(json!({"mode": "materialized"}))
                } else {
                    let m: u32 = v.parse().map_err(|_| format!("“{v}” is not a number of minutes"))?;
                    Some(json!({"mode": "materialized", "every_minutes": m}))
                }
            }
        };
        let patch = match (had, wanted) {
            (None, None) => vec![],
            (Some(_), None) => vec![json!({"op": "remove", "path": "/refresh"})],
            (Some(h), Some(w)) if *h == w => vec![],
            (_, Some(w)) => vec![json!({"op": "add", "path": "/refresh", "value": w})],
        };
        return Ok(json!({"patch": patch, "id": id}));
    }
    let mut n = before.clone();
    let cols0: Vec<Value> = input_columns(opened, before, 0).to_vec();
    match what {
        "source" => n["source"] = json!(value),
        "how" => {
            one_of(value, HOWS, "how")?;
            n["how"] = json!(value);
        }
        "on-left" | "on-right" => item(&mut n, "on", at)?[if what == "on-left" { 0 } else { 1 }] = json!(value),
        "on-add" => {
            let right = names(input_columns(opened, before, 1));
            let have: Vec<(String, String)> = n["on"].as_array().map(|a| a.iter().filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string()))).collect()).unwrap_or_default();
            let pair = names(&cols0)
                .into_iter()
                .find(|l| right.iter().any(|r| r.eq_ignore_ascii_case(l)) && !have.iter().any(|(a, _)| a.eq_ignore_ascii_case(l)))
                .map(|l| (l.clone(), right.iter().find(|r| r.eq_ignore_ascii_case(&l)).cloned().unwrap_or(l)))
                .or_else(|| Some((names(&cols0).first()?.clone(), right.first()?.clone())))
                .ok_or("the join's inputs have no columns")?;
            push(&mut n, "on", json!([pair.0, pair.1]));
        }
        "on-remove" => remove_at(&mut n, "on", at)?,
        "formula" => n["formula"] = json!(value),
        "provider" => {
            let p = provider_of(opened, value).ok_or_else(|| format!("there is no enrichment provider {value}"))?;
            let (map, add) = propose_enrich(p, &cols0);
            n["provider"] = json!(value);
            n["map"] = map;
            n["add"] = add;
            // Both were said of the provider before.
            if let Some(m) = n.as_object_mut() {
                m.remove("purpose");
                m.remove("expiry_days");
            }
        }
        "purpose" | "expiry" => {
            let v = value.trim();
            let key = if what == "purpose" { "purpose" } else { "expiry_days" };
            let m = n.as_object_mut().ok_or("a step that is not an object")?;
            if v.is_empty() {
                m.remove(key);
            } else if what == "purpose" {
                m.insert(key.into(), json!(v));
            } else {
                let days: u32 = v.parse().map_err(|_| format!("“{v}” is not a number of days"))?;
                m.insert(key.into(), json!(days));
            }
        }
        "map" => {
            if !n["map"].is_object() {
                n["map"] = json!({});
            }
            let m = n["map"].as_object_mut().expect("an object");
            if value.is_empty() {
                m.remove(column);
            } else {
                m.insert(column.to_string(), json!(value));
            }
        }
        "add-pick" => {
            if !n["add"].is_object() {
                n["add"] = json!({});
            }
            let on = arg["checked"].as_bool().unwrap_or(false);
            let mut taken = names(&cols0);
            let m = n["add"].as_object_mut().expect("an object");
            m.retain(|_, v| v.as_str() != Some(column));
            if on {
                taken.extend(m.keys().cloned());
                m.insert(fresh(column, &taken), json!(column));
            }
        }
        "add-name" => {
            let to = value.trim();
            if to.is_empty() {
                return Err(t.new_name.into());
            }
            let m = n.get_mut("add").and_then(Value::as_object_mut).ok_or("the step adds nothing")?;
            let from = m.iter().find(|(_, v)| v.as_str() == Some(column)).map(|(k, _)| k.clone()).ok_or_else(|| format!("the step does not add {column}"))?;
            if from != to {
                m.remove(&from);
                m.insert(to.to_string(), json!(column));
            }
        }
        "calc-name" => item(&mut n, "columns", at)?["name"] = json!(value.trim()),
        "calc-formula" => item(&mut n, "columns", at)?["formula"] = json!(value),
        "calc-type" => {
            if !value.is_empty() {
                one_of(value, TYPES, "type")?;
            }
            set_or_clear(item(&mut n, "columns", at)?, "type", value);
        }
        "calc-add" => {
            let mut taken = names(&cols0);
            taken.extend(n["columns"].as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
            push(&mut n, "columns", json!({"name": fresh("new_column", &taken), "formula": ""}));
        }
        "calc-remove" => remove_at(&mut n, "columns", at)?,
        "group" => {
            let on = arg["checked"].as_bool().unwrap_or(false);
            let mut group: Vec<String> = n["group"].as_array().map(|a| a.iter().filter_map(|g| g.as_str().map(String::from)).collect()).unwrap_or_default();
            group.retain(|g| !g.eq_ignore_ascii_case(column));
            if on {
                group.push(column.to_string());
            }
            // In the order of the columns the step reads, as the canvas lists them.
            let order = names(&cols0);
            group.sort_by_key(|g| order.iter().position(|c| c.eq_ignore_ascii_case(g)).unwrap_or(usize::MAX));
            if group.is_empty() {
                if let Some(m) = n.as_object_mut() {
                    m.remove("group");
                }
            } else {
                n["group"] = json!(group);
            }
        }
        "value-name" => item(&mut n, "values", at)?["name"] = json!(value.trim()),
        "value-op" => {
            one_of(value, OPS, "op")?;
            let group: Vec<String> = n["group"].as_array().map(|a| a.iter().filter_map(|g| g.as_str().map(String::from)).collect()).unwrap_or_default();
            let first_number = cols0.iter().find(|c| numeric(c["type"].as_str()) && !group.iter().any(|g| Some(g.as_str()) == c["name"].as_str())).and_then(|c| c["name"].as_str()).map(String::from);
            let v = item(&mut n, "values", at)?;
            v["op"] = json!(value);
            // Every op but a count reads a column: give it one.
            if value != "count" && v["column"].is_null() {
                if let Some(c) = first_number.or_else(|| names(&cols0).into_iter().next()) {
                    v["column"] = json!(c);
                }
            }
        }
        "value-column" => set_or_clear(item(&mut n, "values", at)?, "column", value),
        "value-add" => {
            let group: Vec<String> = n["group"].as_array().map(|a| a.iter().filter_map(|g| g.as_str().map(String::from)).collect()).unwrap_or_default();
            let mut taken = group.clone();
            taken.extend(n["values"].as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
            let number = cols0.iter().filter_map(|c| c["name"].as_str().filter(|_| numeric(c["type"].as_str()))).find(|c| !group.iter().any(|g| g.eq_ignore_ascii_case(c)));
            let v = match number {
                Some(c) => json!({"name": fresh(&format!("sum_{c}"), &taken), "op": "sum", "column": c}),
                None => json!({"name": fresh("row_count", &taken), "op": "count"}),
            };
            push(&mut n, "values", v);
        }
        "value-remove" => remove_at(&mut n, "values", at)?,
        "field-rename" | "field-type" | "field-remove" => {
            if column.is_empty() {
                return Err("which column: \"column\"".into());
            }
            if what == "field-type" && !value.is_empty() {
                one_of(value, TYPES, "type")?;
            }
            if !n["columns"].is_array() {
                n["columns"] = json!([]);
            }
            let changes = n["columns"].as_array_mut().expect("an array");
            let k = match changes.iter().position(|c| c["column"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(column))) {
                Some(k) => k,
                None => {
                    changes.push(json!({"column": column}));
                    changes.len() - 1
                }
            };
            let c = &mut changes[k];
            match what {
                "field-rename" => set_or_clear(c, "rename", value.trim()),
                "field-type" => set_or_clear(c, "type", value),
                _ if arg["checked"].as_bool().unwrap_or(false) => c["remove"] = json!(true),
                _ => {
                    if let Some(m) = c.as_object_mut() {
                        m.remove("remove");
                    }
                }
            }
            // A change that changes nothing is not kept.
            if c.as_object().is_some_and(|m| m.len() == 1) {
                changes.remove(k);
            }
        }
        "out-label" => item(&mut n, "fields", at)?["label"] = json!(value.trim()),
        "out-role" => {
            one_of(value, &["dimension", "measure"], "role")?;
            let f = item(&mut n, "fields", at)?;
            let number = numeric(type_of(&cols0, f["column"].as_str().unwrap_or_default()).as_deref());
            f["role"] = json!(value);
            if value == "measure" {
                if f["agg"].is_null() {
                    f["agg"] = json!(if number { "sum" } else { "count" });
                }
            } else if let Some(m) = f.as_object_mut() {
                for of_measures in ["agg", "format", "better"] {
                    m.remove(of_measures);
                }
            }
        }
        // Left out when it is what a measure has anyway: the format of its type, higher is better.
        "out-format" | "out-better" => {
            let (key, usual) = if what == "out-format" { ("format", "") } else { ("better", "up") };
            one_of(value, if key == "format" { &["", "money", "int", "dec", "percent"] } else { &["up", "down"] }, key)?;
            let f = item(&mut n, "fields", at)?.as_object_mut().ok_or("not a field")?;
            if value == usual {
                f.remove(key);
            } else {
                f.insert(key.into(), json!(value));
            }
        }
        "out-agg" => {
            one_of(value, AGGS, "agg")?;
            item(&mut n, "fields", at)?["agg"] = json!(value);
        }
        "out-add" => {
            if value.is_empty() {
                return Ok(json!({"patch": [], "id": id}));
            }
            let c = cols0.iter().find(|c| c["name"].as_str() == Some(value)).ok_or_else(|| format!("{value} is not a column this step reads"))?;
            push(&mut n, "fields", field_for(c).ok_or("a column without a name")?);
        }
        "out-remove" => remove_at(&mut n, "fields", at)?,
        "out-readers" => {
            // Groups, separated by commas; each once, in the order written. None takes the list away.
            let mut readers: Vec<String> = Vec::new();
            for r in value.split(',').map(str::trim).filter(|r| !r.is_empty()) {
                if !readers.iter().any(|x| x == r) {
                    readers.push(r.to_string());
                }
            }
            let f = item(&mut n, "fields", at)?;
            match f.as_object_mut() {
                Some(m) if readers.is_empty() => {
                    m.remove("readers");
                }
                Some(m) => {
                    m.insert("readers".into(), json!(readers));
                }
                None => return Err("a field that is not an object".into()),
            }
        }
        "out-purpose" => {
            let f = item(&mut n, "fields", at)?;
            match f.as_object_mut() {
                Some(m) if value.trim().is_empty() => {
                    m.remove("purpose");
                }
                Some(m) => {
                    m.insert("purpose".into(), json!(value.trim()));
                }
                None => return Err("a field that is not an object".into()),
            }
        }
        other => return Err(format!("{other} is not a setting")),
    }
    if &n == before {
        return Ok(json!({"patch": [], "id": id}));
    }
    let mut patch = vec![json!({"op": "replace", "path": format!("/nodes/{i}"), "value": n})];
    patch.extend(parameters::declare(opened, i, &n));
    Ok(json!({"patch": patch, "id": id}))
}
