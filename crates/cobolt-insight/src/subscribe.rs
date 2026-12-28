// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §13: **subscriptions** and alerts, a page of an insight delivered at its times to each of its recipients.
//!
//! They belong to an installation, not to an insight or a version: who receives what names people, and outlives a new
//! package. So they are in the Backend's data folder ([`FILE`]), written by the operator, and nothing of them is in a
//! bundle.
//!
//! A run is made **once for each recipient**, with the rows that identity may see. An alert's condition is read on those
//! rows too, and is delivered when it becomes true, then not again until it was false.
//!
//! Times here are the server's own clock, in minutes since 1970-01-01 00:00 of that clock ([`Minute`]). The host reads
//! the clock and runs what is [`due`]; this module reads no clock and calls nothing.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::export::{Format, Table};
use crate::print::Asked;
use crate::state::{is_insight_id, unix_seconds, utc_text};

/// Where they are, under the Backend's folder.
pub const FILE: &str = "data/insights/subscriptions.toml";
/// What was delivered last, beside it. The Backend writes it.
pub const STATE_FILE: &str = "data/insights/subscriptions-state.json";
/// Locked by the server that runs them, for as long as it runs: two on one folder do not deliver twice.
pub const LOCK_FILE: &str = "data/insights/subscriptions.lock";
/// Where the files go when a subscription names no folder.
pub const FOLDER: &str = "data/deliveries";

/// Whether `path`, of a file or a folder under `data/`, stays out of a package: who receives what, what was
/// delivered, and who may open an insight ([`crate::sharing`]) are of the installation they were written on.
pub fn stays(path: &str) -> bool {
    path == "deliveries" || path.starts_with("deliveries/") || path.starts_with("insights/subscriptions") || path == "insights/sharing" || path.starts_with("insights/sharing/")
}

/// A minute of the server's own clock.
pub type Minute = i64;

const DAY: Minute = 24 * 60;

/// How late a run may still be made: a server that was off at 07:30 makes it when it starts, not a week later.
pub const LATE: Minute = DAY;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    #[serde(default)]
    subscription: Vec<Subscription>,
}

/// A page, its times and who receives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub name: String,
    pub insight: String,
    /// The page's id, or the name on its tab.
    pub page: String,
    /// `live`, a version's number, or `draft` in a project.
    #[serde(default = "live")]
    pub version: String,
    #[serde(deserialize_with = "at")]
    pub at: At,
    #[serde(default, deserialize_with = "deliver_as")]
    pub format: Deliver,
    /// As `insight print --filter`: a field, and its values separated by commas or `FROM..TO`.
    #[serde(default)]
    pub filters: BTreeMap<String, String>,
    /// The insight's parameters, each with its values as `--param` takes them.
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    /// How numbers and dates are written, such as `pt-BR`.
    #[serde(default)]
    pub language: Option<String>,
    /// Under the Backend's folder unless it is a whole path; [`FOLDER`] when it is not given.
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// The Backend's own program that is handed the files: what sends them. None: the files are the delivery.
    #[serde(default)]
    pub deliver: Option<String>,
    #[serde(default)]
    pub paused: bool,
    /// Delivered only while this holds: an alert.
    #[serde(default)]
    pub when: Option<Condition>,
    #[serde(default, rename = "recipient")]
    pub recipients: Vec<Recipient>,
}

fn live() -> String {
    "live".into()
}

/// Who receives it, and the identity its rows are read as.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    /// The identity's name: its `sub` claim.
    pub name: String,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub claims: BTreeMap<String, String>,
}

/// The files of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Deliver {
    #[default]
    Pdf,
    Data(Format),
}

impl Deliver {
    fn named(word: &str) -> Option<Deliver> {
        if word.eq_ignore_ascii_case("pdf") { Some(Deliver::Pdf) } else { Format::named(word).map(Deliver::Data) }
    }
}

fn deliver_as<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Deliver, D::Error> {
    let word = String::deserialize(d)?;
    Deliver::named(&word).ok_or_else(|| serde::de::Error::custom(format!("{word} is not a format: pdf, csv, json, xml or sql")))
}

/// When a subscription runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// Every so many minutes, counted from midnight.
    Every(Minute),
    /// On these days of the week, Monday first, at a minute of the day.
    Weekly([bool; 7], Minute),
    /// On this day of each month, or its last one when it has no such day.
    Monthly(u32, Minute),
}

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

impl At {
    /// `daily 07:30`, `mon,thu 07:30`, `monthly 1 07:30` or `every 15 minutes`.
    pub fn parse(text: &str) -> Result<At, String> {
        let wrong = || format!("“{text}” is not a time. Write “daily 07:30”, “mon,thu 07:30”, “monthly 1 07:30” or “every 15 minutes”.");
        let clock = |t: &str| -> Option<Minute> {
            let (h, m) = t.split_once(':')?;
            let part = |p: &str, below: Minute| p.parse::<Minute>().ok().filter(|n| p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()) && *n < below);
            Some(part(h, 24)? * 60 + part(m, 60)?)
        };
        let lower = text.to_ascii_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        match words[..] {
            ["every", n, "minutes"] => {
                let n: Minute = n.parse().map_err(|_| wrong())?;
                // Whole parts of a day, so the times are the same ones every day.
                if n < 5 || n > DAY || DAY % n != 0 {
                    return Err(format!("“{text}”: the minutes are 5 or more, and divide the day evenly, such as 5, 15, 30, 60 or 240."));
                }
                Ok(At::Every(n))
            }
            ["daily", t] => Ok(At::Weekly([true; 7], clock(t).ok_or_else(wrong)?)),
            ["monthly", day, t] => {
                let day = day.parse().ok().filter(|d| (1..=31).contains(d)).ok_or_else(wrong)?;
                Ok(At::Monthly(day, clock(t).ok_or_else(wrong)?))
            }
            [days, t] => {
                let mut on = [false; 7];
                for d in days.split(',') {
                    on[DAYS.iter().position(|n| *n == d).ok_or_else(wrong)?] = true;
                }
                Ok(At::Weekly(on, clock(t).ok_or_else(wrong)?))
            }
            _ => Err(wrong()),
        }
    }

    /// Its minute on `day` (days since 1970-01-01), when it has one: never for [`At::Every`].
    fn on(&self, day: i64) -> Option<Minute> {
        match self {
            At::Every(_) => None,
            // 1970-01-01 was a Thursday.
            At::Weekly(on, minute) => on[(day + 3).rem_euclid(7) as usize].then_some(day * DAY + minute),
            At::Monthly(n, minute) => {
                let of = |day: i64| utc_text(day * 86_400).get(8..10).and_then(|d| d.parse::<u32>().ok()).unwrap_or(1);
                let last = of(day + 1) == 1;
                (of(day) == *n || (last && of(day) < *n)).then_some(day * DAY + minute)
            }
        }
    }

    /// The latest of its times that is not after `now`.
    pub fn last(&self, now: Minute) -> Minute {
        if let At::Every(n) = self {
            return now - now.rem_euclid(*n);
        }
        let today = now.div_euclid(DAY);
        (0..=31).filter_map(|back| self.on(today - back)).find(|t| *t <= now).unwrap_or(now - 32 * DAY)
    }

    /// The first of its times after `now`.
    pub fn next(&self, now: Minute) -> Minute {
        if let At::Every(n) = self {
            return now - now.rem_euclid(*n) + n;
        }
        let today = now.div_euclid(DAY);
        (0..=31).filter_map(|on| self.on(today + on)).find(|t| *t > now).unwrap_or(now + 32 * DAY)
    }
}

fn at<'de, D: serde::Deserializer<'de>>(d: D) -> Result<At, D::Error> {
    At::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
}

/// What an alert waits for: a value of a field, in any row the recipient may see.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// The visual, on a dashboard page: its title, or its id.
    #[serde(default)]
    pub visual: Option<String>,
    pub field: String,
    #[serde(default)]
    pub above: Option<f64>,
    #[serde(default)]
    pub below: Option<f64>,
}

impl Condition {
    /// Whether it holds in `tables`, what the page shows. A field or a visual that is not there is an error, never "no".
    pub fn holds(&self, tables: &[Table]) -> Result<bool, String> {
        let table = match &self.visual {
            Some(v) => match tables.iter().filter(|t| t.id == *v || t.title.eq_ignore_ascii_case(v)).collect::<Vec<_>>()[..] {
                [one] => one,
                [] => return Err(format!("the condition's visual {v} was not read, or the page does not have it. Those read are {}", listed(tables))),
                _ => return Err(format!("the page has several visuals named {v}: the condition names one by its id, of {}", listed(tables))),
            },
            None if tables.len() == 1 => &tables[0],
            None => return Err(format!("the condition names a visual of the page with visual: one of {}", listed(tables))),
        };
        // No row: no value to compare.
        if table.rows.is_empty() {
            return Ok(false);
        }
        let at = table.columns.iter().position(|c| c.name == self.field).ok_or_else(|| {
            let has: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
            format!("the condition's field {} is not shown there. It shows {}", self.field, has.join(", "))
        })?;
        let number = |v: &serde_json::Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
        let holds = |n: f64| self.above.is_none_or(|a| n > a) && self.below.is_none_or(|b| n < b);
        Ok(table.rows.iter().filter_map(|r| number(r.get(at)?)).any(holds))
    }
}

/// The tables' ids, each with its title.
fn listed(tables: &[Table]) -> String {
    if tables.is_empty() {
        return "no visual".into();
    }
    tables.iter().map(|t| if t.title.is_empty() { t.id.clone() } else { format!("{} ({})", t.id, t.title) }).collect::<Vec<_>>().join(", ")
}

/// The subscriptions of the Backend at `root`: none when there is no file. One that cannot be right is refused with the
/// whole file, so a mistake is found when it is made and not at the next month's end.
pub fn read(root: &Path) -> Result<Vec<Subscription>, String> {
    match std::fs::read_to_string(root.join(FILE)) {
        Ok(text) => parse(&text).map_err(|e| format!("{FILE}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{FILE} cannot be read: {e}")),
    }
}

fn parse(text: &str) -> Result<Vec<Subscription>, String> {
    let listed: Listed = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut names = HashSet::new();
    for s in &listed.subscription {
        let wrong = |why: String| Err(format!("the subscription “{}”: {why}", s.name));
        if !is_insight_id(&s.name) {
            return wrong("its name is 1 to 64 letters, digits, - and _".into());
        }
        if !names.insert(s.name.to_ascii_lowercase()) {
            return wrong("there are two with this name".into());
        }
        if !matches!(s.version.as_str(), "live" | "draft") && !s.version.parse::<u32>().is_ok_and(|n| n > 0) {
            return wrong(format!("its version is live, draft or a number, not “{}”", s.version));
        }
        if s.recipients.is_empty() {
            return wrong("it has no recipient".into());
        }
        let mut people = HashSet::new();
        for r in &s.recipients {
            if r.name.trim().is_empty() {
                return wrong("a recipient has no name".into());
            }
            // Its folder is named after it, on a disk that may take `Ana` and `ana` as one.
            if !people.insert(folder_name(&r.name).to_lowercase()) {
                return wrong(format!("the recipient {} is there twice, or its name differs from another's only in signs or capitals", r.name));
            }
        }
        if let Some(c) = &s.when {
            match (c.above, c.below) {
                (None, None) => return wrong("its condition says neither above nor below".into()),
                (Some(a), Some(b)) if a >= b => return wrong("its condition can never hold: above is not less than below".into()),
                _ => {}
            }
        }
    }
    Ok(listed.subscription)
}

/// How many files [`delivery`] has a place for, and the bytes of each path: `INSIGHT-DELIVERY.cpy`'s.
pub const DELIVERY_FILES: usize = 50;
pub const DELIVERY_PATH: usize = 512;
/// The items of `INSIGHT-DELIVERY`, in order.
pub const DELIVERY_LAYOUT: [&str; 10] =
    ["IV-SUBSCRIPTION", "IV-RECIPIENT", "IV-INSIGHT", "IV-VERSION", "IV-PAGE", "IV-TIME", "IV-ALERT", "IV-ROWS", "IV-FILE-COUNT", "IV-FILE"];

/// The `INSIGHT-DELIVERY` record of `run`, for the program its subscription names. Refused when a file has no place in it:
/// a path cut short, or a file left out, would be a delivery nobody knows is wrong.
pub fn delivery(run: &Run, version: &str, page: &str, rows: usize, files: &[PathBuf]) -> Result<serde_json::Value, String> {
    if files.len() > DELIVERY_FILES {
        return Err(format!("{} files are more than INSIGHT-DELIVERY holds ({DELIVERY_FILES})", files.len()));
    }
    let mut paths: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    if let Some(long) = paths.iter().find(|p| p.len() > DELIVERY_PATH) {
        return Err(format!("the path of {long} is longer than INSIGHT-DELIVERY holds ({DELIVERY_PATH} characters)"));
    }
    paths.resize(DELIVERY_FILES, String::new());
    let s = &run.subscription;
    let alert = if s.when.is_some() { "Y" } else { "N" };
    let values: [serde_json::Value; 10] =
        [s.name.as_str().into(), run.recipient.name.as_str().into(), s.insight.as_str().into(), version.into(), page.into(), clock_text(run.slot).into(), alert.into(), rows.into(), files.len().into(), paths.into()];
    Ok(DELIVERY_LAYOUT.iter().map(|n| n.to_string()).zip(values).collect::<serde_json::Map<_, _>>().into())
}

/// Letters, digits, `-`, `_`, `.` and `@` of a name, whatever it is, so that no name is a path.
fn folder_name(name: &str) -> String {
    let clean: String = name.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') { c } else { '-' }).take(80).collect();
    if clean.starts_with('.') { format!("-{clean}") } else { clean }
}

impl Subscription {
    /// The folder of `recipient`'s run of `slot`: `<folder>/<name>/<recipient>/2026-12-24-0730`.
    pub fn folder_of(&self, root: &Path, recipient: &Recipient, slot: Minute) -> PathBuf {
        let folder = root.join(self.folder.as_deref().unwrap_or(Path::new(FOLDER)));
        folder.join(&self.name).join(folder_name(&recipient.name)).join(clock_text(slot).replace(':', "").replace(' ', "-"))
    }

    /// The run, as the batch print is asked it, with its files in `out`.
    /// `slot` is the minute the run is for: a filter that follows the calendar starts with that day's month.
    pub fn asked(&self, out: PathBuf, slot: Minute) -> Asked {
        Asked {
            insight: self.insight.clone(),
            page: self.page.clone(),
            version: self.version.clone(),
            now: clock_text(slot),
            filters: self.filters.iter().map(|(f, v)| (f.clone(), v.clone())).collect(),
            params: self.parameters.iter().map(|(p, v)| (p.clone(), v.clone())).collect(),
            split_by: None,
            out,
        }
    }
}

/// `2026-12-24 07:30`.
pub fn clock_text(at: Minute) -> String {
    utc_text(at * 60).chars().take(16).map(|c| if c == 'T' { ' ' } else { c }).collect()
}

/// The inverse of [`clock_text`].
pub fn clock_minute(text: &str) -> Option<Minute> {
    unix_seconds(&format!("{}:00Z", text.replace(' ', "T"))).map(|s| s.div_euclid(60))
}

/// What each recipient of each subscription was delivered last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub subscriptions: BTreeMap<String, BTreeMap<String, Last>>,
}

/// A recipient's last run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Last {
    /// The time it was for, as [`clock_text`] writes it: later ones are still to be made.
    pub slot: String,
    /// Whether the alert's condition held then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// How the last run went, for the operator: `delivered`, `nothing to say` (an alert's condition did not hold, or still
    /// held) or `failed`, with its time. Empty before the first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outcome: String,
}

impl State {
    pub fn read(root: &Path) -> Result<State, String> {
        read_state(&root.join(STATE_FILE))
    }

    /// Written whole. Only the server that holds [`LOCK_FILE`] writes it.
    pub fn write(&self, root: &Path) -> Result<(), String> {
        crate::notes::update_file(&root.join(STATE_FILE), "the subscriptions' state", read_state, |s: &mut State| {
            let changed = s != self;
            s.clone_from(self);
            Ok((changed, ()))
        })
    }

    pub fn of(&self, subscription: &str, recipient: &str) -> Option<&Last> {
        self.subscriptions.get(subscription)?.get(recipient)
    }

    pub fn set(&mut self, subscription: &str, recipient: &str, last: Last) {
        self.subscriptions.entry(subscription.into()).or_default().insert(recipient.into(), last);
    }

    /// Takes note of who is new, from the last time gone by: a subscription written at noon does not deliver this
    /// morning's; and forgets who is no longer there.
    pub fn keep_up(&mut self, all: &[Subscription], now: Minute) {
        self.subscriptions.retain(|name, _| all.iter().any(|s| s.name == *name));
        for s in all {
            let people = self.subscriptions.entry(s.name.clone()).or_default();
            people.retain(|name, _| s.recipients.iter().any(|r| r.name == *name));
            for r in &s.recipients {
                people.entry(r.name.clone()).or_insert_with(|| Last { slot: clock_text(s.at.last(now)), ..Last::default() });
            }
        }
    }
}

fn read_state(file: &Path) -> Result<State, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{STATE_FILE} cannot be read: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{STATE_FILE} cannot be read: {e}")),
    }
}

/// A run to make: a subscription, one of its recipients and the time it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub subscription: Subscription,
    pub recipient: Recipient,
    pub slot: Minute,
}

/// The runs to make at `now`, in the file's order: of each recipient the latest time gone by, when it was not made and is
/// not [`LATE`]. Times missed before it are not made up for.
pub fn due(all: &[Subscription], state: &State, now: Minute) -> Vec<Run> {
    let mut runs = Vec::new();
    for s in all.iter().filter(|s| !s.paused) {
        let slot = s.at.last(now);
        for r in &s.recipients {
            let made = state.of(&s.name, &r.name).is_none_or(|l| clock_minute(&l.slot).is_some_and(|m| m >= slot));
            if !made && now - slot < LATE {
                runs.push(Run { subscription: s.clone(), recipient: r.clone(), slot });
            }
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::Column;
    use crate::model::ColumnType;

    fn t(text: &str) -> Minute {
        clock_minute(text).unwrap_or_else(|| panic!("{text}"))
    }

    const TWO: &str = r#"
[[subscription]]
name = "monday-sales"
insight = "sales-2026"
page = "Overview"
at = "mon 07:30"
[[subscription.recipient]]
name = "ana@example.com"
claims = { regions = "South" }
[[subscription.recipient]]
name = "../bo b"

[[subscription]]
name = "low-margin"
insight = "sales-2026"
page = "Overview"
at = "every 15 minutes"
format = "CSV"
filters = { channel = "Web" }
when = { visual = "v-kpi", field = "margin", below = 0.1 }
[[subscription.recipient]]
name = "ana@example.com"
"#;

    #[test]
    fn a_time_is_one_of_four_and_has_a_last_and_a_next() {
        // 2026-12-24 is a Thursday.
        let now = t("2026-12-24 12:00");
        for (at, last, next) in [
            ("daily 07:30", "2026-12-24 07:30", "2026-12-25 07:30"),
            ("daily 12:00", "2026-12-24 12:00", "2026-12-25 12:00"),
            ("Mon,Thu 13:05", "2026-12-21 13:05", "2026-12-24 13:05"),
            ("monthly 1 06:00", "2026-12-01 06:00", "2027-01-01 06:00"),
            ("monthly 31 06:00", "2026-11-30 06:00", "2026-12-31 06:00"),
            ("every 15 minutes", "2026-12-24 12:00", "2026-12-24 12:15"),
            ("every 480 minutes", "2026-12-24 08:00", "2026-12-24 16:00"),
        ] {
            let at_ = At::parse(at).unwrap();
            assert_eq!((clock_text(at_.last(now)), clock_text(at_.next(now))), (last.to_string(), next.to_string()), "{at}");
        }
        let february = At::parse("monthly 30 06:00").unwrap();
        assert_eq!(clock_text(february.next(t("2027-02-01 00:00"))), "2027-02-28 06:00");
        for wrong in ["", "07:30", "daily 24:00", "daily 7", "mon,fry 07:30", "monthly 0 07:30", "monthly 32 07:30", "every 0 minutes", "every 7 minutes", "every 2 hours", "daily +7:30"] {
            assert!(At::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_file_is_read_whole_or_refused() {
        let all = parse(TWO).unwrap();
        assert_eq!((all.len(), all[0].version.as_str(), all[0].format, all[1].format), (2, "live", Deliver::Pdf, Deliver::Data(Format::Csv)));
        let folder = all[0].folder_of(Path::new("/srv/app"), &all[0].recipients[1], t("2026-12-28 07:30"));
        assert_eq!(folder, Path::new("/srv/app/data/deliveries/monday-sales/-..-bo-b/2026-12-28-0730"), "a name is no path");
        for (was, now, why) in [
            ("low-margin", "Monday-Sales", "two with this name"),
            ("low-margin", "a/b", "its name is"),
            ("mon 07:30", "someday", "is not a time"),
            ("format = \"CSV\"", "format = \"xlsx\"", "is not a format"),
            ("format = \"CSV\"", "format = \"CSV\"\nversion = \"latest\"", "live, draft or a number"),
            (", below = 0.1", "", "neither above nor below"),
            ("below = 0.1", "below = 0.1, above = 0.2", "can never hold"),
            ("name = \"../bo b\"", "name = \"Ana@example.com\"", "there twice"),
            ("page = \"Overview\"\nat = \"mon", "at = \"mon", "page"),
            ("filters =", "filter =", "filter"),
        ] {
            let e = parse(&TWO.replacen(was, now, 1)).unwrap_err();
            assert!(e.contains(why), "{now}: {e}");
        }
        assert!(parse("[[subscription]]\nname=\"a\"\ninsight=\"i\"\npage=\"p\"\nat=\"daily 07:30\"").unwrap_err().contains("no recipient"));
    }

    #[test]
    fn each_recipient_is_due_once_for_each_time_and_a_late_one_is_made_once() {
        let all = parse(TWO).unwrap();
        let mut state = State::default();
        let written = t("2026-12-26 12:01");
        assert!(due(&all, &state, written).is_empty(), "nobody is known yet");
        state.keep_up(&all, written);
        assert!(due(&all, &state, written).is_empty(), "a new subscription does not deliver the time before it");

        let who = |state: &State, now: &str| due(&all, state, t(now)).iter().map(|r| format!("{} {} {}", r.subscription.name, r.recipient.name, clock_text(r.slot))).collect::<Vec<_>>();
        assert_eq!(who(&state, "2026-12-26 12:15"), ["low-margin ana@example.com 2026-12-26 12:15"]);
        // The server was off from Saturday to Monday noon: each is made once, for its latest time.
        assert_eq!(who(&state, "2026-12-28 12:05"), ["monday-sales ana@example.com 2026-12-28 07:30", "monday-sales ../bo b 2026-12-28 07:30", "low-margin ana@example.com 2026-12-28 12:00"]);
        state.set("monday-sales", "ana@example.com", Last { slot: "2026-12-28 07:30".into(), held: false, outcome: "delivered".into() });
        assert_eq!(who(&state, "2026-12-28 12:05").len(), 2, "one recipient's run is not another's");
        assert!(!who(&state, "2026-12-29 07:30").iter().any(|r| r.starts_with("monday")), "a day later it is too late");

        // Someone who leaves is forgotten; a paused one is left alone.
        let mut fewer = all.clone();
        fewer[0].recipients.pop();
        fewer[1].paused = true;
        state.keep_up(&fewer, t("2026-12-28 12:05"));
        assert!(state.of("monday-sales", "../bo b").is_none() && state.of("monday-sales", "ana@example.com").is_some());
        assert!(due(&fewer, &state, t("2026-12-28 12:05")).is_empty());
    }

    #[test]
    fn a_condition_is_read_on_the_rows_and_never_guessed() {
        let column = |name: &str| Column { name: name.into(), label: name.into(), ty: ColumnType::Decimal };
        let table = |rows: Vec<Vec<serde_json::Value>>| vec![Table { id: "v-kpi".into(), title: "Margin".into(), columns: vec![column("region"), column("margin")], rows }];
        let c = parse(TWO).unwrap()[1].when.clone().unwrap();
        let row = |m: serde_json::Value| vec![serde_json::json!("South"), m];
        assert!(!c.holds(&table(vec![row(0.2.into()), row(serde_json::Value::Null)])).unwrap(), "no value is not a low one");
        assert!(c.holds(&table(vec![row(0.2.into()), row("0.05".into())])).unwrap(), "any row");
        assert!(!c.holds(&table(vec![])).unwrap());
        assert!(c.holds(&[]).unwrap_err().contains("v-kpi"));
        let low = table(vec![row(0.05.into())]);
        let titled = |title: &str, n: usize| (0..n).map(|i| Table { id: format!("v{i}"), title: title.into(), ..low[0].clone() }).collect::<Vec<_>>();
        let by_title = Condition { visual: Some("margin".into()), ..c.clone() };
        assert!(by_title.holds(&titled("Margin", 1)).unwrap(), "a visual by its title");
        assert!(by_title.holds(&titled("Margin", 2)).unwrap_err().contains("v0 (Margin), v1 (Margin)"));
        let other = Condition { field: "profit".into(), ..c.clone() };
        assert!(other.holds(&table(vec![row(0.2.into())])).unwrap_err().contains("region, margin"));
        let between = Condition { above: Some(0.0), visual: None, ..c };
        assert!(between.holds(&table(vec![row(0.05.into())])).unwrap() && !between.holds(&table(vec![row((-1.0).into())])).unwrap());
    }

    #[test]
    fn the_state_is_kept_whole() {
        let root = std::env::temp_dir().join(format!("prc-subscribe-{}", std::process::id()));
        assert_eq!(State::read(&root).unwrap(), State::default());
        let mut state = State::default();
        state.set("a", "ana", Last { slot: "2026-12-24 07:30".into(), held: true, outcome: "delivered".into() });
        state.write(&root).unwrap();
        assert_eq!(State::read(&root).unwrap(), state);
        std::fs::write(root.join(STATE_FILE), "{").unwrap();
        assert!(state.write(&root).unwrap_err().contains("cannot be read"), "a broken file is not written over");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
