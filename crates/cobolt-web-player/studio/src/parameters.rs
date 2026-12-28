// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The insight's parameters** ([`cobolt_insight::parameters`]) in the Design step, under its filters: the values another
//! application gives the insight in its address. Each has a name, a type, one value or a list, and what it holds when the
//! address says nothing. A filter's section names the parameter that sets it ([`link`]), and a query's formula reads one as
//! `[param:name]` ([`declare`] keeps the query's own list with what its formulas read).
//!
//! Every change is a JSON Patch, of the insight's draft or of the query's file.

use cobolt_insight::fields::QueryField;
use cobolt_insight::filters::index_of;
use cobolt_insight::formula;
use cobolt_insight::model::insight::{FilterKind, InsightFilter};
use cobolt_insight::model::ColumnType;
use cobolt_insight::parameters::{add_patch, misfit, name_problem, to_query, FilterParameter, Given, Parameter};
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::{esc, icons};

/// The words of the parameters' editor in one language.
pub struct ParamTexts {
    pub code: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub add: &'static str,
    pub name: &'static str,
    pub ty: &'static str,
    /// In the order of [`TYPES`].
    pub types: [&'static str; 5],
    pub many: &'static str,
    /// What it holds when the address gives nothing; `one_line` for a list.
    pub start: &'static str,
    pub one_line: &'static str,
    pub example: &'static str,
    pub remove: &'static str,
    /// What was done; `{}` is the parameter.
    pub added: &'static str,
    pub removed: &'static str,
    /// In a filter's section: the parameter that sets it.
    pub from_address: &'static str,
    pub none: &'static str,
    pub new: &'static str,
    /// A change refused: `{q}` is the query and `{p}` the parameter.
    pub in_query: &'static str,
}

const TYPES: [ColumnType; 5] = [ColumnType::Text, ColumnType::Integer, ColumnType::Decimal, ColumnType::Date, ColumnType::Boolean];

impl ParamTexts {
    pub fn of(code: &str) -> &'static ParamTexts {
        LANGS.into_iter().find(|t| t.code == code).unwrap_or(&EN)
    }

    /// Every string, for the test that holds each language to having all of them.
    pub fn all_words(&self) -> Vec<&'static str> {
        let mut words = vec![
            self.title, self.hint, self.add, self.name, self.ty, self.many, self.start, self.one_line, self.example, self.remove, self.added, self.removed,
            self.from_address, self.none, self.new, self.in_query,
        ];
        words.extend(self.types);
        words
    }
}

/// What an address says to give `p`: its own default, else a value of its type.
fn example(p: &Parameter) -> String {
    let sample = match p.ty {
        ColumnType::Text => ["value", "other"],
        ColumnType::Integer => ["2026", "2027"],
        ColumnType::Decimal => ["10.5", "20"],
        ColumnType::Date => ["2026-01-31", "2026-02-28"],
        ColumnType::Boolean => ["true", "false"],
    };
    let mut values = p.default.clone();
    for s in sample.into_iter().take(if p.list { 2 } else { 1 }).skip(values.len()) {
        values.push(s.to_string());
    }
    format!("?{}", to_query(&Given::from([(p.name.clone(), values)])))
}

/// The parameters' part of the Design panel; `open` lists the sections that are, each `param:<name>`.
pub fn pane(d: &Doc, open: &[String], t: &ParamTexts) -> String {
    let off = if d.read_only.is_some() { " disabled" } else { "" };
    if d.insight.parameters.is_empty() && !off.is_empty() {
        return String::new();
    }
    let mut out = format!("<div class=\"fparams\"><h3>{}</h3><p class=\"fnone\">{}</p><div class=\"pr-insight-bar\">", esc(t.title), esc(t.hint));
    for p in &d.insight.parameters {
        let (name, at) = (esc(&p.name), esc(&format!("param:{}", p.name)));
        let set = |what: &str| format!("data-paramset=\"{what}\" data-param=\"{name}\" data-at=\"{at}:{what}\"{off}");
        let type_word = TYPES.iter().position(|ty| *ty == p.ty).map_or("", |i| t.types[i]);
        out.push_str(&format!(
            "<div class=\"pr-insight-filter\" data-parambox=\"{name}\"><details{}><summary data-at=\"{at}\"><b>{name}</b><span>{}{}</span></summary><div class=\"fed\">",
            if open.iter().any(|o| *o == format!("param:{}", p.name)) { " open" } else { "" },
            esc(type_word),
            if p.list { " […]" } else { "" }
        ));
        out.push_str(&format!("<label>{}<input type=\"text\" spellcheck=\"false\" {} value=\"{name}\"></label><label>{}<select {}>", esc(t.name), set("name"), esc(t.ty), set("type")));
        for (ty, word) in TYPES.iter().zip(t.types) {
            out.push_str(&format!("<option value=\"{}\"{}>{}</option>", ty.short(), if *ty == p.ty { " selected" } else { "" }, esc(word)));
        }
        out.push_str(&format!("</select></label><label class=\"fmany\"><input type=\"checkbox\" {}{}> {}</label>", set("list"), if p.list { " checked" } else { "" }, esc(t.many)));
        out.push_str(&if p.list {
            format!("<label>{} <small>{}</small><textarea rows=\"3\" spellcheck=\"false\" {}>{}</textarea></label>", esc(t.start), esc(t.one_line), set("default"), esc(&p.default.join("\n")))
        } else {
            let kind = if p.ty == ColumnType::Date { "date" } else { "text" };
            format!("<label>{}<input type=\"{kind}\" {} value=\"{}\"></label>", esc(t.start), set("default"), esc(p.default.first().map_or("", String::as_str)))
        });
        out.push_str(&format!("<label>{}<code>{}</code></label></div></details>", esc(t.example), esc(&example(p))));
        if off.is_empty() {
            let word = format!("{}: {}", t.remove, p.name);
            out.push_str(&format!("<button type=\"button\" data-paramremove=\"{name}\" title=\"{0}\" aria-label=\"{0}\">{1}</button>", esc(&word), icons::icon("trash")));
        }
        out.push_str("</div>");
    }
    out.push_str("</div>");
    if off.is_empty() {
        out.push_str(&format!("<div class=\"fadd\"><button type=\"button\" class=\"btn\" data-paramadd data-at=\"paramadd\">{}{}</button></div>", icons::icon("plus"), esc(t.add)));
    }
    out.push_str("</div>");
    out
}

/// The parts of filter `f` a parameter may set, each with the one that does: a list's value, or both ends.
fn parts(f: &InsightFilter) -> Vec<(&'static str, Option<&str>)> {
    let link = f.param.as_ref();
    let value = link.and_then(|l| l.value.as_deref());
    match f.kind {
        FilterKind::Values => vec![("value", value)],
        // One value is both ends.
        FilterKind::Range | FilterKind::Period => vec![("from", value.or(link.and_then(|l| l.from.as_deref()))), ("to", value.or(link.and_then(|l| l.to.as_deref())))],
    }
}

/// In the section of filter `f`: the parameters that set it, in place of what it starts with. `ends` are the words of a
/// range's two ends.
pub fn link(d: &Doc, f: &InsightFilter, ends: (&str, &str), off: &str, t: &ParamTexts) -> String {
    if !off.is_empty() && f.param.is_none() {
        return String::new();
    }
    let id = esc(&f.id);
    let mut out = format!("<fieldset class=\"flink\"><legend>{}</legend><div{}>", esc(t.from_address), if f.kind == FilterKind::Values { "" } else { " class=\"fends\"" });
    for (part, now) in parts(f) {
        let word = match part {
            "from" => ends.0,
            "to" => ends.1,
            _ => "",
        };
        out.push_str(&format!("<label>{}<select data-paramlink=\"{part}\" data-filter=\"{id}\" data-at=\"{id}:param-{part}\" aria-label=\"{}\"{off}><option value=\"\">{}</option>", esc(word), esc(t.from_address), esc(t.none)));
        for p in d.insight.parameters.iter().filter(|p| Some(p.name.as_str()) == now || misfit(f.kind, p).is_none()) {
            out.push_str(&format!("<option value=\"{0}\"{1}>{0}</option>", esc(&p.name), if Some(p.name.as_str()) == now { " selected" } else { "" }));
        }
        out.push_str(&format!("<option value=\"+\">{}</option></select></label>", esc(t.new)));
    }
    out.push_str("</div></fieldset>");
    out
}

/// A name for a new parameter: `wanted` when it is one and free, else with a number after it.
fn fresh(wanted: &str, list: &[Parameter]) -> String {
    let base: String = wanted.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let base = if name_problem(&base, &[]).is_none() { base } else { "parameter".to_string() };
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}_{n}"))).find(|n| name_problem(n, list).is_none()).expect("a free name")
}

/// A new parameter: `{"patch", "param", "message"}`.
pub fn add(d: &Doc, t: &ParamTexts) -> Value {
    let p = Parameter { name: fresh("parameter", &d.insight.parameters), label: String::new(), ty: ColumnType::Text, list: false, default: Vec::new() };
    json!({ "patch": add_patch(&d.insight, &p), "param": p.name, "message": t.added.replacen("{}", &p.name, 1) })
}

/// Changing parameter `name`: `what` is `name`, `type`, `list` (`true` or not), `default` (one value a line) or `remove`. The
/// filters it sets, and the texts that name it, follow its name.
pub fn set(d: &Doc, name: &str, what: &str, value: &str, t: &ParamTexts) -> Result<Value, String> {
    let list = &d.insight.parameters;
    let i = list.iter().position(|p| p.name == name).ok_or_else(|| format!("The insight has no parameter {name}."))?;
    let mut p = list[i].clone();
    let value = value.trim();
    match what {
        "name" => p.name = value.to_ascii_lowercase(),
        "type" => {
            p.ty = TYPES.into_iter().find(|ty| ty.short() == value).ok_or_else(|| format!("{value} is not a type."))?;
        }
        "list" => p.list = value == "true",
        "default" => p.default = p.read(&value.lines().map(str::to_string).collect::<Vec<_>>())?,
        "remove" => {}
        other => return Err(format!("A parameter has no {other}.")),
    }
    if what != "remove" && p == list[i] {
        return Ok(json!({ "patch": [], "param": name }));
    }
    // A query's file has its own list, which other insights read too.
    if what != "default" {
        if let Some(c) = d.queries.iter().find(|c| c.flow.parameters.iter().any(|x| x.name == name)) {
            let q = if c.flow.label.trim().is_empty() { &c.flow.name } else { &c.flow.label };
            return Err(t.in_query.replacen("{q}", q, 1).replacen("{p}", name, 1));
        }
    }
    // What it holds stays when it is still one of its values.
    if matches!(what, "type" | "list") {
        p.default = p.read(&p.default).or_else(|_| p.read(&p.default[..p.default.len().min(1)])).unwrap_or_default();
    }
    let mut patch = Vec::new();
    if what == "remove" {
        patch.push(json!({ "op": "remove", "path": format!("/parameters/{i}") }));
    } else {
        let others: Vec<Parameter> = list.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, p)| p.clone()).collect();
        if let Some(why) = name_problem(&p.name, &others) {
            return Err(why);
        }
        patch.push(json!({ "op": "replace", "path": format!("/parameters/{i}"), "value": p }));
    }
    for (k, f) in d.insight.filters.iter().enumerate() {
        let Some(old) = &f.param else { continue };
        let mut new = old.clone();
        for part in [&mut new.value, &mut new.from, &mut new.to] {
            if part.as_deref() == Some(name) {
                *part = (what != "remove" && misfit(f.kind, &p).is_none()).then(|| p.name.clone());
            }
        }
        if new != *old {
            patch.push(link_op(k, new));
        }
    }
    if what == "name" {
        for (k, page) in d.insight.pages.iter().enumerate() {
            let paper = page.paper.as_ref().map(|p| json!(p).to_string()).unwrap_or_default();
            if let (true, Ok(paper)) = (paper.contains(&format!("{{param:{name}}}")), serde_json::from_str::<Value>(&paper.replace(&format!("{{param:{name}}}"), &format!("{{param:{}}}", p.name)))) {
                patch.push(json!({ "op": "replace", "path": format!("/pages/{k}/paper"), "value": paper }));
            }
            for (n, v) in page.visuals.iter().enumerate() {
                if let Some(text) = v.text.as_deref().filter(|_| cobolt_insight::narrative::parameters_of(v).iter().any(|x| x == name)) {
                    patch.push(json!({ "op": "replace", "path": format!("/pages/{k}/visuals/{n}/text"), "value": text.replace(&format!("[param:{name}]"), &format!("[param:{}]", p.name)) }));
                }
            }
        }
    }
    let message = if what == "remove" { t.removed.replacen("{}", name, 1) } else { String::new() };
    Ok(json!({ "patch": patch, "param": if what == "remove" { "" } else { p.name.as_str() }, "message": message }))
}

fn link_op(filter: usize, link: FilterParameter) -> Value {
    let path = format!("/filters/{filter}/param");
    if link == FilterParameter::default() {
        json!({ "op": "remove", "path": path })
    } else {
        json!({ "op": "add", "path": path, "value": link })
    }
}

/// Filter `id` set by parameter `value` in `part` (`value`, `from` or `to`); empty for none, `+` for a new one named after the
/// filter's field and of its type.
pub fn set_link(d: &Doc, all: &[QueryField], id: &str, part: &str, value: &str, t: &ParamTexts) -> Result<Value, String> {
    let i = index_of(&d.insight, id)?;
    let f = &d.insight.filters[i];
    let (mut patch, mut message, mut name) = (Vec::new(), String::new(), value.to_string());
    if value == "+" {
        let ty = all.iter().find(|q| q.name == f.field).map_or(ColumnType::Text, |q| q.ty);
        let wanted = if part == "value" { f.field.clone() } else { format!("{}_{part}", f.field) };
        let p = Parameter { name: fresh(&wanted, &d.insight.parameters), label: String::new(), ty, list: f.kind == FilterKind::Values, default: Vec::new() };
        patch.extend(add_patch(&d.insight, &p).as_array().cloned().unwrap_or_default());
        message = t.added.replacen("{}", &p.name, 1);
        name = p.name;
    }
    let mut link = FilterParameter::default();
    for (which, now) in parts(f) {
        let to = if which == part { Some(name.as_str()).filter(|n| !n.is_empty()) } else { now }.map(str::to_string);
        match which {
            "from" => link.from = to,
            "to" => link.to = to,
            _ => link.value = to,
        }
    }
    // Removing what is not there is not a patch.
    if link != f.param.clone().unwrap_or_default() {
        patch.push(link_op(i, link));
    }
    Ok(json!({ "patch": patch, "filter": id, "message": message }))
}

/// The parameters a formula of the query of `opened` (api/flow's answer) may read: the insight's, then the query's others.
pub fn known(opened: &Value) -> Vec<Parameter> {
    let list = |v: &Value| serde_json::from_value::<Vec<Parameter>>(v.clone()).unwrap_or_default();
    let mut all = list(&opened["insightParameters"]);
    for p in list(&opened["flow"]["parameters"]) {
        if !all.iter().any(|x| x.name == p.name) {
            all.push(p);
        }
    }
    all
}

fn used(node: &Value) -> Vec<String> {
    let columns = node["columns"].as_array().map(Vec::as_slice).unwrap_or_default();
    std::iter::once(&node["formula"]).chain(columns.iter().map(|c| &c["formula"])).filter_map(|f| formula::parse(f.as_str()?).ok()).flat_map(|e| formula::parameters_used(&e)).collect()
}

/// What else changes in the query of `opened` as its step `i` becomes `node`: its list of parameters, which gains each one
/// the step's formulas now read, as the insight has it, and loses the ones they read before and no formula does now.
pub fn declare(opened: &Value, i: usize, node: &Value) -> Option<Value> {
    let flow = &opened["flow"];
    let nodes = flow["nodes"].as_array()?;
    let had: Vec<Parameter> = serde_json::from_value(flow["parameters"].clone()).unwrap_or_default();
    let (before, now) = (used(&nodes[i]), used(node));
    let elsewhere: Vec<String> = nodes.iter().enumerate().filter(|(k, _)| *k != i).flat_map(|(_, n)| used(n)).collect();
    let mut list: Vec<Parameter> = had.iter().filter(|p| now.contains(&p.name) || elsewhere.contains(&p.name) || !before.contains(&p.name)).cloned().collect();
    for p in known(opened).into_iter().filter(|p| now.contains(&p.name)) {
        match list.iter_mut().find(|x| x.name == p.name) {
            Some(x) => *x = p,
            None => list.push(p),
        }
    }
    if list == had {
        None
    } else if list.is_empty() {
        Some(json!({ "op": "remove", "path": "/parameters" }))
    } else {
        Some(json!({ "op": "add", "path": "/parameters", "value": list }))
    }
}

pub const LANGS: [&ParamTexts; 6] = [&EN, &ES, &PT, &JA, &ZH, &FR];

static EN: ParamTexts = ParamTexts {
    code: "en",
    title: "Parameters",
    hint: "Values another application gives the insight in its address. Link one to a filter, or read it in a query's formulas as [param:name].",
    add: "Add parameter",
    name: "Name in the address",
    ty: "Type",
    types: ["Text", "Whole number", "Number", "Date", "Yes or no"],
    many: "Takes a list",
    start: "When the address gives none",
    one_line: "One value a line.",
    example: "In the address",
    remove: "Remove parameter",
    added: "Parameter {} added.",
    removed: "Parameter {} removed.",
    from_address: "Set by a parameter",
    none: "None",
    new: "New parameter…",
    in_query: "The query {q} reads the parameter {p}. Take it out of the query's formulas first.",
};

static ES: ParamTexts = ParamTexts {
    code: "es",
    title: "Parámetros",
    hint: "Valores que otra aplicación da al insight en su dirección. Vincule uno a un filtro, o léalo en las fórmulas de una consulta como [param:nombre].",
    add: "Agregar parámetro",
    name: "Nombre en la dirección",
    ty: "Tipo",
    types: ["Texto", "Número entero", "Número", "Fecha", "Sí o no"],
    many: "Acepta una lista",
    start: "Cuando la dirección no da ninguno",
    one_line: "Un valor por línea.",
    example: "En la dirección",
    remove: "Quitar parámetro",
    added: "Se agregó el parámetro {}.",
    removed: "Se quitó el parámetro {}.",
    from_address: "Lo fija un parámetro",
    none: "Ninguno",
    new: "Parámetro nuevo…",
    in_query: "La consulta {q} lee el parámetro {p}. Quítelo primero de las fórmulas de la consulta.",
};

static PT: ParamTexts = ParamTexts {
    code: "pt",
    title: "Parâmetros",
    hint: "Valores que outro aplicativo passa ao insight no endereço. Ligue um a um filtro, ou leia-o nas fórmulas de uma consulta como [param:nome].",
    add: "Adicionar parâmetro",
    name: "Nome no endereço",
    ty: "Tipo",
    types: ["Texto", "Número inteiro", "Número", "Data", "Sim ou não"],
    many: "Aceita uma lista",
    start: "Quando o endereço não traz nenhum",
    one_line: "Um valor por linha.",
    example: "No endereço",
    remove: "Remover parâmetro",
    added: "Parâmetro {} adicionado.",
    removed: "Parâmetro {} removido.",
    from_address: "Definido por um parâmetro",
    none: "Nenhum",
    new: "Novo parâmetro…",
    in_query: "A consulta {q} lê o parâmetro {p}. Tire-o primeiro das fórmulas da consulta.",
};

static JA: ParamTexts = ParamTexts {
    code: "ja",
    title: "パラメーター",
    hint: "ほかのアプリケーションがインサイトのアドレスで渡す値です。フィルターに結び付けるか、クエリの数式で [param:名前] として読み取ります。",
    add: "パラメーターを追加",
    name: "アドレスでの名前",
    ty: "型",
    types: ["テキスト", "整数", "数値", "日付", "はい／いいえ"],
    many: "複数の値を受け取る",
    start: "アドレスに値がないとき",
    one_line: "1 行に 1 つの値。",
    example: "アドレスでの書き方",
    remove: "パラメーターを削除",
    added: "パラメーター {} を追加しました。",
    removed: "パラメーター {} を削除しました。",
    from_address: "パラメーターで設定",
    none: "なし",
    new: "新しいパラメーター…",
    in_query: "クエリ {q} がパラメーター {p} を読み取っています。先にクエリの数式から外してください。",
};

static ZH: ParamTexts = ParamTexts {
    code: "zh",
    title: "参数",
    hint: "其他应用程序在洞察的地址中传入的值。可将其关联到筛选器，或在查询的公式中以 [param:名称] 读取。",
    add: "添加参数",
    name: "地址中的名称",
    ty: "类型",
    types: ["文本", "整数", "数字", "日期", "是或否"],
    many: "接受列表",
    start: "地址未提供时",
    one_line: "每行一个值。",
    example: "在地址中",
    remove: "删除参数",
    added: "已添加参数 {}。",
    removed: "已删除参数 {}。",
    from_address: "由参数设置",
    none: "无",
    new: "新建参数…",
    in_query: "查询 {q} 读取了参数 {p}。请先从查询的公式中去掉它。",
};

static FR: ParamTexts = ParamTexts {
    code: "fr",
    title: "Paramètres",
    hint: "Des valeurs qu'une autre application donne à l'insight dans son adresse. Liez-en un à un filtre, ou lisez-le dans les formules d'une requête avec [param:nom].",
    add: "Ajouter un paramètre",
    name: "Nom dans l'adresse",
    ty: "Type de valeur",
    types: ["Texte", "Nombre entier", "Nombre", "Date (jour)", "Oui ou non"],
    many: "Accepte une liste",
    start: "Quand l'adresse n'en donne pas",
    one_line: "Une valeur par ligne.",
    example: "Dans l'adresse",
    remove: "Retirer le paramètre",
    added: "Paramètre {} ajouté.",
    removed: "Paramètre {} retiré.",
    from_address: "Fixé par un paramètre",
    none: "Aucun",
    new: "Nouveau paramètre…",
    in_query: "La requête {q} lit le paramètre {p}. Retirez-le d'abord des formules de la requête.",
};
