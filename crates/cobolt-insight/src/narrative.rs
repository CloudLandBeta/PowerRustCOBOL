// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The text of a narrative visual: words, with what the data says between square brackets.
//!
//! `[revenue]` is a field of the visual's query, by its name or its label; `[revenue:highest]` asks something else of
//! it ([`How`]), and `[revenue:highest:region]` by which dimension. `[value]` and `[by]` are the fields in the visual's
//! own slots, so a text that says no more than them fits any query. `[param:current_date]` is a parameter ([`PARAMS`]),
//! and `[analysis]` is what *Explain* says. `[[` is a bracket. The fields a text names are asked for with the ones of the
//! slots, so the text alone is enough.

use crate::fields::{added_up, FieldKind, Named, Slot};
use crate::model::{Aggregation, Visual};

/// The parameters a text can name, after `param:`.
pub const PARAMS: [&str; 9] = ["current_date", "time", "current_year", "current_month", "weekday", "insight", "page", "filters", "language"];

/// The longest text a visual keeps, in characters.
pub const LONGEST: usize = 4000;

/// A piece of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// What a pair of brackets holds: the name, and what follows its first colon.
    Token { name: String, rest: Option<String> },
}

/// `text` in pieces. A bracket with no end is text.
pub fn parts(text: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut left = text;
    while let Some(at) = left.find('[') {
        plain.push_str(&left[..at]);
        let after = &left[at + 1..];
        if let Some(rest) = after.strip_prefix('[') {
            plain.push('[');
            left = rest;
            continue;
        }
        match after.find([']', '\n']) {
            Some(end) if after[end..].starts_with(']') => {
                if !plain.is_empty() {
                    out.push(Part::Text(std::mem::take(&mut plain)));
                }
                let held = &after[..end];
                let (name, rest) = held.split_once(':').map_or((held, None), |(n, r)| (n, Some(r.to_string())));
                out.push(Part::Token { name: name.trim().to_string(), rest });
                left = &after[end + 1..];
            }
            _ => {
                plain.push('[');
                left = after;
            }
        }
    }
    plain.push_str(left);
    if !plain.is_empty() {
        out.push(Part::Text(plain));
    }
    out
}

/// What a text asks of a field. *Each value* is one of the dimension it is asked by, or of the first one; *first* and *last* go by the
/// calendar when the values are dates, months or days, else by the order they come in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// What people call the field.
    Name,
    /// A measure over all the rows, added up its own way.
    Total,
    /// The average of what each value has.
    Average,
    /// Of a measure, the most one value has; of a dimension, which one that is.
    Highest,
    Lowest,
    First,
    Last,
    /// The part of the total the highest and the lowest are, for a measure that adds up.
    HighestShare,
    LowestShare,
    /// How far the last is from the first, without a sign: [`How::Trend`] says which way.
    Change,
    ChangeShare,
    /// The word for up, for down and for neither; ▲ ▼ = with none.
    Trend(Vec<String>),
    /// How far a measure is from another, as a part of it without a sign; with words, the one for above, below or equal.
    Against(String, Vec<String>),
    /// The values of a dimension, no more than so many, those with the most of the measure first.
    List(usize),
    /// How many values a dimension has.
    Count,
}

/// How many values a list names when it does not say.
const LISTED: usize = 5;

impl How {
    /// What the text after a field's colon asks of a measure, or of a dimension; and the field it is asked by.
    pub fn read(rest: Option<&str>, measure: bool) -> Result<(How, Option<String>), String> {
        let rest = rest.unwrap_or_default().trim();
        let (word, more) = rest.split_once(':').map_or((rest, None), |(w, m)| (w.trim(), Some(m)));
        let words = |m: Option<&str>| m.map(|m| m.split('|').map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();
        let by = more.map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
        let how = match (word.to_lowercase().as_str(), measure) {
            ("" | "total", true) => How::Total,
            // The words are the part with a bar in it: `trend:up|down|flat:month`.
            ("trend", true) => {
                let (said, by): (Vec<&str>, Vec<&str>) = more.unwrap_or_default().split(':').partition(|p| p.contains('|'));
                let by = by.first().map(|b| b.trim().to_string()).filter(|b| !b.is_empty());
                return Ok((How::Trend(words(said.first().copied())), by));
            }
            ("vs", true) => {
                let (other, said) = more.unwrap_or_default().split_once(':').map_or((more.unwrap_or_default(), None), |(o, s)| (o, Some(s)));
                if other.trim().is_empty() {
                    return Err("“vs” needs a measure after it, as in [revenue:vs:target]".into());
                }
                How::Against(other.trim().to_string(), words(said))
            }
            ("" | "list", false) => match more.map(|n| n.trim().parse::<usize>()) {
                None => How::List(LISTED),
                Some(Ok(n)) if n > 0 => How::List(n),
                Some(_) => return Err("“list” takes how many to name, as in [region:list:3]".into()),
            },
            ("name", _) => How::Name,
            ("count", false) => How::Count,
            ("average", true) => return Ok((How::Average, by)),
            ("highest%", true) => return Ok((How::HighestShare, by)),
            ("lowest%", true) => return Ok((How::LowestShare, by)),
            ("change", true) => return Ok((How::Change, by)),
            ("change%", true) => return Ok((How::ChangeShare, by)),
            ("highest", _) => return Ok((How::Highest, by)),
            ("lowest", _) => return Ok((How::Lowest, by)),
            ("first", _) => return Ok((How::First, by)),
            ("last", _) => return Ok((How::Last, by)),
            (other, true) => return Err(format!("“{other}” is not one of what a measure says: name, total, average, highest, lowest, highest%, lowest%, first, last, change, change%, trend, vs")),
            (other, false) => return Err(format!("“{other}” is not one of what a dimension says: name, list, count, highest, lowest, first, last")),
        };
        Ok((how, None))
    }
}

/// The field a text means by `name`: its name, else its label, in any case.
pub fn named<'f, F: Named>(name: &str, fields: &'f [F]) -> Option<&'f F> {
    let same = |s: &str| s.to_lowercase() == name.to_lowercase();
    fields.iter().find(|f| same(f.name())).or_else(|| fields.iter().find(|f| same(f.label())))
}

/// A field a narrative asks for, and how it adds it up when it is a measure.
pub type Asked<'f, F> = (&'f F, Option<Aggregation>);

/// What a pair of brackets means in `visual`'s text: a field and how it is added up, `None` for a dimension.
pub fn meant<'f, F: Named>(name: &str, visual: &Visual, fields: &'f [F]) -> Result<Asked<'f, F>, String> {
    let own = |f: &'f F| (f, if let FieldKind::Measure(_) = f.kind() { by_slot(f, visual).or_else(|| added_up(f.kind(), None)) } else { None });
    if let Some(f) = named(name, fields) {
        return Ok(own(f));
    }
    let slot = match name.to_lowercase().as_str() {
        "value" => Slot::Measure,
        "by" => Slot::Dim,
        _ => {
            let names: Vec<&str> = fields.iter().map(|f| f.name()).collect();
            return Err(format!("[{name}] is not a field of the visual's query (fields: {}). Write [[ for a bracket.", names.join(", ")));
        }
    };
    let held = slot.get(visual).and_then(|n| fields.iter().find(|f| f.name() == n)).ok_or_else(|| format!("[{name}] is the field in the visual's {}, which is empty.", if slot == Slot::Dim { "By" } else { "Value" }))?;
    if slot == Slot::Dim {
        return Ok((held, None));
    }
    match added_up(held.kind(), visual.agg.get(slot.key()).copied()) {
        Some(agg) => Ok((held, Some(agg))),
        None => Err(format!("{} is a dimension. Choose a measure for the visual's Value, or count it.", held.label())),
    }
}

/// How the visual's Value adds `f` up, when it holds it.
fn by_slot<F: Named>(f: &F, visual: &Visual) -> Option<Aggregation> {
    (visual.measure.as_deref() == Some(f.name())).then(|| added_up(f.kind(), visual.agg.get(Slot::Measure.key()).copied())).flatten()
}

/// What `visual`'s text and slots ask for: its dimensions, its measures, each once, the slots' first; or the first thing
/// that cannot be written.
#[allow(clippy::type_complexity)]
pub fn asked<'f, F: Named>(visual: &Visual, fields: &'f [F]) -> Result<(Vec<&'f F>, Vec<(&'f F, Aggregation)>), String> {
    let (mut dims, mut measures): (Vec<&F>, Vec<(&F, Aggregation)>) = (Vec::new(), Vec::new());
    let mut keep = |(f, agg): Asked<'f, F>| match agg {
        Some(agg) if !measures.iter().any(|(m, a)| m.name() == f.name() && *a == agg) => measures.push((f, agg)),
        None if !dims.iter().any(|d| d.name() == f.name()) => dims.push(f),
        _ => {}
    };
    for (slot, name) in [(&visual.dim, "by"), (&visual.measure, "value")] {
        if let Some(held) = slot {
            if !fields.iter().any(|f| f.name() == held) {
                let names: Vec<&str> = fields.iter().map(|f| f.name()).collect();
                return Err(format!("\"{held}\" is not a field of its query (fields: {}).", names.join(", ")));
            }
            // By its slot, whatever field is called `by` or `value`.
            let slot = if name == "by" { Slot::Dim } else { Slot::Measure };
            let f = fields.iter().find(|f| f.name() == held).expect("just found");
            match if slot == Slot::Dim { None } else { added_up(f.kind(), visual.agg.get(slot.key()).copied()) } {
                None if slot == Slot::Measure => return Err(format!("{} is a dimension. Choose a measure for {}, or count it.", f.label(), slot.key())),
                agg => keep((f, agg)),
            }
        }
    }
    let text = text_of(visual);
    if text.chars().count() > LONGEST {
        return Err(format!("The text has more than {LONGEST} characters."));
    }
    for part in parts(text) {
        let Part::Token { name, rest } = part else { continue };
        match name.to_lowercase().as_str() {
            "analysis" => {}
            "param" => {
                let which = rest.as_deref().unwrap_or_default().split(':').next().unwrap_or_default().trim().to_lowercase();
                // One of the insight's own is checked with the insight ([`parameters_of`]).
                if !PARAMS.contains(&which.as_str()) && !crate::model::is_logical_name(&which) {
                    return Err(format!("[param:{which}] is not a parameter (parameters: {}).", PARAMS.join(", ")));
                }
            }
            _ => {
                let first = meant(&name, visual, fields)?;
                let measure = first.1.is_some();
                let (how, by) = How::read(rest.as_deref(), measure).map_err(|e| format!("[{name}]: {e}."))?;
                keep(first);
                let other = match (&how, &by) {
                    (How::Against(other, _), _) => Some((other, true)),
                    (_, Some(by)) => Some((by, !measure)),
                    _ => None,
                };
                if let Some((other, wants)) = other {
                    let found = meant(other, visual, fields)?;
                    if found.1.is_some() != wants {
                        return Err(format!("[{name}]: {} is a {}, and this takes a {}.", found.0.label(), if wants { "dimension" } else { "measure" }, if wants { "measure" } else { "dimension" }));
                    }
                    keep(found);
                }
            }
        }
    }
    Ok((dims, measures))
}

/// The parameters of the insight's own `visual`'s text names, each once.
pub fn parameters_of(visual: &Visual) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in parts(text_of(visual)) {
        let Part::Token { name, rest: Some(rest) } = part else { continue };
        let which = rest.split(':').next().unwrap_or_default().trim().to_lowercase();
        if name.eq_ignore_ascii_case("param") && !PARAMS.contains(&which.as_str()) && !out.contains(&which) {
            out.push(which);
        }
    }
    out
}

/// The answer's column of what a narrative asks of `name`. A count has a name of its own, for no two columns to have one
/// when the field itself is there too.
pub fn answer_name(name: &str, agg: Option<Aggregation>) -> String {
    if agg == Some(Aggregation::Count) { format!("{name}_counted") } else { name.to_string() }
}

/// The text of `visual`: its own, or the one it starts with.
pub fn text_of(visual: &Visual) -> &str {
    visual.text.as_deref().unwrap_or_else(|| starting("en", visual.dim.is_some(), visual.measure.is_some()))
}

const STARTING: [(&str, [&str; 3]); 6] = [
    ("en", ["[value:name] is **[value]** over [by:count] values of [by:name].\n\n- **[by:highest]** has the most: [value:highest].\n- **[by:lowest]** has the least: [value:lowest].", "[value:name] is **[value]**.", "[by:name]: [by:list:10]."]),
    ("es", ["[value:name]: **[value]** en [by:count] valores de [by:name].\n\n- **[by:highest]** tiene el valor más alto: [value:highest].\n- **[by:lowest]** tiene el más bajo: [value:lowest].", "[value:name]: **[value]**.", "[by:name]: [by:list:10]."]),
    ("pt", ["[value:name]: **[value]** em [by:count] valores de [by:name].\n\n- **[by:highest]** tem o maior valor: [value:highest].\n- **[by:lowest]** tem o menor: [value:lowest].", "[value:name]: **[value]**.", "[by:name]: [by:list:10]."]),
    ("ja", ["[value:name]は**[value]**（[by:name]は[by:count]件）。\n\n- 最も多いのは**[by:highest]**：[value:highest]\n- 最も少ないのは**[by:lowest]**：[value:lowest]", "[value:name]は**[value]**です。", "[by:name]：[by:list:10]"]),
    ("zh", ["[value:name]为**[value]**，共[by:count]个[by:name]。\n\n- 最高的是**[by:highest]**：[value:highest]\n- 最低的是**[by:lowest]**：[value:lowest]", "[value:name]为**[value]**。", "[by:name]：[by:list:10]"]),
    ("fr", ["[value:name] : **[value]** sur [by:count] valeurs de [by:name].\n\n- **[by:highest]** a la valeur la plus haute : [value:highest].\n- **[by:lowest]** a la plus basse : [value:lowest].", "[value:name] : **[value]**.", "[by:name] : [by:list:10]."]),
];

/// The text a narrative starts with, in `language` (English for any other), for the slots that hold a field.
pub fn starting(language: &str, by: bool, value: bool) -> &'static str {
    let texts = STARTING.iter().find(|(l, _)| language.to_lowercase().starts_with(l)).map_or(&STARTING[0].1, |(_, t)| t);
    match (by, value) {
        (true, true) => texts[0],
        (false, true) => texts[1],
        (true, false) => texts[2],
        (false, false) => "",
    }
}

/// `text` is one a narrative starts with, in any language: nobody wrote it, so another field may bring another.
pub fn is_starting(text: &str) -> bool {
    text.trim().is_empty() || STARTING.iter().any(|(_, t)| t.contains(&text))
}

/// What a text's parameters are for one reader.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reader {
    /// The reader's clock: `2026-12-25T07:30:00`.
    pub now: String,
    /// A language tag: `pt-BR`.
    pub language: String,
    pub insight: String,
    pub page: String,
    /// What the page is narrowed to, as its chips say it.
    pub filters: String,
    /// What the insight's own parameters hold ([`crate::parameters::all_held`]), shown as the reader writes
    /// them by [`crate::parameters::told`].
    pub parameters: crate::parameters::Given,
}

impl Reader {
    /// `text` with its parameters written in, for the reader to see; the fields stay for the drawing.
    pub fn write_in(&self, text: &str) -> String {
        let mut out = String::new();
        for part in parts(text) {
            match part {
                Part::Text(t) => out.push_str(&t.replace('[', "[[")),
                Part::Token { name, rest } if name.eq_ignore_ascii_case("param") => out.push_str(&self.value(rest.as_deref().unwrap_or_default()).replace('[', "[[")),
                Part::Token { name, rest } => out.push_str(&match rest {
                    Some(r) => format!("[{name}:{r}]"),
                    None => format!("[{name}]"),
                }),
            }
        }
        out
    }

    fn value(&self, what: &str) -> String {
        let (which, pattern) = what.split_once(':').map_or((what, None), |(w, p)| (w, Some(p.trim()).filter(|p| !p.is_empty())));
        let which = which.trim().to_lowercase();
        let clock = Clock::read(&self.now);
        let said = match which.as_str() {
            "insight" => Some(self.insight.clone()),
            "page" => Some(self.page.clone()),
            "filters" => Some(self.filters.clone()),
            "language" => Some(self.language.clone()),
            "current_date" => clock.map(|c| match pattern {
                Some(p) => c.written(p, false, &self.language),
                None => crate::paper::format::value(&self.now[..10], crate::model::PaperFormat::Date, crate::paper::Locale::of(&self.language), None),
            }),
            "time" => clock.map(|c| c.written(pattern.unwrap_or("HH:MM"), true, &self.language)),
            "current_year" => clock.map(|c| c.year.to_string()),
            "current_month" => clock.map(|c| c.written("MMMM", false, &self.language)),
            "weekday" => clock.map(|c| c.written("dddd", false, &self.language)),
            own => self.parameters.get(own).map(|v| v.join(", ")),
        };
        said.filter(|s| !s.is_empty()).unwrap_or_else(|| "—".into())
    }
}

struct Clock {
    year: i64,
    month: usize,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

impl Clock {
    fn read(now: &str) -> Option<Clock> {
        let n = |a: usize, b: usize| now.get(a..b)?.parse::<i64>().ok();
        let c = Clock { year: n(0, 4)?, month: usize::try_from(n(5, 7)?).ok()?, day: n(8, 10)?, hour: n(11, 13).unwrap_or(0), minute: n(14, 16).unwrap_or(0), second: n(17, 19).unwrap_or(0) };
        ((1..=12).contains(&c.month) && (1..=31).contains(&c.day)).then_some(c)
    }

    /// 0 for Sunday.
    fn weekday(&self) -> usize {
        let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][self.month - 1];
        let y = if self.month < 3 { self.year - 1 } else { self.year };
        (y + y / 4 - y / 100 + y / 400 + shift + self.day).rem_euclid(7) as usize
    }

    /// `pattern` with its letters written: YYYY YY MMMM MMM MM M DD D dddd ddd HH H hh mm ss, and MM as minutes in a
    /// pattern of a time. Any other character is itself.
    fn written(&self, pattern: &str, time: bool, language: &str) -> String {
        let names = names_in(language);
        let (month, day) = (names.0[self.month - 1], names.1[self.weekday()]);
        let short = |s: &str| if s.is_ascii() || !["ja", "zh"].iter().any(|l| language.to_lowercase().starts_with(l)) { s.chars().take(3).collect::<String>() } else { s.to_string() };
        let mut out = String::new();
        let mut left = pattern;
        while let Some(c) = left.chars().next() {
            let run = left.chars().take_while(|x| *x == c).count();
            let piece: String = left.chars().take(run).collect();
            let pm = pattern.contains("hh");
            let hour = if pm { (self.hour + 11) % 12 + 1 } else { self.hour };
            match piece.as_str() {
                "YYYY" | "yyyy" => out.push_str(&format!("{:04}", self.year)),
                "YY" | "yy" => out.push_str(&format!("{:02}", self.year % 100)),
                "MMMM" => out.push_str(month),
                "MMM" => out.push_str(&short(month)),
                "MM" if time => out.push_str(&format!("{:02}", self.minute)),
                "MM" => out.push_str(&format!("{:02}", self.month)),
                "M" if !time => out.push_str(&self.month.to_string()),
                "DD" | "dd" => out.push_str(&format!("{:02}", self.day)),
                "D" | "d" => out.push_str(&self.day.to_string()),
                "dddd" => out.push_str(day),
                "ddd" => out.push_str(&short(day)),
                "HH" | "hh" => out.push_str(&format!("{hour:02}")),
                "H" | "h" => out.push_str(&hour.to_string()),
                "mm" => out.push_str(&format!("{:02}", self.minute)),
                "SS" | "ss" => out.push_str(&format!("{:02}", self.second)),
                other => out.push_str(other),
            }
            left = &left[piece.len()..];
        }
        out
    }
}

type Names = ([&'static str; 12], [&'static str; 7]);

/// The months, and the days from Sunday, as a language writes them inside a sentence; English for any other.
fn names_in(language: &str) -> &'static Names {
    const EN: Names = (
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    );
    const ES: Names = (
        ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"],
    );
    const PT: Names = (
        ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"],
    );
    const FR: Names = (
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
    );
    const JA: Names = (["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"], ["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"]);
    const ZH: Names = (["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"], ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"]);
    match language.to_lowercase().get(..2) {
        Some("es") => &ES,
        Some("pt") => &PT,
        Some("fr") => &FR,
        Some("ja") => &JA,
        Some("zh") => &ZH,
        _ => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::{FieldKind, PageField};
    use crate::model::datasource::ColumnType;
    use crate::model::semantic::Aggregation;

    fn fields() -> Vec<PageField> {
        let f = |name: &str, label: &str, kind| PageField { name: name.into(), label: label.into(), kind, ty: ColumnType::Text, better: Default::default() };
        vec![f("region", "Region", FieldKind::Dimension), f("rev", "Net revenue", FieldKind::Measure(Aggregation::Sum)), f("target", "Target", FieldKind::Measure(Aggregation::Sum))]
    }

    #[test]
    fn a_text_is_read_in_pieces() {
        let t = |name: &str, rest: Option<&str>| Part::Token { name: name.into(), rest: rest.map(str::to_string) };
        let x = |s: &str| Part::Text(s.into());
        assert_eq!(parts("A [rev] b [ region : list:3]."), [x("A "), t("rev", None), x(" b "), t("region", Some(" list:3")), x(".")]);
        assert_eq!(parts("[[not a field] and [no end"), [x("[not a field] and [no end")]);
        assert_eq!(parts("[a\nb]"), [x("[a\nb]")]);
        assert_eq!(parts(""), []);
    }

    fn visual(text: &str) -> Visual {
        let mut v: Visual = serde_json::from_value(serde_json::json!({ "id": "n", "type": "narrative", "query": "q", "title": "N", "layout": {} })).unwrap();
        v.text = Some(text.into());
        v
    }

    #[test]
    fn the_fields_named_are_found_by_name_or_label_and_what_is_wrong_is_said() {
        let f = fields();
        let names = |v: &Visual| asked(v, &f).map(|(d, m)| d.iter().map(|f| f.name.clone()).chain(m.iter().map(|(f, a)| answer_name(&f.name, Some(*a)))).collect::<Vec<_>>());
        assert_eq!(names(&visual("[NET REVENUE:change%] in [Region:highest], [rev:vs:Target:above|below|on], [param:time], [analysis]")).unwrap(), ["region", "rev", "target"]);
        assert_eq!(names(&visual("[rev:highest:region], [region:highest:target]")).unwrap(), ["region", "rev", "target"]);
        assert_eq!(names(&visual("Only words.")).unwrap(), Vec::<String>::new());
        for (text, why) in [
            ("[profit]", "[profit] is not a field of the visual's query (fields: region, rev, target)"),
            ("[rev:biggest]", "“biggest” is not one of what a measure says"),
            ("[region:average]", "“average” is not one of what a dimension says"),
            ("[region:list:x]", "“list” takes how many"),
            ("[rev:vs]", "“vs” needs a measure"),
            ("[rev:vs:region]", "Region is a dimension, and this takes a measure"),
            ("[rev:highest:target]", "Target is a measure, and this takes a dimension"),
            ("[param:full moon]", "[param:full moon] is not a parameter"),
            ("[value]", "[value] is the field in the visual's Value, which is empty"),
        ] {
            let e = names(&visual(text)).unwrap_err();
            assert!(e.contains(why), "{text}: {e}");
        }
        assert!(names(&visual(&"x".repeat(LONGEST + 1))).is_err());
    }

    #[test]
    fn value_and_by_are_the_fields_in_the_slots() {
        let f = fields();
        let mut v = visual("[value] [by] [region]");
        (v.dim, v.measure) = (Some("region".into()), Some("region".into()));
        assert!(asked(&v, &f).unwrap_err().contains("is a dimension"));
        v.agg.insert("measure".into(), Aggregation::Count);
        let (d, m) = asked(&v, &f).unwrap();
        assert_eq!((d.len(), m.len(), answer_name(&m[0].0.name, Some(m[0].1))), (1, 1, "region_counted".into()));
        // The slot's own way of adding up is the text's, too.
        v.measure = Some("rev".into());
        v.agg.insert("measure".into(), Aggregation::Avg);
        v.text = Some("[rev]".into());
        assert_eq!(asked(&v, &f).unwrap().1.iter().map(|m| m.1).collect::<Vec<_>>(), [Aggregation::Avg]);
    }

    #[test]
    fn every_starting_text_can_be_written() {
        let f = fields();
        for (language, _) in STARTING {
            for (by, value) in [(true, true), (false, true), (true, false)] {
                let text = starting(language, by, value);
                let mut v = visual(text);
                (v.dim, v.measure) = (by.then(|| "region".into()), value.then(|| "rev".into()));
                assert!(is_starting(text) && asked(&v, &f).is_ok(), "{language}: {text}");
            }
        }
        assert!(is_starting("") && !is_starting("[value]"));
    }

    #[test]
    fn parameters_are_written_as_the_reader_writes_them() {
        let r = |language: &str| Reader { now: "2026-12-25T07:05:09".into(), language: language.into(), insight: "Sales [2026]".into(), page: "Overview".into(), filters: String::new(), ..Reader::default() };
        let said = |l: &str, t: &str| r(l).write_in(t);
        assert_eq!(said("en-US", "[param:current_date] [param:time]"), "12/25/2026 07:05");
        assert_eq!(said("pt-BR", "[param:current_date] · [param:weekday], [param:current_month] [param:current_year]"), "25/12/2026 · sexta-feira, dezembro 2026");
        assert_eq!(said("en", "[param:current_date:YYYY-MM-DD] [param:time:HH:MM:SS] [param:time:h:mm]"), "2026-12-25 07:05:09 7:05");
        assert_eq!(said("en", "[param:current_date:ddd, D MMM YY]"), "Fri, 25 Dec 26");
        assert_eq!(said("ja", "[param:current_date:YYYY年M月D日]"), "2026年12月25日");
        // The fields stay, and what a parameter says is never read as one.
        assert_eq!(said("en", "[param:insight]: [rev:highest] [[x] [param:filters]"), "Sales [[2026]: [rev:highest] [[x] —");
        assert_eq!(Reader::default().write_in("[param:time]"), "—");
        assert_eq!((Clock::read("2024-02-29T00:00:00").unwrap().weekday(), Clock::read("2026-01-01").unwrap().weekday()), (4, 4));
    }
}
