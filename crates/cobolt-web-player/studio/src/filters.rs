// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The insight's filters** (spec 124 T7, R10, R11), in the Design step: a panel at the canvas's left, where readers have
//! theirs, holds one section for each field they may narrow the page by. A filter is added from the panel's list, from the
//! funnel beside a field in the Data card, or by dragging the field to the panel. Its section has the name readers see,
//! its kind (a list of values, a range, a period), what the page starts with, set with the reader's own controls, its
//! place in the list and the button that removes it. The panel's foot says where readers get the filters
//! ([`FiltersAt`]).
//!
//! Every change is a JSON Patch of the insight's draft, made by `cobolt_insight::filters`, which the agent tool
//! `insight_add_filter` uses too, so both say the same of a field that cannot have a filter.

use cobolt_insight::fields::QueryField;
use cobolt_insight::filters::{add_patch, free, index_of, make, move_patch, place_patch, New};
use cobolt_insight::model::insight::{FilterDefault, FilterKind, FiltersAt, InsightFilter, Span};
use cobolt_insight::validate::default_problem;
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::parameters::{self, ParamTexts};
use crate::{esc, icons};

/// The words of the filters' editor, and of the readers' filters on the canvas, in one language.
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
    /// Under what a filter starts with.
    pub every_row: &'static str,
    /// The box that adds a value the Backend did not list.
    pub add_value: &'static str,
    /// The panel with no filter in it, and when every field has one.
    pub empty: &'static str,
    pub all_have: &'static str,
    pub up: &'static str,
    pub down: &'static str,
    /// Where readers get the filters.
    pub place: &'static str,
    pub at_panel: &'static str,
    pub at_folded: &'static str,
    pub at_bar: &'static str,
    /// The funnel beside a field, without a filter and with one; `{}` is the field.
    pub filter_on: &'static str,
    pub has_filter: &'static str,
    /// What was done; `{}` is the filter.
    pub added: &'static str,
    pub removed: &'static str,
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
    pub fold: &'static str,
    pub unfold: &'static str,
    pub clear_all: &'static str,
    /// `{}` is how many.
    pub chosen: &'static str,
    pub find: &'static str,
    pub none_like: &'static str,
    /// The button that keeps one value of a list, and what it is for a value `{}`.
    pub only: &'static str,
    pub only_this: &'static str,
    /// What a period starts with: one the calendar gives, in the order of [`Span::ALL`], or the days written below.
    pub during: [&'static str; 11],
    pub dates: &'static str,
    /// What a reader's filter keeps when its days are no period of the list.
    pub other_dates: &'static str,
}

impl FilterTexts {
    pub fn of(code: &str) -> &'static FilterTexts {
        LANGS.into_iter().find(|t| t.code == code).unwrap_or(&EN)
    }

    /// Every string, for the test that holds each language to having all of them.
    pub fn all_words(&self) -> Vec<&'static str> {
        let mut words = vec![
            self.filters, self.hint, self.add, self.no_query, self.label, self.kind, self.values, self.range, self.period, self.starts,
            self.every_row, self.add_value, self.empty, self.all_have, self.up, self.down, self.place, self.at_panel, self.at_folded, self.at_bar,
            self.filter_on, self.has_filter, self.added, self.removed, self.remove, self.all, self.from, self.to, self.clear, self.asking,
            self.no_values, self.more, self.nowhere, self.fold, self.unfold, self.clear_all, self.chosen, self.find, self.none_like,
            self.only, self.only_this, self.dates, self.other_dates,
        ];
        words.extend(self.during);
        words
    }

    pub fn of_span(&self, s: Span) -> &'static str {
        self.during[s as usize]
    }

    /// The words of the readers' filters, as the insight part reads them.
    pub fn bar(&self) -> Value {
        json!({ "all": self.all, "from": self.from, "to": self.to, "clear": self.clear, "asking": self.asking,
            "noValues": self.no_values, "more": self.more, "nowhere": self.nowhere, "title": self.filters, "fold": self.fold,
            "unfold": self.unfold, "clearAll": self.clear_all, "chosen": self.chosen, "find": self.find, "noneLike": self.none_like, "only": self.only, "onlyThis": self.only_this,
            "dates": self.other_dates, "during": Span::ALL.map(|s| (s.name(), self.of_span(s))).into_iter().collect::<std::collections::BTreeMap<_, _>>() })
    }

    fn of_place(&self, at: FiltersAt) -> &'static str {
        match at {
            FiltersAt::Panel => self.at_panel,
            FiltersAt::Folded => self.at_folded,
            FiltersAt::Bar => self.at_bar,
        }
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
pub fn fields(d: &Doc) -> Vec<QueryField> {
    let Ok(catalog) = d.catalog() else { return Vec::new() };
    d.insight.queries.iter().filter_map(|q| d.fields(q, &catalog).ok()).flatten().collect()
}

/// What the panel is drawn for: the filters whose sections are open, whether the list of fields to add is, and what the
/// Backend offered for each list, by filter id (the part's `offered`).
#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Shown {
    pub open: Vec<String>,
    pub adding: bool,
    pub offers: std::collections::BTreeMap<String, Offer>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Offer {
    pub values: Vec<String>,
    pub cut: bool,
    pub problem: Option<String>,
}

/// What filter `f` starts with, in a few words.
fn says(f: &InsightFilter, t: &FilterTexts) -> String {
    let d = f.default.clone().unwrap_or_default();
    if let Some(s) = d.during {
        return t.of_span(s).to_string();
    }
    match (d.from, d.to) {
        (Some(a), Some(b)) => format!("{a} – {b}"),
        (Some(a), None) => format!("≥ {a}"),
        (None, Some(b)) => format!("≤ {b}"),
        _ if d.values.is_empty() => t.all.to_string(),
        _ if d.values.len() > 2 => t.chosen.replacen("{}", &d.values.len().to_string(), 1),
        _ => d.values.join(", "),
    }
}

/// The panel's markup: its head, a section for each filter, the list of fields to add, its foot, and the strip it folds
/// to. `[data-at]` names a control in the next markup too, to give the keyboard back to it.
pub fn pane(d: &Doc, shown: &Shown, t: &FilterTexts) -> String {
    let off = if d.read_only.is_some() { " disabled" } else { "" };
    let all = fields(d);
    let fold = |what: &str, word: &str, icon: &str| format!("<button type=\"button\" data-{what} data-at=\"{what}\" title=\"{0}\" aria-label=\"{0}\">{1}</button>", esc(word), icons::icon(icon));
    let mut out = format!(
        "<div class=\"pr-insight-side-open\"><div class=\"pr-insight-side-head\"><h2>{}</h2>{}</div><div class=\"pr-insight-side-list\">",
        esc(t.filters),
        fold("ffold", t.fold, "fold")
    );
    if d.insight.filters.is_empty() {
        out.push_str(&format!("<p class=\"fnone\">{}</p>", esc(if all.is_empty() { t.no_query } else { t.empty })));
    }
    out.push_str("<div class=\"pr-insight-bar\">");
    let last = d.insight.filters.len().saturating_sub(1);
    for (i, f) in d.insight.filters.iter().enumerate() {
        section(&mut out, d, f, &all, shown, (i == 0, i == last), off, t);
    }
    out.push_str("</div>");
    // The fields that have no filter yet, each with its type, as the Data card shows it.
    let offered = free(&d.insight, &all);
    if off.is_empty() && !all.is_empty() {
        if offered.is_empty() {
            out.push_str(&format!("<p class=\"fnone\">{}</p>", esc(t.all_have)));
        } else {
            out.push_str(&format!("<details class=\"fadd\"{}><summary class=\"btn\" data-at=\"add\">{}{}</summary><div>", if shown.adding { " open" } else { "" }, icons::icon("plus"), esc(t.add)));
            for q in offered {
                out.push_str(&format!(
                    "<button type=\"button\" data-filteradd=\"{}\"><span>{}</span><code>{}</code></button>",
                    esc(&q.name),
                    esc(&q.label),
                    esc(&crate::queries::type_of(d, q))
                ));
            }
            out.push_str("</div></details>");
        }
    }
    out.push_str(&parameters::pane(d, &shown.open, ParamTexts::of(t.code)));
    out.push_str("</div>");
    if !d.insight.filters.is_empty() {
        let now = d.insight.filters_at.unwrap_or_default();
        out.push_str(&format!("<div class=\"pr-insight-side-foot\"><label>{}<select data-filtersat data-at=\"place\"{off}>", esc(t.place)));
        for at in FiltersAt::ALL {
            out.push_str(&format!("<option value=\"{}\"{}>{}</option>", at.name(), if at == now { " selected" } else { "" }, esc(t.of_place(at))));
        }
        out.push_str("</select></label></div>");
    }
    out.push_str("</div><div class=\"pr-insight-rail\">");
    out.push_str(&fold("funfold", t.unfold, "filter"));
    out.push_str("<div class=\"pr-insight-rail-list\">");
    for f in &d.insight.filters {
        let face = match f.kind {
            FilterKind::Values => format!("<b>{}</b>", esc(&f.label.chars().take(2).collect::<String>())),
            FilterKind::Range => icons::icon("range"),
            FilterKind::Period => icons::icon("period"),
        };
        out.push_str(&format!(
            "<button type=\"button\"{} data-filtergo=\"{}\" title=\"{2}\" aria-label=\"{2}\">{face}</button>",
            if f.default.is_some() { " class=\"pr-insight-set\"" } else { "" },
            esc(&f.id),
            esc(&format!("{}: {}", f.label, says(f, t)))
        ));
    }
    if off.is_empty() && !free(&d.insight, &all).is_empty() {
        out.push_str(&fold("fplus", t.add, "plus"));
    }
    out.push_str("</div></div>");
    out
}

/// The section of filter `f`, the first or the last of the list as `ends` says.
fn section(out: &mut String, d: &Doc, f: &InsightFilter, all: &[QueryField], shown: &Shown, ends: (bool, bool), off: &str, t: &FilterTexts) {
    let id = esc(&f.id);
    let start = f.default.clone().unwrap_or_default();
    let input = |what: &str, ty: &str, word: &str, value: &str| {
        format!("<label>{}<input type=\"{ty}\" data-filterset=\"{what}\" data-filter=\"{id}\" data-at=\"{id}:{what}\" value=\"{}\"{off}></label>", esc(word), esc(value))
    };
    out.push_str(&format!(
        "<div class=\"pr-insight-filter{}\" data-filterbox=\"{id}\"><details{}><summary data-at=\"{id}\"><b>{}</b><span title=\"{3}\">{3}</span></summary><div class=\"fed\">",
        if f.default.is_some() { " pr-insight-set" } else { "" },
        if shown.open.contains(&f.id) { " open" } else { "" },
        esc(&f.label),
        esc(&says(f, t))
    ));
    out.push_str(&input("label", "text", t.label, &f.label));
    // The kinds the field can have, in every query that has it; the one it has stays in the list.
    out.push_str(&format!("<label>{}<select data-filterset=\"kind\" data-filter=\"{id}\" data-at=\"{id}:kind\"{off}>", esc(t.kind)));
    for k in FilterKind::ALL {
        if k == f.kind || all.iter().filter(|q| q.name == f.field).all(|q| k.fits(q.ty)) {
            out.push_str(&format!("<option value=\"{}\"{}>{}</option>", k.name(), if k == f.kind { " selected" } else { "" }, esc(t.of_kind(k))));
        }
    }
    let every = if f.default.is_none() { format!(" <small>{}</small>", esc(t.every_row)) } else { String::new() };
    out.push_str(&format!("</select></label><fieldset><legend>{}{every}</legend>", esc(t.starts)));
    if f.kind == FilterKind::Values {
        values(out, &id, &start.values, shown.offers.get(&f.id), off, t);
    } else {
        let period = f.kind == FilterKind::Period;
        if period {
            let option = |value: &str, word: &str, now: bool| format!("<option value=\"{value}\"{}>{}</option>", if now { " selected" } else { "" }, esc(word));
            out.push_str(&format!(
                "<select data-filterset=\"during\" data-filter=\"{id}\" data-at=\"{id}:during\" aria-label=\"{}\"{off}>{}{}</select>",
                esc(t.starts),
                Span::ALL.map(|s| option(s.name(), t.of_span(s), start.during == Some(s))).concat(),
                option("", t.dates, start.during.is_none())
            ));
        }
        // The calendar gives both ends: there is nothing to write.
        if start.during.is_none() {
            let ty = if period { "date" } else { "text" };
            out.push_str("<div class=\"fends\">");
            out.push_str(&input("from", ty, t.from, start.from.as_deref().unwrap_or_default()));
            out.push_str(&input("to", ty, t.to, start.to.as_deref().unwrap_or_default()));
            out.push_str("</div>");
        }
    }
    out.push_str("</fieldset>");
    out.push_str(&parameters::link(d, f, (t.from, t.to), off, ParamTexts::of(t.code)));
    if off.is_empty() {
        let step = |what: &str, word: &str, still: bool| {
            format!("<button type=\"button\" class=\"btn sm\" data-filtermove=\"{what}\" data-filter=\"{id}\" data-at=\"{id}:{what}\"{}>{}</button>", if still { " disabled" } else { "" }, esc(word))
        };
        out.push_str(&format!("<div class=\"fmove\">{}{}</div>", step("up", t.up, ends.0), step("down", t.down, ends.1)));
    }
    out.push_str("</div></details>");
    if off.is_empty() {
        let word = format!("{}: {}", t.remove, f.label);
        out.push_str(&format!("<button type=\"button\" data-filterremove=\"{id}\" title=\"{0}\" aria-label=\"{0}\">{1}</button>", esc(&word), icons::icon("trash")));
    }
    out.push_str("</div>");
}

/// The values a list starts with, ticked among those the Backend offers. Where it offered none, or not all, a box adds one.
fn values(out: &mut String, id: &str, ticked: &[String], offer: Option<&Offer>, off: &str, t: &FilterTexts) {
    let offered = offer.map(|o| o.values.as_slice()).unwrap_or_default();
    out.push_str("<div class=\"pr-insight-offer\">");
    for v in ticked.iter().filter(|v| !offered.contains(v)).chain(offered) {
        out.push_str(&format!(
            "<label><input type=\"checkbox\" data-filtertick data-filter=\"{id}\" data-at=\"{id}={0}\" value=\"{0}\"{1}{off}>{0}</label>",
            esc(v),
            if ticked.contains(v) { " checked" } else { "" }
        ));
    }
    let say = match offer {
        None => Some(t.asking),
        Some(Offer { problem: Some(p), .. }) => Some(p.as_str()),
        Some(o) if o.cut => Some(t.more),
        Some(o) if o.values.is_empty() && ticked.is_empty() => Some(t.no_values),
        Some(_) => None,
    };
    if let Some(p) = say {
        out.push_str(&format!("<p>{}</p>", esc(p)));
    }
    out.push_str("</div>");
    if off.is_empty() && offer.is_some_and(|o| o.cut || o.problem.is_some()) {
        out.push_str(&format!("<input type=\"text\" data-filtervalue data-filter=\"{id}\" data-at=\"{id}+\" placeholder=\"{0}\" aria-label=\"{0}\">", esc(t.add_value)));
    }
}

/// The funnel beside field `f` in the Data card: it adds a filter on the field, or opens the one it has, when it is lit.
pub fn funnel(d: &Doc, f: &QueryField, t: &FilterTexts) -> String {
    if d.read_only.is_some() {
        return String::new();
    }
    let has = d.insight.filters.iter().any(|x| x.field == f.name);
    format!(
        "<button type=\"button\" class=\"fun{}\" data-filterfield=\"{}\" title=\"{2}\" aria-label=\"{2}\">{3}</button>",
        if has { " on" } else { "" },
        esc(&f.name),
        esc(&if has { t.has_filter } else { t.filter_on }.replacen("{}", &f.label, 1)),
        icons::icon("filter")
    )
}

/// Adding a filter on `field`: `{"patch", "filter", "message"}`, the new filter's id. A field that has one answers that one,
/// and nothing to change.
pub fn add(d: &Doc, field: &str, t: &FilterTexts) -> Result<Value, String> {
    if let Some(f) = d.insight.filters.iter().find(|f| f.field == field) {
        return Ok(json!({ "patch": [], "filter": f.id }));
    }
    let f = make(&d.insight, &fields(d), New { field, ..New::default() })?;
    Ok(json!({ "patch": add_patch(&d.insight, &f), "filter": f.id, "message": t.added.replacen("{}", &f.label, 1) }))
}

/// Changing filter `id`: `what` is `label`, `kind`, `values` (one a line), `from`, `to` or `during` (empty for
/// the days in `from` and `to`).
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
                start = FilterDefault::of_new(k).unwrap_or_default(); // what one kind starts with says nothing to another
            }
        }
        "values" => start.values = value.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
        "from" => start.from = end,
        "to" => start.to = end,
        "during" => {
            let during = (!value.is_empty()).then(|| Span::from_name(value).ok_or_else(|| format!("{value} is not a period."))).transpose()?;
            start = FilterDefault { during, ..FilterDefault::default() };
        }
        other => return Err(format!("A filter has no {other}.")),
    }
    f.default = (start != FilterDefault::default()).then_some(start);
    if let Some(problem) = f.default.as_ref().and_then(|s| default_problem(f.kind, s)) {
        return Err(problem);
    }
    let patch = if f == d.insight.filters[i] { json!([]) } else { json!([{ "op": "replace", "path": format!("/filters/{i}"), "value": f }]) };
    Ok(json!({ "patch": patch, "filter": id }))
}

pub fn remove(d: &Doc, id: &str, t: &FilterTexts) -> Result<Value, String> {
    let i = index_of(&d.insight, id)?;
    Ok(json!({ "patch": [{ "op": "remove", "path": format!("/filters/{i}") }], "filter": "", "message": t.removed.replacen("{}", &d.insight.filters[i].label, 1) }))
}

/// Moving filter `id` one place `up` or down the list, which is the order readers see.
pub fn moved(d: &Doc, id: &str, up: bool) -> Result<Value, String> {
    Ok(json!({ "patch": move_patch(&d.insight, id, up)?, "filter": id }))
}

/// Where readers get the filters: `at` is a [`FiltersAt`] by its name.
pub fn place(d: &Doc, at: &str) -> Result<Value, String> {
    let at = FiltersAt::from_name(at).ok_or_else(|| format!("{at} is not a place for filters."))?;
    let patch = if d.insight.filters_at.unwrap_or_default() == at { json!([]) } else { json!([place_patch(at)]) };
    Ok(json!({ "patch": patch, "filter": "" }))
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
    every_row: "None chosen: every row.",
    add_value: "Add a value",
    empty: "No filters yet. Drag a field here, press its funnel in the Data card, or use Add filter.",
    all_have: "Every field has a filter.",
    up: "Move up",
    down: "Move down",
    place: "Readers get them",
    at_panel: "In a panel at the left",
    at_folded: "In the panel, folded at first",
    at_bar: "In a bar above the page",
    filter_on: "Add a filter on {}",
    has_filter: "Change the filter on {}",
    added: "{} added to the filters.",
    removed: "Filter {} removed.",
    remove: "Remove filter",
    all: "All",
    from: "From",
    to: "To",
    clear: "Clear {}",
    asking: "Reading the values…",
    no_values: "No values.",
    more: "The list is longer than what is shown.",
    nowhere: "No visual on this page has this field.",
    fold: "Hide the filters",
    unfold: "Show the filters",
    clear_all: "Clear all",
    chosen: "{} chosen",
    find: "Find a value",
    none_like: "No value like that.",
    only: "Only",
    only_this: "Only {}",
    during: ["Today", "Yesterday", "Last 7 days", "Last 30 days", "Last 90 days", "This month", "Last month", "This quarter", "Last quarter", "This year", "Last year"],
    other_dates: "Other dates",
    dates: "The dates below",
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
    every_row: "Ninguno elegido: todas las filas.",
    add_value: "Agregar un valor",
    empty: "Aún no hay filtros. Arrastre un campo aquí, pulse su embudo en la tarjeta Datos o use Agregar filtro.",
    all_have: "Todos los campos tienen un filtro.",
    up: "Subir",
    down: "Bajar",
    place: "Los lectores los reciben",
    at_panel: "En un panel a la izquierda",
    at_folded: "En el panel, plegado al principio",
    at_bar: "En una barra sobre la página",
    filter_on: "Agregar un filtro sobre {}",
    has_filter: "Cambiar el filtro sobre {}",
    added: "{} se agregó a los filtros.",
    removed: "Se quitó el filtro {}.",
    remove: "Quitar filtro",
    all: "Todos",
    from: "Desde",
    to: "Hasta",
    clear: "Borrar {}",
    asking: "Leyendo los valores…",
    no_values: "No hay valores.",
    more: "La lista es más larga de lo que se muestra.",
    nowhere: "Ningún visual de esta página tiene este campo.",
    fold: "Ocultar los filtros",
    unfold: "Mostrar los filtros",
    clear_all: "Borrar todo",
    chosen: "{} elegidos",
    find: "Buscar un valor",
    none_like: "Ningún valor así.",
    only: "Solo",
    only_this: "Solo {}",
    during: ["Hoy", "Ayer", "Últimos 7 días", "Últimos 30 días", "Últimos 90 días", "Este mes", "El mes pasado", "Este trimestre", "El trimestre pasado", "Este año", "El año pasado"],
    other_dates: "Otras fechas",
    dates: "Las fechas de abajo",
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
    every_row: "Nada escolhido: todas as linhas.",
    add_value: "Adicionar um valor",
    empty: "Ainda não há filtros. Arraste um campo para cá, clique no funil dele no cartão Dados ou use Adicionar filtro.",
    all_have: "Todos os campos já têm um filtro.",
    up: "Subir",
    down: "Descer",
    place: "O leitor recebe os filtros",
    at_panel: "Em um painel à esquerda",
    at_folded: "No painel, recolhido no início",
    at_bar: "Em uma barra acima da página",
    filter_on: "Adicionar um filtro em {}",
    has_filter: "Mudar o filtro de {}",
    added: "{} entrou nos filtros.",
    removed: "O filtro {} foi removido.",
    remove: "Remover filtro",
    all: "Todos",
    from: "De",
    to: "Até",
    clear: "Limpar {}",
    asking: "Lendo os valores…",
    no_values: "Nenhum valor.",
    more: "A lista é maior do que o que aparece aqui.",
    nowhere: "Nenhum visual desta página tem este campo.",
    fold: "Ocultar os filtros",
    unfold: "Mostrar os filtros",
    clear_all: "Limpar tudo",
    chosen: "{} escolhidos",
    find: "Procurar um valor",
    none_like: "Nenhum valor assim.",
    only: "Só este",
    only_this: "Só {}",
    during: ["Hoje", "Ontem", "Últimos 7 dias", "Últimos 30 dias", "Últimos 90 dias", "Este mês", "Mês passado", "Este trimestre", "Trimestre passado", "Este ano", "Ano passado"],
    other_dates: "Outras datas",
    dates: "As datas abaixo",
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
    every_row: "未選択ならすべての行。",
    add_value: "値を追加",
    empty: "フィルターはまだありません。フィールドをここにドラッグするか、データカードのじょうごを押すか、「フィルターを追加」を使ってください。",
    all_have: "すべてのフィールドにフィルターがあります。",
    up: "上へ",
    down: "下へ",
    place: "閲覧者への表示",
    at_panel: "左のパネル",
    at_folded: "左のパネル（最初は折りたたむ）",
    at_bar: "ページ上部のバー",
    filter_on: "{} にフィルターを追加",
    has_filter: "{} のフィルターを変更",
    added: "{} をフィルターに追加しました。",
    removed: "フィルター {} を削除しました。",
    remove: "フィルターを削除",
    all: "すべて",
    from: "開始",
    to: "終了",
    clear: "{} をクリア",
    asking: "値を読み込み中…",
    no_values: "値がありません。",
    more: "一覧は表示分より長くなっています。",
    nowhere: "このページのビジュアルにこのフィールドはありません。",
    fold: "フィルターを隠す",
    unfold: "フィルターを表示",
    clear_all: "すべてクリア",
    chosen: "{} 件選択",
    find: "値を検索",
    none_like: "該当する値がありません。",
    only: "これだけ",
    only_this: "{}だけ",
    during: ["今日", "昨日", "過去7日間", "過去30日間", "過去90日間", "今月", "先月", "今四半期", "前四半期", "今年", "昨年"],
    other_dates: "その他の日付",
    dates: "下の日付",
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
    every_row: "未选择则为所有行。",
    add_value: "添加一个值",
    empty: "还没有筛选器。将字段拖到这里，点击数据卡片中的漏斗，或使用“添加筛选器”。",
    all_have: "每个字段都已有筛选器。",
    up: "上移",
    down: "下移",
    place: "读者看到的位置",
    at_panel: "左侧面板",
    at_folded: "左侧面板，初始折叠",
    at_bar: "页面上方的栏",
    filter_on: "为 {} 添加筛选器",
    has_filter: "更改 {} 的筛选器",
    added: "已将 {} 添加到筛选器。",
    removed: "已移除筛选器 {}。",
    remove: "移除筛选器",
    all: "全部",
    from: "从",
    to: "到",
    clear: "清除 {}",
    asking: "正在读取值…",
    no_values: "没有值。",
    more: "列表比显示的更长。",
    nowhere: "此页面上没有视觉对象含有该字段。",
    fold: "隐藏筛选器",
    unfold: "显示筛选器",
    clear_all: "全部清除",
    chosen: "已选 {} 个",
    find: "查找值",
    none_like: "没有这样的值。",
    only: "仅此项",
    only_this: "仅{}",
    during: ["今天", "昨天", "最近7天", "最近30天", "最近90天", "本月", "上月", "本季度", "上季度", "今年", "去年"],
    other_dates: "其他日期",
    dates: "下面的日期",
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
    every_row: "Rien de choisi : toutes les lignes.",
    add_value: "Ajouter une valeur",
    empty: "Pas encore de filtre. Glissez un champ ici, cliquez sur son entonnoir dans la carte Données ou utilisez Ajouter un filtre.",
    all_have: "Chaque champ a déjà un filtre.",
    up: "Monter",
    down: "Descendre",
    place: "Les lecteurs les ont",
    at_panel: "Dans un panneau à gauche",
    at_folded: "Dans le panneau, replié au départ",
    at_bar: "Dans une barre au-dessus de la page",
    filter_on: "Ajouter un filtre sur {}",
    has_filter: "Modifier le filtre sur {}",
    added: "{} ajouté aux filtres.",
    removed: "Filtre {} retiré.",
    remove: "Retirer le filtre",
    all: "Tous",
    from: "De",
    to: "À",
    clear: "Effacer {}",
    asking: "Lecture des valeurs…",
    no_values: "Aucune valeur.",
    more: "La liste est plus longue que ce qui est affiché.",
    nowhere: "Aucun visuel de cette page n’a ce champ.",
    fold: "Masquer les filtres",
    unfold: "Afficher les filtres",
    clear_all: "Tout effacer",
    chosen: "{} choisis",
    find: "Chercher une valeur",
    none_like: "Aucune valeur de ce genre.",
    only: "Seul",
    only_this: "Seulement {}",
    during: ["Aujourd'hui", "Hier", "7 derniers jours", "30 derniers jours", "90 derniers jours", "Ce mois-ci", "Le mois dernier", "Ce trimestre", "Le trimestre dernier", "Cette année", "L'année dernière"],
    other_dates: "Autres dates",
    dates: "Les dates ci-dessous",
};
