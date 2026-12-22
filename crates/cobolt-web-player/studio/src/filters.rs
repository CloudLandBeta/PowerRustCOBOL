// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The insight's filters** (spec 124 T7, R10, R11), in the Queries step: under the queries it uses, the fields its
//! readers may narrow the page by. *Add filter* offers the fields of the queries used; each filter has the name readers
//! see, its kind (a list of values, a range, a period) and what the page starts with.
//!
//! Every change is a JSON Patch of the insight's draft, made by `cobolt_insight::filters`, which the agent tool
//! `insight_add_filter` uses too, so both say the same of a field that cannot have a filter.

use cobolt_insight::fields::QueryField;
use cobolt_insight::filters::{add_patch, free, index_of, make, New};
use cobolt_insight::model::insight::{FilterDefault, FilterKind, InsightFilter};
use cobolt_insight::validate::default_problem;
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::esc;

/// The words of the filters' editor, and of the filter bar on the canvas, in one language.
pub struct FilterTexts {
    pub code: &'static str,
    pub filters: &'static str,
    pub hint: &'static str,
    pub add: &'static str,
    pub no_query: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub values: &'static str,
    pub range: &'static str,
    pub period: &'static str,
    pub starts: &'static str,
    pub one_per_line: &'static str,
    pub remove: &'static str,
    pub all: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    /// `{}` is the filter's label.
    pub clear: &'static str,
    pub asking: &'static str,
    pub no_values: &'static str,
    pub more: &'static str,
    pub nowhere: &'static str,
}

impl FilterTexts {
    pub fn of(code: &str) -> &'static FilterTexts {
        LANGS.into_iter().find(|t| t.code == code).unwrap_or(&EN)
    }

    /// Every string, for the test that holds each language to having all of them.
    pub fn all_words(&self) -> [&'static str; 20] {
        [
            self.filters, self.hint, self.add, self.no_query, self.label, self.kind, self.values, self.range, self.period, self.starts,
            self.one_per_line, self.remove, self.all, self.from, self.to, self.clear, self.asking, self.no_values, self.more, self.nowhere,
        ]
    }

    /// The bar's words, as the insight part reads them.
    pub fn bar(&self) -> Value {
        json!({ "all": self.all, "from": self.from, "to": self.to, "clear": self.clear, "asking": self.asking,
            "noValues": self.no_values, "more": self.more, "nowhere": self.nowhere })
    }

    fn of_kind(&self, k: FilterKind) -> &'static str {
        match k {
            FilterKind::Values => self.values,
            FilterKind::Range => self.range,
            FilterKind::Period => self.period,
        }
    }
}

/// The fields of the queries that check, in the insight's order.
fn fields(d: &Doc) -> Vec<QueryField> {
    let Ok(catalog) = d.catalog() else { return Vec::new() };
    d.insight.queries.iter().filter_map(|q| d.fields(q, &catalog).ok()).flatten().collect()
}

/// The editor. `open` is the filter whose settings show.
pub fn pane(d: &Doc, open: Option<&str>, t: &FilterTexts) -> String {
    let off = if d.read_only.is_some() { " disabled" } else { "" };
    let all = fields(d);
    let mut out = format!("<section class=\"ffilters\" aria-label=\"{0}\"><h3>{0}</h3><p class=\"fnote\">{1}</p>", esc(t.filters), esc(t.hint));
    for f in &d.insight.filters {
        let id = esc(&f.id);
        let input = |what: &str, ty: &str, word: &str, value: &str| {
            format!("<label>{}<input class=\"fname\" type=\"{ty}\" data-filterset=\"{what}\" data-filter=\"{id}\" value=\"{}\"{off}></label>", esc(word), esc(value))
        };
        out.push_str(&format!(
            "<details class=\"ffilter\" data-filterbox=\"{id}\"{}><summary><b>{}</b> <small>{}</small></summary>",
            if open == Some(f.id.as_str()) { " open" } else { "" },
            esc(&f.label),
            esc(t.of_kind(f.kind))
        ));
        out.push_str(&input("label", "text", t.label, &f.label));
        // The kinds the field can have, in every query that has it; the one it has stays in the list.
        out.push_str(&format!("<label>{}<select class=\"fsource\" data-filterset=\"kind\" data-filter=\"{id}\"{off}>", esc(t.kind)));
        for k in FilterKind::ALL {
            if k == f.kind || all.iter().filter(|q| q.name == f.field).all(|q| k.fits(q.ty)) {
                out.push_str(&format!("<option value=\"{}\"{}>{}</option>", k.name(), if k == f.kind { " selected" } else { "" }, esc(t.of_kind(k))));
            }
        }
        out.push_str("</select></label>");
        let start = f.default.clone().unwrap_or_default();
        out.push_str(&format!("<fieldset><legend>{}</legend>", esc(t.starts)));
        if f.kind == FilterKind::Values {
            out.push_str(&format!(
                "<textarea class=\"fname\" rows=\"3\" data-filterset=\"values\" data-filter=\"{id}\" placeholder=\"{}\" aria-label=\"{}\" title=\"{}\"{off}>{}</textarea>",
                esc(t.all),
                esc(t.starts),
                esc(t.one_per_line),
                esc(&start.values.join("\n"))
            ));
            out.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.one_per_line)));
        } else {
            let ty = if f.kind == FilterKind::Period { "date" } else { "text" };
            out.push_str(&input("from", ty, t.from, start.from.as_deref().unwrap_or_default()));
            out.push_str(&input("to", ty, t.to, start.to.as_deref().unwrap_or_default()));
        }
        out.push_str(&format!("</fieldset><button type=\"button\" class=\"btn\" data-filterremove=\"{id}\"{off}>{}</button></details>", esc(t.remove)));
    }
    let offered = free(&d.insight, &all);
    if all.is_empty() {
        out.push_str(&format!("<p class=\"fnote\">{}</p>", esc(t.no_query)));
    } else if !offered.is_empty() {
        out.push_str(&format!("<select class=\"fsource\" data-filteradd aria-label=\"{0}\"{off}><option value=\"\">{0}</option>", esc(t.add)));
        for q in offered {
            out.push_str(&format!("<option value=\"{}\">{}</option>", esc(&q.name), esc(&q.label)));
        }
        out.push_str("</select>");
    }
    out.push_str("</section>");
    out
}

/// Adding a filter on `field`: `{"patch", "filter"}`, the new filter's id.
pub fn add(d: &Doc, field: &str) -> Result<Value, String> {
    let f = make(&d.insight, &fields(d), New { field, ..New::default() })?;
    Ok(json!({ "patch": add_patch(&d.insight, &f), "filter": f.id }))
}

/// Changing filter `id`: `what` is `label`, `kind`, `values` (one a line), `from` or `to`.
pub fn set(d: &Doc, id: &str, what: &str, value: &str) -> Result<Value, String> {
    let i = index_of(&d.insight, id)?;
    let mut f: InsightFilter = d.insight.filters[i].clone();
    let value = value.trim();
    let mut start = f.default.take().unwrap_or_default();
    let end = (!value.is_empty()).then(|| value.to_string());
    match what {
        // A filter always has a name: without one, its field's.
        "label" if value.is_empty() => f.label = fields(d).iter().find(|q| q.name == f.field).map(|q| q.label.clone()).unwrap_or_else(|| f.field.clone()),
        "label" => f.label = value.to_string(),
        "kind" => {
            let k = FilterKind::from_name(value).ok_or_else(|| format!("{value} is not a kind of filter."))?;
            if k != f.kind {
                f.kind = k;
                start = FilterDefault::default(); // what one kind starts with says nothing to another
            }
        }
        "values" => start.values = value.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
        "from" => start.from = end,
        "to" => start.to = end,
        other => return Err(format!("A filter has no {other}.")),
    }
    f.default = (start != FilterDefault::default()).then_some(start);
    if let Some(problem) = f.default.as_ref().and_then(|s| default_problem(f.kind, s)) {
        return Err(problem);
    }
    let patch = if f == d.insight.filters[i] { json!([]) } else { json!([{ "op": "replace", "path": format!("/filters/{i}"), "value": f }]) };
    Ok(json!({ "patch": patch, "filter": id }))
}

pub fn remove(d: &Doc, id: &str) -> Result<Value, String> {
    Ok(json!({ "patch": [{ "op": "remove", "path": format!("/filters/{}", index_of(&d.insight, id)?) }], "filter": "" }))
}

pub const LANGS: [&FilterTexts; 6] = [&EN, &ES, &PT, &JA, &ZH, &FR];

static EN: FilterTexts = FilterTexts {
    code: "en",
    filters: "Filters",
    hint: "What readers may narrow the page by. A filter reaches every visual whose query has its field.",
    add: "Add filter…",
    no_query: "Use a query first: filters are on its fields.",
    label: "Name",
    kind: "Readers choose",
    values: "From a list",
    range: "A range",
    period: "A period",
    starts: "Starts with",
    one_per_line: "One value per line. Empty: every row.",
    remove: "Remove filter",
    all: "All",
    from: "From",
    to: "To",
    clear: "Clear {}",
    asking: "Reading the values…",
    no_values: "No values.",
    more: "The list is longer than what is shown.",
    nowhere: "No visual on this page has this field.",
};

static ES: FilterTexts = FilterTexts {
    code: "es",
    filters: "Filtros",
    hint: "Por lo que los lectores pueden filtrar la página. Un filtro llega a cada visual cuya consulta tiene su campo.",
    add: "Agregar filtro…",
    no_query: "Use primero una consulta: los filtros son sobre sus campos.",
    label: "Nombre",
    kind: "El lector elige",
    values: "De una lista",
    range: "Un rango",
    period: "Un período",
    starts: "Empieza con",
    one_per_line: "Un valor por línea. Vacío: todas las filas.",
    remove: "Quitar filtro",
    all: "Todos",
    from: "Desde",
    to: "Hasta",
    clear: "Borrar {}",
    asking: "Leyendo los valores…",
    no_values: "No hay valores.",
    more: "La lista es más larga de lo que se muestra.",
    nowhere: "Ningún visual de esta página tiene este campo.",
};

static PT: FilterTexts = FilterTexts {
    code: "pt",
    filters: "Filtros",
    hint: "Por onde o leitor pode filtrar a página. Um filtro vale para todo visual cuja consulta tem o campo dele.",
    add: "Adicionar filtro…",
    no_query: "Use primeiro uma consulta: os filtros são sobre os campos dela.",
    label: "Nome",
    kind: "O leitor escolhe",
    values: "De uma lista",
    range: "Um intervalo",
    period: "Um período",
    starts: "Começa com",
    one_per_line: "Um valor por linha. Vazio: todas as linhas.",
    remove: "Remover filtro",
    all: "Todos",
    from: "De",
    to: "Até",
    clear: "Limpar {}",
    asking: "Lendo os valores…",
    no_values: "Nenhum valor.",
    more: "A lista é maior do que o que aparece aqui.",
    nowhere: "Nenhum visual desta página tem este campo.",
};

static JA: FilterTexts = FilterTexts {
    code: "ja",
    filters: "フィルター",
    hint: "閲覧者がページを絞り込む項目です。フィルターは、そのフィールドを持つクエリのすべてのビジュアルに効きます。",
    add: "フィルターを追加…",
    no_query: "先にクエリを使用してください。フィルターはそのフィールドに設定します。",
    label: "名前",
    kind: "閲覧者の選び方",
    values: "一覧から",
    range: "範囲",
    period: "期間",
    starts: "初期値",
    one_per_line: "1 行に 1 つの値。空ならすべての行。",
    remove: "フィルターを削除",
    all: "すべて",
    from: "開始",
    to: "終了",
    clear: "{} をクリア",
    asking: "値を読み込み中…",
    no_values: "値がありません。",
    more: "一覧は表示分より長くなっています。",
    nowhere: "このページのビジュアルにこのフィールドはありません。",
};

static ZH: FilterTexts = FilterTexts {
    code: "zh",
    filters: "筛选器",
    hint: "读者可以用来缩小页面范围的字段。筛选器作用于查询中含有该字段的每个视觉对象。",
    add: "添加筛选器…",
    no_query: "请先使用一个查询：筛选器基于它的字段。",
    label: "名称",
    kind: "读者选择",
    values: "从列表中",
    range: "一个范围",
    period: "一段时间",
    starts: "初始值",
    one_per_line: "每行一个值。留空则为所有行。",
    remove: "移除筛选器",
    all: "全部",
    from: "从",
    to: "到",
    clear: "清除 {}",
    asking: "正在读取值…",
    no_values: "没有值。",
    more: "列表比显示的更长。",
    nowhere: "此页面上没有视觉对象含有该字段。",
};

static FR: FilterTexts = FilterTexts {
    code: "fr",
    filters: "Filtres",
    hint: "Ce par quoi les lecteurs peuvent filtrer la page. Un filtre atteint chaque visuel dont la requête a son champ.",
    add: "Ajouter un filtre…",
    no_query: "Utilisez d’abord une requête : les filtres portent sur ses champs.",
    label: "Nom",
    kind: "Le lecteur choisit",
    values: "Dans une liste",
    range: "Un intervalle",
    period: "Une période",
    starts: "Commence avec",
    one_per_line: "Une valeur par ligne. Vide : toutes les lignes.",
    remove: "Retirer le filtre",
    all: "Tous",
    from: "De",
    to: "À",
    clear: "Effacer {}",
    asking: "Lecture des valeurs…",
    no_values: "Aucune valeur.",
    more: "La liste est plus longue que ce qui est affiché.",
    nowhere: "Aucun visuel de cette page n’a ce champ.",
};
