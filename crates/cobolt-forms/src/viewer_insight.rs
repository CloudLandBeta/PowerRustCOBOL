// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
//! The Viewer's `insight:` sources (spec 117 §11.2, T38).
//!
//! A Viewer whose `Source` is `insight:<name>[@Live | @<version>][#<page>]` shows a Visual
//! Insight instead of a document. This module is the reference's grammar, the files a reference
//! names in a project, and what each `Layout` shows for an insight. The designer's paint
//! (`paint.rs`) shows the draft. A running form (T39) opens the published version the reference
//! resolves to, verified against its `SHA256SUMS` first ([`open_version`]), and the members a
//! Viewer gains for an insight are listed here for every host; the hosts run the insight player on
//! the verified version from T40.
//!
//! The Viewer stays *not a browser* for every other source: nothing here makes a `.html` file or
//! a web address run a script.

use std::fmt;

/// The scheme that makes a `Source` an insight, compared without regard to case.
pub const SCHEME: &str = "insight:";

/// Which version of an insight a reference asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightPin {
    /// No `@`, or `@Live`: the version the live pointer names when the form runs.
    Live,
    /// `@<n>`: that published version, whatever is live.
    Version(u32),
}

/// A parsed `insight:` reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightRef {
    /// The insight's id: its folder under `insights/`.
    pub name: String,
    pub pin: InsightPin,
    /// The page's id after `#`, or `None` for the insight's first page.
    pub page: Option<String>,
}

/// Why a reference cannot be read. [`fmt::Display`] is the reason `LastError` and Check give.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsightRefError {
    NoName,
    BadName(String),
    BadVersion(String),
    NoPage,
    BadPage(String),
    Order,
}

const FORM: &str = "insight:<name>[@Live | @<version>][#<page>]";

impl fmt::Display for InsightRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoName => write!(f, "an insight reference names an insight: {FORM}"),
            Self::BadName(n) => write!(
                f,
                "\"{n}\" is not an insight's id: an id is lower-case letters, digits and single hyphens, as its folder under insights/ is named"
            ),
            Self::BadVersion(v) => write!(
                f,
                "\"@{v}\" is not a version: write @Live, or @ and a published version's number (1, 2, …)"
            ),
            Self::NoPage => write!(f, "\"#\" is followed by a page's id: {FORM}"),
            Self::BadPage(p) => write!(
                f,
                "\"{p}\" is not a page's id: a page id is letters, digits, hyphens and underscores"
            ),
            Self::Order => write!(f, "the version comes before the page: {FORM}"),
        }
    }
}

impl std::error::Error for InsightRefError {}

/// Is `source` an insight reference at all (well formed or not)? A Viewer treats such a source
/// as an insight and never as a file or a web address.
pub fn is_insight_source(source: &str) -> bool {
    let s = source.trim();
    s.len() >= SCHEME.len() && s[..SCHEME.len()].eq_ignore_ascii_case(SCHEME)
}

/// `None` when `source` is not an insight reference; otherwise the reference or why it is wrong.
pub fn insight_reference(source: &str) -> Option<Result<InsightRef, InsightRefError>> {
    if !is_insight_source(source) {
        return None;
    }
    Some(parse(&source.trim()[SCHEME.len()..]))
}

fn parse(rest: &str) -> Result<InsightRef, InsightRefError> {
    let (head, page) = match rest.split_once('#') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    if page.is_some_and(|p| p.contains('@')) {
        return Err(InsightRefError::Order);
    }
    let (name, version) = match head.split_once('@') {
        Some((n, v)) => (n, Some(v)),
        None => (head, None),
    };
    if name.is_empty() {
        return Err(InsightRefError::NoName);
    }
    if !is_id(name) {
        return Err(InsightRefError::BadName(name.to_string()));
    }
    let pin = match version {
        None => InsightPin::Live,
        Some(v) if v.eq_ignore_ascii_case("live") => InsightPin::Live,
        Some(v) => match v.parse::<u32>() {
            Ok(n) if n > 0 && v.bytes().all(|b| b.is_ascii_digit()) => InsightPin::Version(n),
            _ => return Err(InsightRefError::BadVersion(v.to_string())),
        },
    };
    let page = match page {
        None => None,
        Some("") => return Err(InsightRefError::NoPage),
        Some(p) if !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => {
            return Err(InsightRefError::BadPage(p.to_string()))
        }
        Some(p) => Some(p.to_string()),
    };
    Ok(InsightRef { name: name.to_string(), pin, page })
}

/// An insight's id, as New Insight makes it from a name: lower-case letters and digits, runs of
/// anything else as one `-`, neither first nor last.
fn is_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && !s.contains("--")
}

impl InsightRef {
    /// The insight's folder, relative to the project.
    pub fn folder(&self) -> String {
        format!("insights/{}", self.name)
    }

    /// The draft's definition, which the form designer shows (§11.2 *Design time*).
    pub fn draft_file(&self) -> String {
        format!("{}/insight.cins", self.folder())
    }

    /// The folder of published version `number`.
    pub fn version_folder(&self, number: u32) -> String {
        format!("{}/versions/{}", self.folder(), cobolt_insight::version::folder_name(number))
    }

    /// The version a running form shows: the pinned one, or `live` (the live pointer) for `@Live`;
    /// `None` when nothing is live.
    pub fn version_to_show(&self, live: Option<u32>) -> Option<u32> {
        match self.pin {
            InsightPin::Version(n) => Some(n),
            InsightPin::Live => live,
        }
    }

    /// The reference written back in its canonical form.
    pub fn to_source(&self) -> String {
        let mut s = format!("{SCHEME}{}", self.name);
        if let InsightPin::Version(n) = self.pin {
            s.push_str(&format!("@{n}"));
        }
        if let Some(p) = &self.page {
            s.push('#');
            s.push_str(p);
        }
        s
    }
}

/// What a Viewer shows for an insight under each `Layout` (§11.2 *Layouts with an insight*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightLayout {
    /// `Web`: the interactive insight, run by the insight player.
    Interactive,
    /// `Print` and `Page`: paper sheets; a dashboard page as its print layout.
    Paper,
    /// `Raw`: the version's `insight.cins`, read-only.
    Definition,
    /// `Streamed`: not available for an insight; the Viewer raises `onError` with
    /// [`STREAMED_REFUSED`].
    Unavailable,
}

/// `LastError` when a Viewer showing an insight is set to `Streamed`.
pub const STREAMED_REFUSED: &str =
    "Layout Streamed is not available for an insight: use Web (the interactive insight), Print or Page (its paper layout) or Raw (its definition)";

/// The layout a Viewer uses for an insight. An unknown word reads as `Web`, as for a document.
pub fn insight_layout(layout: &str) -> InsightLayout {
    match layout.trim().to_ascii_lowercase().as_str() {
        "print" | "page" => InsightLayout::Paper,
        "raw" => InsightLayout::Definition,
        "streamed" => InsightLayout::Unavailable,
        _ => InsightLayout::Interactive,
    }
}

/// `Web` is the default layout for an insight, while `Page` is a document's. A form writes every
/// property, so a Viewer cannot tell a `Page` left as it was from one chosen; the rule is applied
/// when `Source` changes instead: a Viewer whose `Source` becomes an insight while its `Layout` is
/// `Page` changes to `Web`. A layout set after the source, or saved in the form, is kept.
///
/// Returns the layout to set, or `None` to leave it.
pub fn layout_for_new_source(source: &str, layout: &str) -> Option<&'static str> {
    (is_insight_source(source) && layout.trim().eq_ignore_ascii_case("page")).then_some("Web")
}

// ── The members a Viewer gains for an insight (§11.2, T39) ─────────────────────────────────────

/// The insight settings a view carries: the name after `View1`/`View2` (the unprefixed name is
/// view 1's, as for the Viewer's other view properties) and its default. A form saves them.
pub const SETTINGS: [(&str, &str); 9] = [
    ("InsightFormFactor", "Auto"),
    ("InsightMode", "Interactive"),
    ("InsightIdentity", ""),
    ("InsightAskBar", "false"),
    ("InsightAllowNotes", "false"),
    ("InsightAllowExport", ""),
    ("InsightAllowShare", "false"),
    ("InsightFilters", ""),
    ("InsightBackendConfig", ""),
];

/// The boolean ones among [`SETTINGS`].
pub const BOOL_SETTINGS: [&str; 3] = ["InsightAskBar", "InsightAllowNotes", "InsightAllowShare"];

/// `InsightFormFactor`'s words; `Auto` chooses by the control's width.
pub const FORM_FACTORS: [&str; 5] = ["Auto", "Desktop", "Tablet", "Phone", "Paper"];

/// `InsightMode`'s words; `Kiosk` hides the toolbar and cycles the pages.
pub const MODES: [&str; 3] = ["Interactive", "ReadOnly", "Kiosk"];

/// What a running Viewer reports about the insight it shows, per view (read-only; never saved).
pub const VIEW_RUNTIME: [&str; 2] = ["InsightVersion", "InsightSelection"];

/// What a running Viewer reports for the whole control (read-only; never saved): the sheets of
/// the last print or PDF, and what `onInsightVisualClick` was raised for.
pub const CONTROL_RUNTIME: [&str; 4] = ["PrintedSheets", "ClickedVisual", "ClickedField", "ClickedValue"];

/// The events a Viewer raises for an insight.
pub const EVENTS: [&str; 6] = [
    "onInsightVisualClick",
    "onInsightSelectionChanged",
    "onInsightFilterChanged",
    "onInsightAsked",
    "onInsightVersionChanged",
    "onInsightArchived",
];

/// The formats `InsightExport` writes, as `InsightAllowExport` lists them.
pub const EXPORT_FORMATS: [&str; 6] = ["CSV", "JSON", "XML", "SQL", "PDF", "PNG"];

/// The export format `word` names (any case), or `None`.
pub fn export_format(word: &str) -> Option<&'static str> {
    EXPORT_FORMATS.iter().copied().find(|f| f.eq_ignore_ascii_case(word.trim()))
}

/// Whether `InsightAllowExport` (`allowed`) lets `format` be exported: a list of the formats,
/// separated by commas, semicolons or spaces, or `All`. Empty allows none.
pub fn export_allowed(allowed: &str, format: &str) -> bool {
    allowed
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .any(|w| w.eq_ignore_ascii_case("all") || w.eq_ignore_ascii_case(format))
}

/// An insight a running Viewer shows: the version the reference resolved to and its definition.
#[derive(Debug, Clone)]
pub struct OpenedInsight {
    pub reference: InsightRef,
    /// The version shown, after `@Live` was resolved.
    pub version: u32,
    /// The version's `insight.cins`, as read.
    pub definition: String,
    pub insight: cobolt_insight::model::insight::Insight,
}

/// Why an insight cannot be shown in a running form. [`fmt::Display`] is `LastError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// No `insights/<name>/` folder.
    NoInsight(String),
    /// `state.toml` is missing or not valid.
    NoState(String, String),
    /// Archived or Removed: withdrawn from use.
    Withdrawn(String, cobolt_insight::state::State),
    /// `@Live` and nothing is live.
    NotLive(String),
    /// A pinned version that was never published.
    NoVersion(String, u32),
    /// The version's files do not match its `SHA256SUMS` (A20); the reason names the file.
    Tampered(String, u32, String),
    /// The version's definition cannot be read.
    BadDefinition(String, u32, String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoInsight(n) => write!(f, "this application has no insight \"{n}\": insights/{n}/ does not exist"),
            Self::NoState(n, why) => write!(f, "the insight \"{n}\" cannot be shown: insights/{n}/state.toml {why}"),
            Self::Withdrawn(n, s) => write!(f, "the insight \"{n}\" is {s} and is not shown; reactivate or restore it in the IDE"),
            Self::NotLive(n) => write!(
                f,
                "the insight \"{n}\" has no live version: publish it, or pin a published version with insight:{n}@<version>"
            ),
            Self::NoVersion(n, v) => write!(f, "the insight \"{n}\" has no version {v}: that version was never published"),
            Self::Tampered(n, v, why) => write!(f, "version {v} of the insight \"{n}\" is not shown: {why}"),
            Self::BadDefinition(n, v, why) => write!(f, "version {v} of the insight \"{n}\" cannot be read: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// The insight's record (`state.toml`), resolved as the project's files are (`assets::resolve`).
pub fn read_state(reference: &InsightRef) -> Result<cobolt_insight::state::StateFile, OpenError> {
    let folder = crate::assets::resolve(&reference.folder());
    if !folder.is_dir() {
        return Err(OpenError::NoInsight(reference.name.clone()));
    }
    let text = std::fs::read_to_string(folder.join("state.toml"))
        .map_err(|_| OpenError::NoState(reference.name.clone(), "is missing: the insight was never saved by the IDE".into()))?;
    cobolt_insight::state::StateFile::from_toml(&text)
        .map(|r| r.file)
        .map_err(|e| OpenError::NoState(reference.name.clone(), format!("is not valid: {e}")))
}

/// Whether the insight is withdrawn from use: Archived or Removed.
pub fn withdrawn(state: &cobolt_insight::state::StateFile) -> bool {
    matches!(state.state, cobolt_insight::state::State::Archived | cobolt_insight::state::State::Removed)
}

/// The version `reference` shows when the form runs, from the insight's record: the pinned one, or
/// the one live on Development for `@Live`.
pub fn resolve_version(reference: &InsightRef, state: &cobolt_insight::state::StateFile) -> Result<u32, OpenError> {
    if withdrawn(state) {
        return Err(OpenError::Withdrawn(reference.name.clone(), state.state));
    }
    let live = state.live.get(cobolt_insight::state::DEVELOPMENT).copied();
    let version = reference.version_to_show(live).ok_or_else(|| OpenError::NotLive(reference.name.clone()))?;
    if version > state.last_version {
        return Err(OpenError::NoVersion(reference.name.clone(), version));
    }
    Ok(version)
}

/// Open what a running Viewer shows for `reference`: its record read, the version resolved, the
/// version's files verified against its `SHA256SUMS` before anything is read from them (A20), and
/// its definition read.
pub fn open_version(reference: &InsightRef) -> Result<OpenedInsight, OpenError> {
    let state = read_state(reference)?;
    let version = resolve_version(reference, &state)?;
    let dir = crate::assets::resolve(&reference.version_folder(version));
    if !dir.is_dir() {
        return Err(OpenError::NoVersion(reference.name.clone(), version));
    }
    cobolt_insight::version::verify(&dir).map_err(|e| OpenError::Tampered(reference.name.clone(), version, e.to_string()))?;
    let definition = std::fs::read_to_string(dir.join("insight.cins"))
        .map_err(|e| OpenError::BadDefinition(reference.name.clone(), version, e.to_string()))?;
    let insight = cobolt_insight::model::insight::Insight::from_json(&definition)
        .map_err(|e| OpenError::BadDefinition(reference.name.clone(), version, e.to_string()))?;
    Ok(OpenedInsight { reference: reference.clone(), version, definition, insight })
}

/// The index of the page `id` (or the first page for `None`), or why there is none: the reason
/// lists the pages there are.
pub fn page_index(insight: &cobolt_insight::model::insight::Insight, id: Option<&str>) -> Result<usize, String> {
    match id.map(str::trim) {
        None | Some("") if !insight.pages.is_empty() => Ok(0),
        None | Some("") => Err(format!("the insight \"{}\" has no page", insight.id)),
        Some(p) => insight.pages.iter().position(|g| g.id.eq_ignore_ascii_case(p) || g.name.eq_ignore_ascii_case(p)).ok_or_else(|| {
            let ids: Vec<&str> = insight.pages.iter().map(|g| g.id.as_str()).collect();
            format!("the insight \"{}\" has no page \"{p}\": its pages are {}", insight.id, ids.join(", "))
        }),
    }
}

/// Where the page's Markdown comes from, for its note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// The designer: the draft, and what a running form shows instead.
    Draft(InsightPin),
    /// A running form: this version.
    Version(u32),
}

/// Page `index` of `insight` as the Viewer shows it until a host runs the insight player: under
/// `Web` its name, *page n of N* and its visuals; under `Print` and `Page` the same as a print
/// layout (divergence 30).
pub fn page_markdown(insight: &cobolt_insight::model::insight::Insight, index: usize, paper: bool, shown: Shown) -> String {
    let cell = |s: &str| s.replace('|', "\\|");
    let Some(page) = insight.pages.get(index) else {
        return format!("The insight \"{}\" has no page {}.\n", insight.id, index + 1);
    };
    let total = insight.pages.len();
    let mut md = String::new();
    if paper {
        md.push_str(&format!("# {} — {}\n\n", cell(&insight.name), cell(&page.name)));
        match shown {
            Shown::Draft(pin) => md.push_str(&format!(
                "*Print layout of page {} of {total}, from the draft. A running form prints {}.*\n\n",
                index + 1,
                pin_words(pin)
            )),
            Shown::Version(v) => md.push_str(&format!("*Print layout of page {} of {total}, version {v}.*\n\n", index + 1)),
        }
    } else {
        md.push_str(&format!("# {}\n\n", cell(&insight.name)));
        match shown {
            Shown::Draft(pin) => md.push_str(&format!(
                "**{}** · page {} of {total} · draft\n\n*When the form runs, the insight player draws this page here, interactive, from {}.*\n\n",
                cell(&page.name),
                index + 1,
                pin_words(pin)
            )),
            Shown::Version(v) => md.push_str(&format!("**{}** · page {} of {total} · version {v}\n\n", cell(&page.name), index + 1)),
        }
    }
    if page.visuals.is_empty() {
        md.push_str("This page has no visual yet.\n");
    } else {
        md.push_str("| Visual | Type | Shows |\n|---|---|---|\n");
        for v in &page.visuals {
            let kind = serde_json::to_value(v.kind).ok().and_then(|k| k.as_str().map(str::to_owned)).unwrap_or_default();
            let shows: Vec<&str> =
                [&v.measure, &v.measure2, &v.measure3, &v.dim, &v.dim2].into_iter().filter_map(|f| f.as_deref()).collect();
            md.push_str(&format!("| {} | {} | {} |\n", cell(&v.title), kind, cell(&shows.join(", "))));
        }
    }
    md
}

fn pin_words(pin: InsightPin) -> String {
    match pin {
        InsightPin::Live => "the live version".to_string(),
        InsightPin::Version(n) => format!("version {n}"),
    }
}

/// The predicates of an `InsightFilters` text, split at each `AND` that is not inside a quoted
/// value or name.
pub fn split_filters(filters: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let chars: Vec<char> = filters.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None => {
                let starts_word = i == 0 || chars[i - 1].is_whitespace();
                let is_and = chars.len() > i + 3
                    && chars[i..i + 3].iter().zip("and".chars()).all(|(a, b)| a.to_ascii_lowercase() == b)
                    && chars[i + 3].is_whitespace();
                if starts_word && is_and {
                    out.push(cur.trim().to_string());
                    cur.clear();
                    i += 4;
                    continue;
                }
            }
        }
        cur.push(c);
        i += 1;
    }
    out.push(cur.trim().to_string());
    out.retain(|p| !p.is_empty());
    out
}

/// The column a predicate is on: its first name, unquoted (`region` for `region = 'South'`).
fn predicate_field(predicate: &str) -> String {
    let p = predicate.trim();
    if let Some(rest) = p.strip_prefix('"') {
        let mut name = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    name.push('"');
                    chars.next();
                    continue;
                }
                break;
            }
            name.push(c);
        }
        return name;
    }
    p.split(|c: char| c.is_whitespace() || "=<>!(".contains(c)).next().unwrap_or("").to_string()
}

/// `InsightSetFilter(field, value)`: the filters `filters` with `field = value` in place of any
/// filter already on `field`, as a slicer replaces its value. The predicate is built from the
/// name and the value, never by pasting them into SQL: the name is quoted when it is not a plain
/// word, and the value is a number when it reads as one, otherwise a quoted text.
pub fn set_filter(filters: &str, field: &str, value: &str) -> Result<String, String> {
    use cobolt_insight::sql::{ColumnRef, Literal, Predicate};
    let field = field.trim();
    if field.is_empty() {
        return Err("InsightSetFilter names a field: InsightSetFilter(field, value)".into());
    }
    let value = value.trim();
    let number = !value.is_empty()
        && value.strip_prefix('-').unwrap_or(value).chars().all(|c| c.is_ascii_digit() || c == '.')
        && value.matches('.').count() <= 1
        && value.strip_prefix('-').unwrap_or(value).starts_with(|c: char| c.is_ascii_digit());
    let literal = if number { Literal::Number(value.to_string()) } else { Literal::Text(value.to_string()) };
    let predicate = Predicate::Eq(ColumnRef { qualifier: None, name: field.to_string() }, literal).to_string();
    let mut kept: Vec<String> =
        split_filters(filters).into_iter().filter(|p| !predicate_field(p).eq_ignore_ascii_case(field)).collect();
    kept.push(predicate);
    Ok(kept.join(" AND "))
}

/// `LastError` for `InsightAsk` in this version.
pub const ASK_LATER: &str =
    "InsightAsk is not available in this version: asking an insight in words comes with Generative BI, in a later version";
/// `LastError` for `InsightAsk` while the ask bar is off.
pub const ASK_BAR_OFF: &str = "InsightAsk needs the ask bar: set InsightAskBar to true first";
/// `LastError` for `InsightExport` until a host runs the insight player and its backend (T40).
pub const EXPORT_NEEDS_PLAYER: &str =
    "InsightExport needs the insight player and its backend, which this version of the Viewer does not run yet; SaveAsPdf writes the current page";
/// `LastError` for `SaveAs` on an insight (§11.2).
pub const SAVE_AS_REFUSED: &str =
    "SaveAs has no original bytes to write for an insight: use SaveAsPdf for the current page, or InsightExport for its data";
/// `LastError` for an insight method while the Viewer shows no insight.
pub const NO_INSIGHT: &str = "the Viewer is not showing an insight: set Source to insight:<name> first";

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> InsightRef {
        insight_reference(s).expect("an insight source").unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn err(s: &str) -> String {
        match insight_reference(s).expect("an insight source") {
            Ok(r) => panic!("{s} was accepted as {r:?}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn every_form_of_the_reference_is_read() {
        let r = ok("insight:sales-performance-2026");
        assert_eq!((r.name.as_str(), r.pin, r.page.as_deref()), ("sales-performance-2026", InsightPin::Live, None));
        let r = ok("insight:sales-performance-2026#overview");
        assert_eq!((r.pin, r.page.as_deref()), (InsightPin::Live, Some("overview")));
        let r = ok("insight:customer-invoices@4#invoice");
        assert_eq!((r.name.as_str(), r.pin, r.page.as_deref()), ("customer-invoices", InsightPin::Version(4), Some("invoice")));
        assert_eq!(ok("insight:a@Live").pin, InsightPin::Live);
        assert_eq!(ok("insight:a@live#p_1").pin, InsightPin::Live);
        assert_eq!(ok("insight:a@12").pin, InsightPin::Version(12));
        // The scheme in any case, and the spaces round the property's text.
        assert_eq!(ok("  INSIGHT:sales@2  ").pin, InsightPin::Version(2));
        // Canonical form.
        assert_eq!(ok("Insight:sales@Live#overview").to_source(), "insight:sales#overview");
        assert_eq!(ok("insight:sales@3").to_source(), "insight:sales@3");
    }

    #[test]
    fn a_bad_reference_is_refused_with_its_reason() {
        let cases = [
            ("insight:", "names an insight"),
            ("insight:@3", "names an insight"),
            ("insight:Sales", "\"Sales\" is not an insight's id"),
            ("insight:sales report", "\"sales report\" is not an insight's id"),
            ("insight:-sales", "is not an insight's id"),
            ("insight:sales--q1", "is not an insight's id"),
            ("insight:../secrets", "is not an insight's id"),
            ("insight:sales@", "\"@\" is not a version"),
            ("insight:sales@0", "\"@0\" is not a version"),
            ("insight:sales@v3", "\"@v3\" is not a version"),
            ("insight:sales@+3", "\"@+3\" is not a version"),
            ("insight:sales@3@4", "\"@3@4\" is not a version"),
            ("insight:sales#", "followed by a page's id"),
            ("insight:sales#over view", "is not a page's id"),
            ("insight:sales#overview@3", "the version comes before the page"),
        ];
        for (source, reason) in cases {
            let got = err(source);
            println!("{source:<28} → {got}");
            assert!(got.contains(reason), "{source}: {got}");
        }
    }

    #[test]
    fn only_an_insight_scheme_is_an_insight() {
        for s in ["report.md", "https://example.com/insight:sales", "insights/sales/insight.cins", "", "insight"] {
            assert!(insight_reference(s).is_none(), "{s}");
        }
    }

    #[test]
    fn the_files_a_reference_names() {
        let r = ok("insight:sales@3#overview");
        assert_eq!(r.draft_file(), "insights/sales/insight.cins");
        assert_eq!(r.version_folder(3), "insights/sales/versions/v0003");
        assert_eq!(r.version_to_show(Some(5)), Some(3), "a pinned version, whatever is live");
        let live = ok("insight:sales");
        assert_eq!(live.version_to_show(Some(5)), Some(5));
        assert_eq!(live.version_to_show(None), None, "nothing is live");
    }

    #[test]
    fn what_each_layout_shows_for_an_insight() {
        assert_eq!(insight_layout("Web"), InsightLayout::Interactive);
        assert_eq!(insight_layout("Print"), InsightLayout::Paper);
        assert_eq!(insight_layout("page"), InsightLayout::Paper);
        assert_eq!(insight_layout("Raw"), InsightLayout::Definition);
        assert_eq!(insight_layout("Streamed"), InsightLayout::Unavailable);
        assert_eq!(insight_layout("cards?"), InsightLayout::Interactive);
        assert!(STREAMED_REFUSED.contains("Streamed is not available"));
        // Web is the default for an insight: Page (a document's default) becomes Web when the source becomes an insight.
        assert_eq!(layout_for_new_source("insight:sales", "Page"), Some("Web"));
        assert_eq!(layout_for_new_source("insight:sales", "Print"), None, "a layout chosen is kept");
        assert_eq!(layout_for_new_source("insight:sales", "Raw"), None);
        assert_eq!(layout_for_new_source("report.md", "Page"), None, "a document keeps its default");
    }

    #[test]
    fn a_filter_replaces_the_one_on_its_field_and_is_built_not_pasted() {
        let f = set_filter("", "region", "South").unwrap();
        assert_eq!(f, "region = 'South'");
        let f = set_filter(&f, "channel", "Web").unwrap();
        assert_eq!(f, "region = 'South' AND channel = 'Web'");
        // A slicer has one value: setting the field again replaces it, whatever its case.
        let f = set_filter(&f, "REGION", "North").unwrap();
        assert_eq!(f, "channel = 'Web' AND REGION = 'North'");
        // A number reads as one; a quote in a value stays inside the literal; a name that is not a
        // plain word is quoted, so nothing the program passes becomes SQL of its own.
        assert_eq!(set_filter("", "year", "2026").unwrap(), "year = 2026");
        let hostile = set_filter("", "region", "x' OR '1'='1").unwrap();
        println!("hostile value  → {hostile}");
        assert_eq!(hostile, "region = 'x'' OR ''1''=''1'");
        let hostile = set_filter("", "region = 1 OR 1", "a").unwrap();
        println!("hostile field  → {hostile}");
        assert_eq!(hostile, "\"region = 1 OR 1\" = 'a'");
        assert!(set_filter("", "  ", "a").unwrap_err().contains("names a field"));
        // An AND inside a quoted value does not split it, and the predicate on another field is kept.
        let f = "note = 'salt AND pepper' AND region = 'South'";
        assert_eq!(split_filters(f), vec!["note = 'salt AND pepper'", "region = 'South'"]);
        assert_eq!(set_filter(f, "region", "East").unwrap(), "note = 'salt AND pepper' AND region = 'East'");
        assert_eq!(split_filters("brand = 'Ândago' and region = 'Sul'"), vec!["brand = 'Ândago'", "region = 'Sul'"]);
    }

    #[test]
    fn export_is_allowed_by_its_list() {
        assert!(!export_allowed("", "CSV"), "empty allows none");
        assert!(export_allowed("CSV,JSON", "csv"));
        assert!(!export_allowed("CSV,JSON", "PDF"));
        assert!(export_allowed("csv; pdf png", "PNG"));
        assert!(export_allowed("All", "XML"));
        assert_eq!(export_format(" json "), Some("JSON"));
        assert_eq!(export_format("xlsx"), None);
        for (name, _) in SETTINGS {
            assert!(name.starts_with("Insight"), "{name}");
        }
    }
}
