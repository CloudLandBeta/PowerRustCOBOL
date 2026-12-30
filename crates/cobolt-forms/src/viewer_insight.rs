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
    /// What it gives the insight's parameters after `?` ([`cobolt_insight::parameters`]).
    pub params: Given,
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

const FORM: &str = "insight:<name>[@Live | @<version>][?<parameter>=<value>&…][#<page>]";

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
            Self::Order => write!(f, "the version comes first, then the parameters, then the page: {FORM}"),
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

/// Does COBOL text quote an `insight:` source (`"insight:…"` or `'insight:…'`, in any case)?
pub fn code_names_an_insight(code: &str) -> bool {
    let code = code.to_ascii_lowercase();
    code.contains("\"insight:") || code.contains("'insight:")
}

/// Does any code of `form` (its controls' and its own event handlers, its procedures, its
/// WORKING-STORAGE) quote an `insight:` source? A handler may show an insight the designer did not.
pub fn form_code_names_an_insight(form: &crate::model::Form) -> bool {
    fn controls(cs: &[crate::model::Control]) -> bool {
        cs.iter().any(|c| c.events.iter().any(|e| code_names_an_insight(&e.code)) || controls(&c.children))
    }
    code_names_an_insight(&form.user_ws_source)
        || form.user_procedures.iter().any(|p| code_names_an_insight(&p.code))
        || form.form_events.iter().any(|e| code_names_an_insight(&e.code))
        || controls(&form.controls)
}

/// The scheme a Mobile application's web view frames an insight's page from (spec 117 M12): the page's own files, which
/// the mobile shell answers for the page's opaque origin (`cobolt_mobile_shell::INSIGHT_SCHEME`).
pub const MOBILE_FRAME_SCHEME: &str = "prc-insight";

/// The origins of [`MOBILE_FRAME_SCHEME`], iOS's and Android's, for the application's `frame-src`.
pub const MOBILE_FRAME_ORIGINS: [&str; 2] = ["prc-insight://localhost", "http://prc-insight.localhost"];

/// The address a page of the application frames an insight's page `path` (`insights/<id>/vNNNN/index.html`) from, the
/// application's own page being at `protocol` (`tauri:`) and `host`: in a Mobile application, [`MOBILE_FRAME_SCHEME`]'s;
/// anywhere else (a site, the Preview), `path` as it is.
pub fn frame_address(protocol: &str, host: &str, path: &str) -> String {
    let file = path.strip_prefix("insights/").unwrap_or(path);
    match (protocol, host) {
        ("tauri:", "localhost") => format!("{MOBILE_FRAME_SCHEME}://localhost/{file}"),
        ("http:" | "https:", "tauri.localhost") => format!("{protocol}//{MOBILE_FRAME_SCHEME}.localhost/{file}"),
        _ => path.to_string(),
    }
}

/// The insights a text of the project (a form file, a COBOL source) names in `insight:` references, each with the version
/// it pins; `None` for a reference the program completes at run time (`"insight:"` followed by a data item).
pub fn insights_named(text: &str) -> Vec<Option<(String, InsightPin)>> {
    let lower = text.to_ascii_lowercase();
    lower
        .match_indices(SCHEME)
        .filter(|(at, _)| !lower[..*at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .map(|(at, _)| {
            let end = text[at..].find(|c: char| c == '"' || c == '\'' || c == '<' || c == '&' || c.is_whitespace()).map_or(text.len(), |n| at + n);
            insight_reference(&text[at..end]).and_then(Result::ok).map(|r| (r.name, r.pin))
        })
        .collect()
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
    if page.is_some_and(|p| p.contains(['@', '?'])) {
        return Err(InsightRefError::Order);
    }
    let (head, params) = match head.split_once('?') {
        Some((h, q)) => (h, parameters::from_query(q)),
        None => (head, Given::new()),
    };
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
    Ok(InsightRef { name: name.to_string(), pin, page, params })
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
        if !self.params.is_empty() {
            s.push('?');
            s.push_str(&parameters::to_query(&self.params));
        }
        if let Some(p) = &self.page {
            s.push('#');
            s.push_str(p);
        }
        s
    }
}

/// The `Source` a Viewer gets when the designer's *Insight* row picks insight `id` (T49): the source as it is
/// when it already names that insight, with its version and page; otherwise `insight:<id>`, at the live version and
/// the first page, since a pinned version or a page of another insight need not exist in this one.
pub fn source_for_insight(current: &str, id: &str) -> String {
    match insight_reference(current) {
        Some(Ok(r)) if r.name == id => r.to_source(),
        _ => format!("{SCHEME}{id}"),
    }
}

/// The `Source` with the page the insight opens at set to `page`, or cleared for the first page (T49), its
/// insight and version kept. `None` when `current` is not a well-formed insight reference.
pub fn source_with_page(current: &str, page: Option<&str>) -> Option<String> {
    let mut r = insight_reference(current)?.ok()?;
    r.page = page.map(str::to_owned);
    Some(r.to_source())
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

/// What a Viewer shows for an insight under `layout` with `InsightFormFactor` = `form_factor`:
/// `Paper` shows the page's print layout whatever the layout, as `Print` does; any other form
/// factor leaves the layout as it is. The player runs for the interactive and the paper views ([`PageView::shown`]).
pub fn shown_layout(layout: &str, form_factor: &str) -> InsightLayout {
    if form_factor.trim().eq_ignore_ascii_case("paper") {
        InsightLayout::Paper
    } else {
        insight_layout(layout)
    }
}

/// How a view's insight page is laid out and used, as the host tells the page (spec 117 §11.2):
/// `InsightFormFactor` (`Auto` lays out by the Viewer's own width; `Desktop`, `Tablet` or `Phone`
/// forces that layout, and `Paper` shows the page as the sheets it prints on) and `InsightMode` (`Interactive`; `ReadOnly`, where selecting does nothing;
/// `Kiosk`, which hides the toolbar and shows the next page every [`KIOSK_PAGE_SECONDS`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageView {
    /// `desktop`, `tablet`, `phone` or `paper`, or empty for `Auto`.
    pub form_factor: String,
    /// `interactive`, `readonly` or `kiosk`.
    pub mode: String,
    /// `InsightAllowNotes`: the page shows the insight's notes, when the insight takes them (M10).
    pub notes: bool,
    /// `InsightAskBar`: the page offers the bar to ask in words, when the insight takes questions (M10).
    pub ask: bool,
    /// `InsightAllowExport`, as the page is told it: the formats of data its **Export** button offers, and
    /// [`EXPORT_BY_INSIGHT`] when the insight's own list decides.
    pub export: Vec<&'static str>,
    /// What the insight's parameters are given as the page starts: by the `Source`, and in a browser by the application's
    /// own address.
    pub params: Given,
}

/// What the address of a web page gives an insight's parameters: its query (`?region=North`). What the application's own
/// page reads there (`pr-form`) is no parameter's name.
pub fn params_of_address(search: &str) -> Given {
    parameters::from_query(search)
}

/// How long a `Kiosk` view shows each page before the next, in seconds; a click, a drag or a chip
/// starts the wait again, so a person reading a page is not moved on.
pub const KIOSK_PAGE_SECONDS: u32 = 30;

impl PageView {
    /// The view of `InsightFormFactor` and `InsightMode` as a form holds them: an unknown word is the
    /// default (`Auto`, `Interactive`), as the IDE's lists offer only the known ones.
    pub fn of(form_factor: &str, mode: &str) -> PageView {
        let ff = match form_factor.trim().to_ascii_lowercase().as_str() {
            f @ ("desktop" | "tablet" | "phone" | "paper") => f.to_string(),
            _ => String::new(),
        };
        let mode = match mode.trim().to_ascii_lowercase().as_str() {
            m @ ("readonly" | "kiosk") => m.to_string(),
            _ => "interactive".to_string(),
        };
        PageView { form_factor: ff, mode, notes: false, ask: false, export: Vec::new(), params: Given::new() }
    }

    /// The same, with `InsightAllowNotes` as the form says it: the page shows the insight's notes.
    pub fn with_notes(self, allowed: &str) -> PageView {
        PageView { notes: allowed.trim().eq_ignore_ascii_case("true"), ..self }
    }

    /// The same, with `InsightAskBar` as the form says it: the page offers to ask in words.
    pub fn with_ask(self, allowed: &str) -> PageView {
        PageView { ask: truthy(allowed), ..self }
    }

    /// The same, with what gives the insight's parameters: the `Source` shown, over the page's address (`outer`).
    pub fn with_params(self, source: &str, outer: Given) -> PageView {
        let own = insight_reference(source).and_then(Result::ok).map(|r| r.params).unwrap_or_default();
        PageView { params: parameters::over(outer, own), ..self }
    }

    /// The same, with `InsightAllowExport` as the form says it: what the page's own **Export** button offers.
    pub fn with_export(self, allowed: &str) -> PageView {
        let mut export: Vec<_> = cobolt_insight::export::Format::NAMES.into_iter().filter(|f| export_allowed(allowed, f)).collect();
        if export_by_insight(allowed) {
            export.push(EXPORT_BY_INSIGHT);
        }
        PageView { export, ..self }
    }

    /// The view of a Viewer's `Layout`, `InsightFormFactor` and `InsightMode`: the paper layouts are the page's own
    /// sheets. `None` when the Viewer paints the view itself and no page runs (`Raw`, the definition).
    pub fn shown(layout: &str, form_factor: &str, mode: &str) -> Option<PageView> {
        match shown_layout(layout, form_factor) {
            InsightLayout::Interactive => Some(PageView::of(form_factor, mode)),
            InsightLayout::Paper => Some(PageView::of("Paper", mode)),
            InsightLayout::Definition | InsightLayout::Unavailable => None,
        }
    }

    /// Whether the Viewer's toolbar is hidden (`Kiosk`).
    pub fn hides_toolbar(&self) -> bool {
        self.mode == "kiosk"
    }
}

/// Whether a view's `InsightMode` is `Kiosk`: its toolbar is hidden.
pub fn is_kiosk(mode: &str) -> bool {
    mode.trim().eq_ignore_ascii_case("kiosk")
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

/// A view's insight setting (`InsightMode`, `InsightFormFactor`, …): `View1…`/`View2…`, with the
/// unprefixed name reaching view 1 while the per-view value is still its default (the Viewer's
/// alias rule, as for `Zoom`).
pub fn view_setting(ctrl: &crate::Control, name: &str, view: usize) -> String {
    view_setting_with(|n| ctrl.get_prop(n).map(|v| v.as_str().to_owned()).unwrap_or_default(), name, view)
}

/// [`view_setting`] over any host's properties (`get` answers a property's text, empty when unset): the browser's
/// player reads its form tree with it (T61).
pub fn view_setting_with(get: impl Fn(&str) -> String, name: &str, view: usize) -> String {
    let default = SETTINGS.iter().find(|(n, _)| *n == name).map_or("", |(_, d)| *d);
    let read = |n: &str| Some(get(n).trim().to_owned()).filter(|s| !s.is_empty());
    let own = read(&crate::viewer::view_prop(name, view));
    match own {
        Some(v) if view > 0 || !v.eq_ignore_ascii_case(default) => v,
        _ if view == 0 => read(name).or(own).unwrap_or_else(|| default.to_owned()),
        _ => own.unwrap_or_else(|| default.to_owned()),
    }
}

/// `InsightFormFactor`'s words; `Auto` chooses by the control's width.
pub const FORM_FACTORS: [&str; 5] = ["Auto", "Desktop", "Tablet", "Phone", "Paper"];

/// `InsightMode`'s words; `Kiosk` hides the toolbar and cycles the pages ([`KIOSK_PAGE_SECONDS`]).
pub const MODES: [&str; 3] = ["Interactive", "ReadOnly", "Kiosk"];

/// What a running Viewer reports about the insight it shows, per view (read-only; never saved).
pub const VIEW_RUNTIME: [&str; 2] = ["InsightVersion", "InsightSelection"];

/// What a running Viewer reports for the whole control (read-only; never saved): the sheets of
/// the last print or PDF, and what `onInsightVisualClick` and `onInsightAsked` were raised for.
pub const CONTROL_RUNTIME: [&str; 6] = ["PrintedSheets", "ClickedVisual", "ClickedField", "ClickedValue", "AskedQuestion", "AskedAnswer"];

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

/// Whether `InsightAllowExport` (`allowed`) lets the page's own **Export** button save anything.
pub fn exports(allowed: &str) -> bool {
    !PageView::of("", "").with_export(allowed).export.is_empty()
}

/// The files a page asks a browser host to save, `[{"name", "text"}]`: each a file of data
/// ([`cobolt_insight::export::Format`]), its name a plain one. Anything else in the list is not saved.
pub fn saved_files(json: &str) -> Vec<(String, String)> {
    let plain = |n: &str| {
        !n.starts_with('.') && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) && n.rsplit_once('.').is_some_and(|(_, x)| cobolt_insight::export::Format::named(x).is_some())
    };
    let files: Vec<Value> = serde_json::from_str(json).unwrap_or_default();
    let file = |f: &Value| Some((f.get("name")?.as_str().filter(|n| plain(n))?.to_string(), f.get("text")?.as_str()?.to_string()));
    files.iter().filter_map(file).collect()
}

/// The word of `InsightAllowExport` that allows the formats the insight itself lists (its *Readers can export*).
pub const EXPORT_BY_INSIGHT: &str = "Insight";

/// Whether `InsightAllowExport` (`allowed`) leaves it to the insight.
pub fn export_by_insight(allowed: &str) -> bool {
    allowed.split([',', ';', ' ']).any(|w| w.trim().eq_ignore_ascii_case(EXPORT_BY_INSIGHT))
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
    /// `state.toml` is not valid.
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
        // An insight has no record until it is published, or archived, for the first time.
        .map_err(|_| match reference.pin {
            InsightPin::Live => OpenError::NotLive(reference.name.clone()),
            InsightPin::Version(v) => OpenError::NoVersion(reference.name.clone(), v),
        })?;
    cobolt_insight::state::StateFile::from_toml(&text)
        .map(|r| r.file)
        .map_err(|e| OpenError::NoState(reference.name.clone(), format!("is not valid: {e}")))
}

/// Whether the insight is withdrawn from use: Archived or Removed.
pub fn withdrawn(state: &cobolt_insight::state::StateFile) -> bool {
    matches!(state.state, cobolt_insight::state::State::Archived | cobolt_insight::state::State::Removed)
}

/// What the designer says under the draft it draws: the version a running form shows, or why it would show none; and
/// whether it is the latter.
pub fn draft_note(reference: &InsightRef) -> (String, bool) {
    match read_state(reference).and_then(|state| resolve_version(reference, &state)) {
        Ok(v) => (format!("A sketch of the draft. When the form runs, it shows version {v} here, with its figures."), false),
        Err(OpenError::NotLive(_)) => {
            ("Not published yet, so a running form cannot show it: right-click the insight in the project tree and choose Publish.".into(), true)
        }
        Err(e) => (format!("A running form cannot show it: {e}."), true),
    }
}

/// What a running form's Viewer says in place of an insight it does not show; empty while the insight only has to open.
pub fn running_note(reference: &Result<InsightRef, InsightRefError>, last_error: &str) -> String {
    let why = match reference {
        Err(e) => e.to_string(),
        Ok(r) => match read_state(r).and_then(|state| resolve_version(r, &state)) {
            Err(OpenError::NotLive(_)) => {
                return "This insight is not published yet.\n\nPublish it in Visual Insight Studio, or right-click it in the project tree and choose Publish. Then run the form again.".into();
            }
            Err(e) => e.to_string(),
            Ok(_) => last_error.to_owned(),
        },
    };
    if why.is_empty() { why } else { format!("This Viewer cannot show its insight: {why}.") }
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
    if let Some(paper) = &page.paper {
        md.push_str(&paper_markdown(paper));
    } else if page.visuals.is_empty() {
        md.push_str("This page has no visual yet.\n");
    } else {
        md.push_str("| Visual | Type | Shows |\n|---|---|---|\n");
        for v in &page.visuals {
            let kind = serde_json::to_value(v.kind).ok().and_then(|k| k.as_str().map(str::to_owned)).unwrap_or_default();
            let shows: Vec<&str> =
                [&v.measure, &v.measure2, &v.measure3, &v.dim, &v.dim2].into_iter().filter_map(|f| f.as_deref()).chain(v.drill.iter().map(String::as_str)).collect();
            md.push_str(&format!("| {} | {} | {} |\n", cell(&v.title), kind, cell(&shows.join(", "))));
        }
    }
    md
}

/// A paper report page: its sheet, what its rows come from and its bands.
fn paper_markdown(paper: &cobolt_insight::model::Paper) -> String {
    use cobolt_insight::model::{BandKind, Orientation, RowSource, SheetSize};
    let field = |level: usize| paper.groups.get(level).map_or("", |g| g.field.as_str());
    let rows = match &paper.rows {
        RowSource::Query(q) => format!("one row for each of the query {q}"),
        RowSource::Inline(r) => format!("{} rows kept in the page", r.rows.len()),
    };
    let way = match (paper.sheet.size, paper.sheet.orientation) {
        (SheetSize::Custom(_), _) => "",
        (_, Orientation::Portrait) => ", portrait",
        (_, Orientation::Landscape) => ", landscape",
    };
    let mut md = format!("A paper report page: {}{way}, {rows}.\n\n| Band | Elements |\n|---|---|\n", paper.sheet.size.name());
    for b in &paper.bands {
        let kind = match b.kind {
            BandKind::ReportHeader => "Report header".to_owned(),
            BandKind::PageHeader => "Page header".to_owned(),
            BandKind::GroupHeader(l) => format!("Group header: {}", field(l)),
            BandKind::Detail => "Detail".to_owned(),
            BandKind::GroupFooter(l) => format!("Group footer: {}", field(l)),
            BandKind::ReportFooter => "Report footer".to_owned(),
            BandKind::PageFooter => "Page footer".to_owned(),
        };
        md.push_str(&format!("| {} | {} |\n", kind.replace('|', "\\|"), b.elements.len()));
    }
    md
}

fn pin_words(pin: InsightPin) -> String {
    match pin {
        InsightPin::Live => "the live version".to_string(),
        InsightPin::Version(n) => format!("version {n}"),
    }
}

/// The form's filters, read from an `InsightFilters` text: slicers, as a page sends them
/// (`{"slicers":[{"field":"region","values":["South"]}]}`), or none when empty. No SQL: a form
/// names fields and values, and the Backend builds the statement (operator rule 2026-12-11).
pub fn read_filters(text: &str) -> Result<Vec<cobolt_insight::cross::SlicerValues>, String> {
    let f = cobolt_insight::cross::FilterValues::from_json(text)
        .map_err(|e| format!("InsightFilters is not a list of slicers ({e}); write {{\"slicers\":[{{\"field\":\"region\",\"values\":[\"South\"]}}]}}, or use InsightSetFilter"))?;
    if !f.selections.is_empty() || !f.path.is_empty() {
        return Err("InsightFilters holds slicers only: a selection is made on the page, and InsightSelection reports it".into());
    }
    Ok(f.slicers)
}

/// `slicers` as `InsightFilters` holds them: empty for none.
pub fn filters_text(slicers: Vec<cobolt_insight::cross::SlicerValues>) -> String {
    if slicers.is_empty() {
        String::new()
    } else {
        cobolt_insight::cross::FilterValues { slicers, ..Default::default() }.to_json()
    }
}

/// `InsightSetFilter(field, value)`: the filters `filters` with the slicer `field = value` in place
/// of any slicer already on `field` (whatever its case), as a slicer of the filter bar replaces its
/// value. An empty value removes the field's slicer. The field and the value are values, never SQL:
/// the Backend reads them as a slicer and builds the predicate itself.
pub fn set_filter(filters: &str, field: &str, value: &str) -> Result<String, String> {
    let field = field.trim();
    if field.is_empty() {
        return Err("InsightSetFilter names a field: InsightSetFilter(field, value)".into());
    }
    let mut slicers = read_filters(filters)?;
    slicers.retain(|s| !s.field.eq_ignore_ascii_case(field));
    let value = value.trim();
    if !value.is_empty() {
        slicers.push(cobolt_insight::cross::SlicerValues { field: field.to_string(), values: vec![value.to_string()], ..Default::default() });
    }
    Ok(filters_text(slicers))
}

/// `LastError` for `InsightAsk` on an insight that takes no questions, or was published before it did.
pub const ASK_NOT_TAKEN: &str =
    "The insight takes no questions: turn on \"Readers can ask in words\" in the Studio and publish it again";
/// `LastError` for `InsightAsk` while the ask bar is off.
pub const ASK_BAR_OFF: &str = "InsightAsk needs the ask bar: set InsightAskBar to true first";
/// `LastError` for `InsightExport` in a browser, whose program has no files.
pub const EXPORT_IN_BROWSER: &str = "InsightExport writes a file, which a program in a browser cannot do: the reader exports the page with its own Export button, for the formats InsightAllowExport lists";
/// `LastError` for `SaveAs` on an insight (§11.2).
pub const SAVE_AS_REFUSED: &str =
    "SaveAs has no original bytes to write for an insight: use SaveAsPdf for the current page, or InsightExport for its data";
/// `LastError` for an insight method while the Viewer shows no insight.
pub const NO_INSIGHT: &str = "the Viewer is not showing an insight: set Source to insight:<name> first";

// ── the insight methods (§11.2), on every host ──────────────────────────────────────────────────────
//
// The desktop's interpreter and runner (`cobolt-runtime`'s Viewer door) and the browser's host
// (`cobolt-abi-host`) answer the methods alike from the Viewer's properties: which page the insight
// has, its filters, its selection. Only `InsightRefresh` reads the insight's record again, which each
// host reads from where it is: the project's files, or the site's `live.json`.

/// The insight methods of §11.2, upper case.
pub const METHODS: [&str; 6] = ["INSIGHTGOTOPAGE", "INSIGHTSETFILTER", "INSIGHTCLEARFILTERS", "INSIGHTASK", "INSIGHTEXPORT", "INSIGHTREFRESH"];

/// The pages of the insight a Viewer shows, one `id<TAB>name` per line: a property each host keeps
/// and no program reads.
pub const PAGES_PROP: &str = "_InsightPages";

/// Set once `InsightRefresh` found the insight archived, so `onInsightArchived` is raised once.
pub const ARCHIVED_PROP: &str = "_InsightArchived";

/// Whether the insight shown takes questions in words: as [`PAGES_PROP`], each host keeps it.
pub const TAKES_QUESTIONS_PROP: &str = "_InsightTakesQuestions";

/// The question `InsightAsk` put to the page, until the page says how it ended ([`PageNote::Asked`]).
pub const ASK_PROP: &str = "_InsightAsk";

/// A Viewer as the insight methods see it, on any host.
pub trait InsightSide {
    /// A property, as the program reads it (empty when it has none).
    fn get(&self, prop: &str) -> String;
    /// Write a property as the program's own write would.
    fn set(&mut self, prop: &str, value: String);
    /// Raise one of the control's events.
    fn event(&mut self, name: &str);
}

/// The command the browser's host sends its page for `InsightRefresh` (the player reads `live.json` again).
pub const REFRESH_COMMAND: &str = "insight-refresh";

/// What the host does once [`method`] has answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MethodDone {
    /// Nothing more: the properties and events are the answer.
    Done,
    /// `InsightRefresh` on a Viewer showing an insight: the host reads the insight's record again.
    Refresh,
    /// `InsightExport`, allowed: the host writes the current page at `path`, in one of [`EXPORT_FORMATS`].
    /// `if_listed`: only when the insight itself lists the format ([`EXPORT_BY_INSIGHT`]).
    Export { format: &'static str, path: String, if_listed: bool },
}

fn truthy(s: &str) -> bool {
    let t = s.trim();
    t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes") || t.eq_ignore_ascii_case("on")
}

/// View 1's `name`, under either spelling.
pub fn view1(side: &dyn InsightSide, name: &str) -> String {
    let prefixed = side.get(&format!("View1{name}"));
    if prefixed.is_empty() {
        side.get(name)
    } else {
        prefixed
    }
}

/// Write view 1's `name` under both spellings (`View1<name>` and `<name>`).
pub fn set_view1(side: &mut dyn InsightSide, name: &str, value: String) {
    side.set(&format!("View1{name}"), value.clone());
    side.set(name, value);
}

/// `LastError` and `onError`.
pub fn fail(side: &mut dyn InsightSide, why: impl Into<String>) {
    side.set("LastError", why.into());
    side.event("onError");
}

/// Whether the Viewer is showing an insight that loaded.
pub fn showing(side: &dyn InsightSide) -> bool {
    crate::viewer::ViewerFormat::from_str(&side.get("Format")) == crate::viewer::ViewerFormat::Insight && is_insight_source(&side.get("_LoadedSource"))
}

/// One of the insight methods (`m`, upper case) with the program's arguments: `None` when `m` is not
/// one. A method on a Viewer showing no insight fails with [`NO_INSIGHT`].
pub fn method(side: &mut dyn InsightSide, m: &str, args: &[String]) -> Option<MethodDone> {
    if !METHODS.contains(&m) {
        return None;
    }
    let arg = |i: usize| args.get(i).map(|v| v.trim().to_string()).unwrap_or_default();
    if !showing(side) {
        fail(side, NO_INSIGHT);
        return Some(MethodDone::Done);
    }
    match m {
        "INSIGHTGOTOPAGE" => {
            let wanted = arg(0);
            let pages = side.get(PAGES_PROP);
            let found = pages.lines().position(|l| {
                let (id, name) = l.split_once('\t').unwrap_or((l, ""));
                id.eq_ignore_ascii_case(&wanted) || (!name.is_empty() && name.eq_ignore_ascii_case(&wanted))
            });
            match found {
                Some(i) => set_view1(side, "Page", (i + 1).to_string()),
                None => {
                    let ids: Vec<&str> = pages.lines().map(|l| l.split('\t').next().unwrap_or(l)).collect();
                    fail(side, format!("the insight has no page \"{wanted}\": its pages are {}", ids.join(", ")));
                }
            }
        }
        "INSIGHTSETFILTER" => match set_filter(&view1(side, "InsightFilters"), &arg(0), &arg(1)) {
            Ok(filters) => {
                set_view1(side, "InsightFilters", filters);
                side.event("onInsightFilterChanged");
            }
            Err(why) => fail(side, why),
        },
        "INSIGHTCLEARFILTERS" => {
            let had_filters = !view1(side, "InsightFilters").trim().is_empty();
            let had_selection = !view1(side, "InsightSelection").trim().is_empty();
            if had_filters {
                set_view1(side, "InsightFilters", String::new());
                side.event("onInsightFilterChanged");
            }
            if had_selection {
                set_view1(side, "InsightSelection", String::new());
                side.event("onInsightSelectionChanged");
            }
        }
        "INSIGHTASK" => {
            use cobolt_insight::ask::MAX_QUESTION;
            // One line, as the page's own box takes it.
            let question = arg(0).split_whitespace().collect::<Vec<_>>().join(" ");
            if !truthy(&view_setting_with(|n| side.get(n), "InsightAskBar", 0)) {
                fail(side, ASK_BAR_OFF);
            } else if !truthy(&side.get(TAKES_QUESTIONS_PROP)) {
                fail(side, ASK_NOT_TAKEN);
            } else if question.is_empty() || question.chars().count() > MAX_QUESTION {
                fail(side, format!("InsightAsk takes a question of 1 to {MAX_QUESTION} characters: InsightAsk(text)"));
            } else {
                // The page asks it, so that the reader sees the visual that answers.
                side.set(ASK_PROP, question);
            }
        }
        "INSIGHTEXPORT" => {
            let (word, path) = (arg(0), arg(1));
            match export_format(&word) {
                None => fail(side, format!("InsightExport writes {}; \"{word}\" is not one of them", EXPORT_FORMATS.join(", "))),
                Some(f) if !export_allowed(&view1(side, "InsightAllowExport"), f) && !export_by_insight(&view1(side, "InsightAllowExport")) => {
                    fail(side, format!("InsightAllowExport does not list {f}: add it to the list to allow this export"))
                }
                Some(_) if path.is_empty() => fail(side, "InsightExport names the file to write: InsightExport(format, path)"),
                Some(format) => {
                    let if_listed = !export_allowed(&view1(side, "InsightAllowExport"), format);
                    return Some(MethodDone::Export { format, path, if_listed });
                }
            }
        }
        _ => return Some(MethodDone::Refresh),
    }
    Some(MethodDone::Done)
}

// ── the page's host (T40, T61) ───────────────────────────────────────────────────────────────────
//
// What every host of an insight's page holds alike, the desktop's web view (`cobolt-form-host`) and
// the browser's sandboxed frame (`cobolt-web-player`): the one call a page may make, what its notes
// do to the form, and the view it is told.

use cobolt_insight::cross::FilterValues;
use cobolt_insight::parameters::{self, Given};
use serde_json::Value;

/// How many of one page's calls are at the Backend at a time; the rest wait their turn. The
/// Backend takes 8 calls at a time on one connection by default, and the form's own CALLs share it.
pub const CALLS_AT_ONCE: usize = 4;

/// How long a shown page has to say hello, on every host. Past it the host takes the page down and tells the form
/// ([`no_hello`]): a page that never starts (its `index.html` served as something else, a script that fails before it
/// runs) must not leave the Viewer blank and the form untold.
pub const HELLO_SECONDS: u32 = 20;

/// What `LastError` says of the page of `shown` that did not say hello within [`HELLO_SECONDS`].
pub fn no_hello(shown: &ShownVersion) -> String {
    format!("Version {} of the insight \"{}\" was not shown: its page did not start within {HELLO_SECONDS} seconds", shown.version, shown.insight)
}

/// The insight a web view shows: what every frame the page sends must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownVersion {
    pub insight: String,
    pub version: u32,
}

/// The request a frame carries, once checked: the call to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedCall {
    pub program: String,
    /// The `INSIGHT-QUERY` record's JSON.
    pub record: String,
}

/// Check a frame the page sent (`prInsightHost.call`): a call to `INSIGHT-SERVICE`, returning, with
/// exactly one argument by value, an `INSIGHT-QUERY` of contract 3 for the insight and version
/// shown, and no other field. Anything else is refused, and no call is made.
pub fn checked_frame(frame: &str, shown: &ShownVersion) -> Result<CheckedCall, String> {
    use cobolt_insight::player::{QUERY_CONTRACT, SERVICE};
    let v: Value = serde_json::from_str(frame).map_err(|e| format!("the page sent a frame that is not JSON: {e}"))?;
    let o = v.as_object().ok_or("the page sent a frame that is not an object")?;
    if let Some(k) = o.keys().find(|k| !["program", "args", "returning"].contains(&k.as_str())) {
        return Err(format!("the page's frame has a field {k} that a data request does not have"));
    }
    if o.get("program").and_then(Value::as_str) != Some(SERVICE) {
        return Err(format!("the page may call {SERVICE} only"));
    }
    if o.get("returning") != Some(&Value::Bool(true)) {
        return Err("the page's call must ask for the answer (returning)".into());
    }
    let args = o.get("args").and_then(Value::as_array).ok_or("the page's call has no arguments")?;
    let [arg] = args.as_slice() else { return Err("the page's call must carry exactly one INSIGHT-QUERY".into()) };
    let arg = arg.as_object().ok_or("the page's argument is not an object")?;
    if arg.get("mode").and_then(Value::as_str) != Some("value") || arg.len() != 2 {
        return Err("the page's INSIGHT-QUERY must be passed by value, with nothing else".into());
    }
    let record = arg.get("json").and_then(Value::as_object).ok_or("the page's INSIGHT-QUERY is not a record")?;
    const FIELDS: [&str; 7] = ["IQ-CONTRACT", "IQ-INSIGHT", "IQ-VERSION", "IQ-PAGE", "IQ-VISUAL", "IQ-FILTERS-LEN", "IQ-FILTERS"];
    if let Some(k) = record.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!("the page's INSIGHT-QUERY has a field {k} that contract {QUERY_CONTRACT} does not have"));
    }
    let number = |k: &str| record.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
    let text = |k: &str| record.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("");
    if number("IQ-CONTRACT") != Some(u64::from(QUERY_CONTRACT)) {
        return Err(format!("the page's INSIGHT-QUERY is not contract {QUERY_CONTRACT}"));
    }
    if text("IQ-INSIGHT") != shown.insight {
        return Err(format!("the page asked for the insight {}, while {} is shown", text("IQ-INSIGHT"), shown.insight));
    }
    if text("IQ-VERSION") != shown.version.to_string() {
        return Err(format!("the page asked for version {}, while version {} is shown", text("IQ-VERSION"), shown.version));
    }
    // A page asks for its visuals and for the values its filters offer (spec 124 R12), which names two ids and no
    // more. What only a host asks (the manifest, P13) is no visual's id.
    if text("IQ-VISUAL") == cobolt_insight::service::VALUES_VISUAL {
        cobolt_insight::service::ValuesOf::from_json(text("IQ-FILTERS")).map_err(|e| format!("the page's request for a filter's values was refused: {e}"))?;
        return Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() });
    }
    // The rows of a paper report page (T76): slicers and a number, never a statement.
    if text("IQ-VISUAL") == cobolt_insight::service::ROWS_VISUAL {
        cobolt_insight::service::RowsOf::from_json(text("IQ-FILTERS")).map_err(|e| format!("the page's request for its rows was refused: {e}"))?;
        return Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() });
    }
    // The notes (M10): one of the requests a reader makes. Who writes them is the Backend's to say, from the caller's
    // own identity, and whether the insight takes any, its version's.
    if text("IQ-VISUAL") == cobolt_insight::notes::NOTES_VISUAL {
        cobolt_insight::notes::NotesAsk::from_json(text("IQ-FILTERS")).map_err(|e| format!("the page's request for the notes was refused: {e}"))?;
        return Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() });
    }
    // Asking in words (M10): a question, then the rows of the visual it was answered with. The Backend checks that
    // visual against the version's own queries; what must not leave the window is anything but names and values.
    if text("IQ-VISUAL") == cobolt_insight::ask::ASK_VISUAL {
        cobolt_insight::ask::Question::from_json(text("IQ-FILTERS")).map_err(|e| format!("the page's question was refused: {e}"))?;
        return Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() });
    }
    if text("IQ-VISUAL") == cobolt_insight::ask::ASKED_VISUAL {
        let of: Value = serde_json::from_str(text("IQ-FILTERS")).unwrap_or(Value::Null);
        let known = of.as_object().is_some_and(|o| o.keys().all(|k| k == "plan" || k == "filters") && of["plan"].is_object());
        let filters = of.get("filters").map(Value::to_string).unwrap_or_default();
        if !known || cobolt_insight::cross::FilterValues::from_json(&filters).is_err() {
            return Err("the page's asked visual was refused: it is not a plan and its filters".into());
        }
        return Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() });
    }
    if text("IQ-VISUAL").starts_with('@') {
        return Err(format!("the page asked for {}, which is not a visual", text("IQ-VISUAL")));
    }
    // The filters are values only; the Backend reads them strictly again, and this check is the
    // host's own: what is not values never leaves the window.
    let filters = text("IQ-FILTERS");
    cobolt_insight::cross::FilterValues::from_json(filters).map_err(|e| format!("the page's filters were refused: {e}"))?;
    Ok(CheckedCall { program: SERVICE.to_string(), record: Value::Object(record.clone()).to_string() })
}

// ── the standalone page (T62) ───────────────────────────────────────────────────────────────────────
//
// `/insights/<id>/` on a deployed Web application is the application's own page, started on a form
// the Web Build makes for the insight: one Viewer filling the window, showing the live version. The
// form is never a file of the project (C2).

/// The Viewer of a standalone page's form.
pub const STANDALONE_VIEWER: &str = "VWR-INSIGHT";

/// The name of the form the Web Build makes for the `n`-th insight the project lists (from 1).
pub fn standalone_form_name(n: usize) -> String {
    format!("PR-INSIGHT-{n}")
}

/// The form (`.wcfrm` text) of the standalone page of the insight `id`, named `form` and titled `title`: one
/// responsive form whose only control is a Viewer filling it, with no toolbar, showing `insight:<id>@Live`. The
/// application's theme is the Build's to apply, as for its own forms. `id` must be an insight id.
///
/// The form is `RequiresSignIn`, whatever the insight's model says (operator, 2026-12-18): the Backend reads an
/// insight's data only for a signed-in user. A signed-out reader is sent to the application's own sign-in form and
/// brought back to the insight after `onSignedIn`, so the Backend sees the reader's claims. The page never gets a
/// sign-in of its own.
pub fn standalone_form(form: &str, id: &str, title: &str) -> String {
    assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "not an insight id: {id:?}");
    let attr = |v: &str| v.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Form name=\"{form}\" title=\"{title}\" width=\"1280\" height=\"800\" responsive=\"true\" requires-sign-in=\"true\">\n\
  <Control id=\"{STANDALONE_VIEWER}\" type=\"Viewer\" x=\"0\" y=\"0\" w=\"1280\" h=\"800\">\n\
    <Property name=\"Dock\">Fill</Property>\n\
    <Property name=\"ShowToolbar\">false</Property>\n\
    <Property name=\"AccessibleLabel\">{title}</Property>\n\
    <Property name=\"Source\">{SCHEME}{id}@Live</Property>\n\
    <Property name=\"InsightAllowNotes\">true</Property>\n\
    <Property name=\"InsightAskBar\">true</Property>\n\
    <Property name=\"InsightAllowExport\">{EXPORT_BY_INSIGHT}</Property>\n\
  </Control>\n\
</Form>\n",
        form = attr(form),
        title = attr(title),
    )
}

/// The Backend call that asks it to vouch for a version's `manifest.json` (spec 117 plan P13): `INSIGHT-SERVICE` with
/// the manifest request ([`cobolt_insight::service::MANIFEST_VISUAL`]) and the SHA-256 of the manifest the web server
/// gave, as a frame like the page's own. A browser host makes it before it shows the page.
pub fn manifest_call(insight: &str, version: u32, sha256: &str) -> String {
    use cobolt_insight::player::{QUERY_CONTRACT, SERVICE};
    let filters = serde_json::json!({ "sha256": sha256 }).to_string();
    let record = serde_json::json!({
        "IQ-CONTRACT": QUERY_CONTRACT, "IQ-INSIGHT": insight, "IQ-VERSION": version.to_string(), "IQ-PAGE": "",
        "IQ-VISUAL": cobolt_insight::service::MANIFEST_VISUAL, "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters,
    });
    serde_json::json!({ "program": SERVICE, "args": [{ "mode": "value", "json": record }], "returning": true }).to_string()
}

/// Whether the Backend's answer to [`manifest_call`] (the `INSIGHT-ANSWER` group's JSON) vouches for `sha256`: status
/// `00` and that hash. `Err` says why not, as the Backend said it.
pub fn vouched(returning: &str, sha256: &str) -> Result<(), String> {
    let a: Value = serde_json::from_str(returning).map_err(|_| "the Backend's answer is not an INSIGHT-ANSWER".to_string())?;
    let text = |k: &str| a.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
    if text("IA-STATUS") != "00" {
        let why = text("IA-MESSAGE");
        return Err(if why.is_empty() { format!("the Backend answered {}", text("IA-STATUS")) } else { why });
    }
    let table: Value = serde_json::from_str(&text("IA-JSON")).unwrap_or(Value::Null);
    let hash = table.pointer("/rows/0/0").and_then(Value::as_str).unwrap_or_default();
    if hash.eq_ignore_ascii_case(sha256) {
        Ok(())
    } else {
        Err("the Backend vouched for another manifest".into())
    }
}

/// What the page tells the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageNote {
    /// The page is showing `page` (an id of the insight's pages), from 1 in `number`.
    Page { page: String, number: u32 },
    /// The selection changed: its JSON as `InsightSelection` holds it, empty when cleared.
    Selection(String),
    /// The page is laid out and asking for its data.
    Ready,
    /// A value of a visual was clicked: the visual's id, the field of its axis and the value.
    Click { visual: String, field: String, value: String },
    /// A question in words ended (M10): the title of the visual that answers it, or why the insight has none; `error` when
    /// it could not be asked.
    Asked { question: String, answer: String, error: String },
    /// The page reads its data under these filters ([`AskedWith`]): the page, its slicers and its selections as JSON.
    Rows(String),
}

/// The filters the page being read last asked each of its visuals with: what its reader has set, which `Print` and
/// `SaveAsPdf` print with. It comes from the page's own requests, so a version published by any release tells it.
#[derive(Debug, Default)]
pub struct AskedWith {
    page: String,
    visuals: std::collections::BTreeMap<String, FilterValues>,
    said: Option<PageNote>,
}

impl AskedWith {
    /// What `call` says of the page, when that is not what it said before. `None` too for a request that is not for data
    /// of the page, and for the later parts of the same rows.
    pub fn note(&mut self, call: &CheckedCall) -> Option<PageNote> {
        let record: Value = serde_json::from_str(&call.record).ok()?;
        let text = |k: &str| record.get(k).and_then(Value::as_str).unwrap_or_default().trim();
        let (page, visual) = (text("IQ-PAGE"), text("IQ-VISUAL"));
        let with = if visual == cobolt_insight::service::ROWS_VISUAL {
            let rows = cobolt_insight::service::RowsOf::from_json(text("IQ-FILTERS")).ok().filter(|r| r.from == 0)?;
            FilterValues { slicers: rows.slicers, ..FilterValues::default() }
        } else if visual.starts_with('@') {
            return None;
        } else {
            FilterValues::from_json(text("IQ-FILTERS")).ok()?
        };
        if self.page != page {
            *self = AskedWith { page: page.to_owned(), ..AskedWith::default() };
        }
        self.visuals.insert(visual.to_owned(), with);
        // A filter reaches only the visuals that have its field: the page's are those of all of them.
        let mut all = FilterValues::default();
        for f in self.visuals.values() {
            all.slicers.extend(f.slicers.iter().filter(|s| !all.slicers.iter().any(|a| a.field == s.field)).cloned().collect::<Vec<_>>());
            all.selections.extend(f.selections.iter().filter(|s| !all.selections.iter().any(|a| a.visual == s.visual && a.field == s.field)).cloned().collect::<Vec<_>>());
        }
        let mut noted = serde_json::json!({ "page": page, "slicers": all.slicers, "selections": all.selections });
        // Where the reader went down to in each visual ([`cobolt_insight::drill`]).
        let paths: std::collections::BTreeMap<&str, &Vec<String>> = self.visuals.iter().filter(|(_, f)| !f.path.is_empty()).map(|(v, f)| (v.as_str(), &f.path)).collect();
        if !paths.is_empty() {
            noted["paths"] = serde_json::json!(paths);
        }
        let note = PageNote::Rows(noted.to_string());
        (self.said.as_ref() != Some(&note)).then(|| {
            self.said = Some(note.clone());
            note
        })
    }
}

/// The Viewer's own note of [`PageNote::Rows`].
pub const PRINTED_ROWS: &str = "_InsightRows";

/// Takes the visuals of the page `page` of `doc` down to the levels its reader sees, from the same note as
/// [`printed_slicers`].
pub fn go_down(doc: &mut cobolt_insight::player::PlayerDoc, page: &str, noted: &str) {
    let Some(noted) = serde_json::from_str::<Value>(noted).ok().filter(|v| v["page"] == page) else { return };
    let paths: std::collections::BTreeMap<String, Vec<String>> = serde_json::from_value(noted["paths"].clone()).unwrap_or_default();
    for (visual, path) in paths {
        // A level this version does not have: the visual prints from its top.
        let _ = doc.visual_mut(page, &visual).map(|v| v.go(path));
    }
}

/// The selections the page `page` is shown with, from the same note as [`printed_slicers`]: the values picked on the way
/// down a visual, then those selected.
pub fn printed_selections(doc: &cobolt_insight::player::PlayerDoc, page: &cobolt_insight::model::Page, noted: &str) -> Vec<cobolt_insight::cross::CrossFilter> {
    let noted = serde_json::from_str::<Value>(noted).ok().filter(|v| v["page"] == page.id.as_str());
    let asked: Vec<cobolt_insight::cross::SelectionValues> = noted.and_then(|v| serde_json::from_value(v["selections"].clone()).ok()).unwrap_or_default();
    let mut kept = doc.ways(page);
    kept.extend(doc.selections_of(page, &asked).into_iter().filter(|c| !page.visuals.iter().any(|v| v.id == c.visual && v.came_by().any(|(f, _)| f == c.selection.field))));
    kept
}

/// The slicers the page `page` is shown with: the ones its reader set (`noted`, [`PRINTED_ROWS`]), or before the
/// page asked for its rows, the insight's own defaults on the day `now` begins with, and the form's (`filters`, `InsightFilters`).
pub fn printed_slicers(doc: &cobolt_insight::player::PlayerDoc, page: &str, noted: &str, filters: &str, now: &str) -> Result<Vec<cobolt_insight::cross::Slicer>, String> {
    if let Some(v) = serde_json::from_str::<Value>(noted).ok().filter(|v| v["page"] == page) {
        let asked: Vec<cobolt_insight::cross::SlicerValues> = serde_json::from_value(v["slicers"].clone()).unwrap_or_default();
        return Ok(doc.slicers_of(&asked));
    }
    let form = doc.slicers_of(&read_filters(filters)?);
    let mut all = doc.starting_slicers(now);
    all.retain(|s| !form.iter().any(|f| f.field == s.field));
    all.extend(form);
    Ok(all)
}

/// The document the page of a version runs on: the fields its queries have, by name, and what the reference gives its
/// parameters.
pub fn page_document(opened: &OpenedInsight) -> Result<cobolt_insight::player::PlayerDoc, String> {
    let dir = crate::assets::resolve(&opened.reference.version_folder(opened.version));
    let text = std::fs::read_to_string(dir.join("bundle").join("insight.json")).map_err(|e| format!("version {} of the insight \"{}\" has no page document: {e}", opened.version, opened.insight.id))?;
    let mut doc = cobolt_insight::player::PlayerDoc::from_json(&text).map_err(|e| e.message)?;
    // The page itself said what does not fit, as it opened.
    doc.give(&opened.reference.params);
    Ok(doc)
}

/// Read a note the page posted (`{"note": "page"|"selection"|"click"|"ready", …}`), or `None` for one this
/// host does not know (a later page may say more; it is not an error).
pub fn page_note(body: &Value) -> Option<PageNote> {
    match body.get("note")?.as_str()? {
        "page" => Some(PageNote::Page {
            page: body.get("page")?.as_str()?.to_string(),
            number: u32::try_from(body.get("number")?.as_u64()?).ok()?,
        }),
        "selection" => Some(PageNote::Selection(match body.get("selection") {
            None | Some(Value::Null) => String::new(),
            Some(v) => v.to_string(),
        })),
        "ready" => Some(PageNote::Ready),
        "asked" => {
            let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            Some(PageNote::Asked { question: text("question"), answer: text("answer"), error: text("error") })
        }
        "click" => Some(PageNote::Click {
            visual: body.get("visual")?.as_str()?.to_string(),
            field: body.get("field")?.as_str()?.to_string(),
            value: match body.get("value")? {
                Value::String(s) => s.clone(),
                Value::Null => return None,
                v => v.to_string(),
            },
        }),
        _ => None,
    }
}

/// How the page is laid out and used (`InsightFormFactor`, `InsightMode`), as the page reads it:
/// `InsightAllowNotes`, `InsightAskBar`, `InsightAllowExport`: `{formFactor, mode, kioskSeconds, notes, ask, export}`.
pub fn view_json(view: &PageView) -> String {
    serde_json::json!({
        "formFactor": view.form_factor,
        "mode": view.mode,
        "kioskSeconds": KIOSK_PAGE_SECONDS,
        "notes": view.notes,
        "ask": view.ask,
        "export": view.export,
        "params": view.params,
    })
    .to_string()
}

/// What the host does to a form for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Write a property as the user changing it would.
    Write { ctrl_id: String, prop: String, value: String },
    /// Raise an event on the control.
    Event { ctrl_id: String, event: String },
}

/// The effects of a page's note on the Viewer `ctrl_id`, given the pages of its insight.
pub fn effects_of(note: &PageNote, ctrl_id: &str, pages: &[String]) -> Vec<Effect> {
    let write = |prop: &str, value: String| Effect::Write { ctrl_id: ctrl_id.to_string(), prop: prop.to_string(), value };
    match note {
        PageNote::Ready => Vec::new(),
        PageNote::Page { page, number } => {
            let n = pages.iter().position(|p| p == page).map(|i| i as u32 + 1).unwrap_or(*number).max(1);
            vec![write("View1Page", n.to_string()), write("Page", n.to_string())]
        }
        PageNote::Rows(rows) => vec![write(PRINTED_ROWS, rows.clone())],
        PageNote::Asked { question, answer, error } => {
            let event = |event: &str| Effect::Event { ctrl_id: ctrl_id.to_string(), event: event.into() };
            let mut out = vec![write(ASK_PROP, String::new()), write("AskedQuestion", question.clone()), write("AskedAnswer", answer.clone())];
            if error.is_empty() {
                out.push(event("onInsightAsked"));
            } else {
                out.extend([write("LastError", error.clone()), event("onError")]);
            }
            out
        }
        PageNote::Click { visual, field, value } => vec![
            write("ClickedVisual", visual.clone()),
            write("ClickedField", field.clone()),
            write("ClickedValue", value.clone()),
            Effect::Event { ctrl_id: ctrl_id.to_string(), event: "onInsightVisualClick".into() },
        ],
        PageNote::Selection(sel) => vec![
            write("View1InsightSelection", sel.clone()),
            write("InsightSelection", sel.clone()),
            Effect::Event { ctrl_id: ctrl_id.to_string(), event: "onInsightSelectionChanged".into() },
        ],
    }
}

/// The pages of `_InsightPages` (one `id<TAB>name` per line), by id.
pub fn page_ids(pages: &str) -> Vec<String> {
    pages.lines().filter_map(|l| l.split('\t').next()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {

    /// The designer's Insight and Start page rows write `Source` (T49): picking another insight starts it at the live
    /// version and the first page; picking the same one, or a page, keeps the rest of the reference.
    #[test]
    fn the_designers_insight_and_page_rows_write_the_source() {
        assert_eq!(source_for_insight("", "sales"), "insight:sales");
        assert_eq!(source_for_insight("docs/a.pdf", "sales"), "insight:sales");
        assert_eq!(source_for_insight("insight:sales@2#regions", "sales"), "insight:sales@2#regions", "the same insight keeps its pin and page");
        assert_eq!(source_for_insight("insight:sales@2#regions", "ops"), "insight:ops", "another insight starts afresh");
        assert_eq!(source_for_insight("insight:Bad Name", "ops"), "insight:ops");
        assert_eq!(source_with_page("insight:sales", Some("regions")).as_deref(), Some("insight:sales#regions"));
        assert_eq!(source_with_page("insight:sales@3#regions", Some("overview")).as_deref(), Some("insight:sales@3#overview"));
        assert_eq!(source_with_page("insight:sales@Live#regions", None).as_deref(), Some("insight:sales"), "the first page needs no #");
        assert_eq!(source_with_page("docs/a.pdf", Some("x")), None);
        assert_eq!(source_with_page("insight:sales#", Some("x")), None, "a broken reference is left for the developer to fix");
    }

    #[test]
    fn a_views_form_factor_and_mode_reach_the_page_and_paper_shows_the_print_layout() {
        assert_eq!(PageView::of("Auto", "Interactive"), PageView { form_factor: String::new(), mode: "interactive".into(), notes: false, ask: false, export: Vec::new(), params: Given::new() });
        assert_eq!(PageView::of(" phone ", "ReadOnly"), PageView { form_factor: "phone".into(), mode: "readonly".into(), notes: false, ask: false, export: Vec::new(), params: Given::new() });
        assert_eq!(PageView::of("Paper", "nonsense"), PageView { form_factor: "paper".into(), mode: "interactive".into(), notes: false, ask: false, export: Vec::new(), params: Given::new() });
        assert!(PageView::of("", "").with_notes(" True ").notes && !PageView::of("", "").with_notes("false").notes);
        let export = |allowed: &str| PageView::of("", "").with_export(allowed).export;
        assert_eq!((export(""), export("pdf; csv"), export("All")), (vec![], vec!["CSV"], vec!["CSV", "JSON", "XML", "SQL"]), "the page offers data; it prints by itself");
        assert_eq!((export("insight"), export("Insight,SQL")), (vec!["Insight"], vec!["SQL", "Insight"]), "the insight's own list decides");
        let shown = |layout: &str, ff: &str| PageView::shown(layout, ff, "").map(|v| v.form_factor);
        assert_eq!((shown("Web", "Phone").as_deref(), shown("Web", "Paper").as_deref(), shown("Print", "Phone").as_deref()), (Some("phone"), Some("paper"), Some("paper")));
        assert_eq!((shown("Raw", "Auto"), shown("Streamed", "Auto")), (None, None), "the Viewer paints these");
        assert!(PageView::of("", "KIOSK").hides_toolbar() && !PageView::of("", "ReadOnly").hides_toolbar());
        assert_eq!(shown_layout("Web", "Paper"), InsightLayout::Paper);
        assert_eq!(shown_layout("Web", "Phone"), InsightLayout::Interactive);
        assert_eq!(shown_layout("Raw", "Desktop"), InsightLayout::Definition);
        assert!(is_kiosk(" Kiosk") && !is_kiosk("Interactive"));
    }

    #[test]
    fn a_views_setting_is_its_own_and_the_unprefixed_name_is_view_ones_while_its_own_is_the_default() {
        let viewer = |props: &[(&str, &str)]| {
            let mut c = crate::Control::new("VWR-1", crate::ControlType::Viewer, 0, 0);
            for (n, v) in props {
                c.set_prop(*n, crate::PropValue::String((*v).to_string()));
            }
            c
        };
        let c = viewer(&[("View1InsightMode", "Interactive"), ("InsightMode", "Kiosk")]);
        assert_eq!(view_setting(&c, "InsightMode", 0), "Kiosk", "a program wrote the short name");
        let c = viewer(&[("View1InsightMode", "ReadOnly"), ("InsightMode", "Kiosk")]);
        assert_eq!(view_setting(&c, "InsightMode", 0), "ReadOnly", "a real per-view value wins");
        assert_eq!(view_setting(&c, "InsightMode", 1), "Interactive", "view 2 never reads the short name");
        let c = viewer(&[("View2InsightFormFactor", "Paper")]);
        assert_eq!((view_setting(&c, "InsightFormFactor", 0).as_str(), view_setting(&c, "InsightFormFactor", 1).as_str()), ("Auto", "Paper"));
    }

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
    fn a_reference_gives_the_parameters_of_the_insight() {
        let r = ok("insight:sales@3?Region=North&region=S%C3%A3o+Paulo&from=2026-01-01#overview");
        assert_eq!((r.pin, r.page.as_deref()), (InsightPin::Version(3), Some("overview")));
        assert_eq!(r.params["region"], ["North", "São Paulo"], "a name given twice is a list");
        assert_eq!(r.params["from"], ["2026-01-01"]);
        assert_eq!(ok(&r.to_source()), r);
        assert!(ok("insight:sales?").params.is_empty());
        assert!(err("insight:sales#overview?region=North").contains("then the page"));
        // Another page or the same insight picked again keeps them.
        assert_eq!(source_with_page("insight:sales?region=North#a", Some("b")).unwrap(), "insight:sales?region=North#b");
        assert_eq!(source_for_insight("insight:sales?region=North", "sales"), "insight:sales?region=North");
        assert_eq!(insights_named("MOVE \"insight:sales?region=North&amp;x=1#a\" TO X"), [Some(("sales".to_string(), InsightPin::Live))]);
        // The address of the application's page gives what the source does not, but for the page's own.
        let outer = params_of_address("?region=West&year=2026&pr-form=MAIN");
        let v = PageView::of("", "").with_params("insight:sales?region=North", outer);
        assert_eq!(serde_json::from_str::<Value>(&view_json(&v)).unwrap()["params"], serde_json::json!({ "region": ["North"], "year": ["2026"] }));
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
            ("insight:sales#overview@3", "the version comes first, then the parameters, then the page"),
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
    fn a_filter_replaces_the_one_on_its_field_and_is_a_value_not_sql() {
        let f = set_filter("", "region", "South").unwrap();
        assert_eq!(f, r#"{"slicers":[{"field":"region","values":["South"]}]}"#);
        let f = set_filter(&f, "channel", "Web").unwrap();
        assert_eq!(f, r#"{"slicers":[{"field":"region","values":["South"]},{"field":"channel","values":["Web"]}]}"#);
        // A slicer has one value: setting the field again replaces it, whatever its case.
        let f = set_filter(&f, "REGION", "North").unwrap();
        assert_eq!(f, r#"{"slicers":[{"field":"channel","values":["Web"]},{"field":"REGION","values":["North"]}]}"#);
        // An empty value removes the field's slicer; the last one gone leaves no filters.
        let f = set_filter(&f, "region", "").unwrap();
        assert_eq!(f, r#"{"slicers":[{"field":"channel","values":["Web"]}]}"#);
        assert_eq!(set_filter(&f, "channel", " ").unwrap(), "");
        // A value is a value: nothing a program passes becomes SQL, here or in the Backend.
        let hostile = set_filter("", "region", "x' OR '1'='1").unwrap();
        assert_eq!(read_filters(&hostile).unwrap()[0].values, ["x' OR '1'='1"]);
        assert!(!hostile.contains(" OR '1'='1' "), "{hostile}");
        assert!(set_filter("", "  ", "a").unwrap_err().contains("names a field"));
        // What is not slicers is refused with the shape to write: the SQL T39 accepted, a selection.
        let sql = set_filter("region = 'South'", "channel", "Web").unwrap_err();
        assert!(sql.starts_with("InsightFilters is not a list of slicers") && sql.contains(r#"{"slicers":"#), "{sql}");
        let sel = read_filters(r#"{"selections":[{"visual":"v","field":"f","values":["x"]}]}"#).unwrap_err();
        assert!(sel.contains("slicers only"), "{sel}");
        assert!(read_filters("").unwrap().is_empty());
    }

    /// T62: the standalone page's form loads as any form does: one Viewer filling it, showing the live version.
    /// Every host says the same of a page that never started, and gives it the same time.
    #[test]
    fn a_page_that_never_says_hello_is_reported_alike_on_every_host() {
        assert_eq!(HELLO_SECONDS, 20);
        let why = no_hello(&ShownVersion { insight: "sales".into(), version: 3 });
        assert_eq!(why, "Version 3 of the insight \"sales\" was not shown: its page did not start within 20 seconds");
    }

    #[test]
    fn the_standalone_pages_form_is_one_viewer_filling_the_window() {
        let text = standalone_form(&standalone_form_name(2), "sales-2026", "Sales & <margins>");
        let form = crate::xml::load_form_from_str(&text).expect("it loads");
        assert_eq!((form.name.as_str(), form.title.as_str(), form.main_form), ("PR-INSIGHT-2", "Sales & <margins>", false));
        assert!(form.requires_sign_in, "every insight's page asks who is reading it");
        assert_eq!(form.controls.len(), 1);
        let v = &form.controls[0];
        assert_eq!((v.id.as_str(), v.control_type.clone()), (STANDALONE_VIEWER, crate::model::ControlType::Viewer));
        let prop = |n: &str| v.get_prop(n).map(|p| p.to_xml_string()).unwrap_or_default();
        assert_eq!((prop("Source").as_str(), prop("Dock").as_str()), ("insight:sales-2026@Live", "Fill"));
        assert!(v.get_prop("ShowToolbar").is_some_and(|p| !p.as_bool()), "no toolbar");
        assert!(v.get_prop("InsightAllowNotes").is_some_and(|p| p.as_bool()), "an insight that takes notes shows them on its own page");
        assert_eq!(v.get_prop("InsightAllowExport").map(|p| p.as_str().to_string()).as_deref(), Some("Insight"), "its own page offers the formats the insight lists");
        assert!(matches!(insight_reference(&prop("Source")), Some(Ok(r)) if r.name == "sales-2026" && r.pin == InsightPin::Live));
    }

    /// A Viewer's properties and the events it raised, as a host keeps them.
    #[derive(Default)]
    struct FakeSide {
        props: std::collections::BTreeMap<String, String>,
        events: Vec<String>,
    }
    impl InsightSide for FakeSide {
        fn get(&self, prop: &str) -> String {
            self.props.get(prop).cloned().unwrap_or_default()
        }
        fn set(&mut self, prop: &str, value: String) {
            self.props.insert(prop.to_string(), value);
        }
        fn event(&mut self, name: &str) {
            self.events.push(name.to_string());
        }
    }

    /// T63: the insight methods every host answers alike, from the Viewer's properties.
    #[test]
    fn the_insight_methods_answer_alike_on_every_host() {
        let call = |side: &mut FakeSide, m: &str, args: &[&str]| {
            side.events.clear();
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            method(side, m, &args)
        };
        let mut side = FakeSide::default();
        assert_eq!(call(&mut side, "SHOW", &[]), None, "not an insight method");
        assert_eq!(call(&mut side, "INSIGHTGOTOPAGE", &["regions"]), Some(MethodDone::Done));
        assert_eq!((side.get("LastError").as_str(), side.events.as_slice()), (NO_INSIGHT, &["onError".to_string()][..]));

        for (k, v) in [("Format", "Insight"), ("_LoadedSource", "insight:sales@Live"), (PAGES_PROP, "overview\tOverview\nregions\tRegions & channels"), ("Page", "1")] {
            side.set(k, v.into());
        }
        side.set("LastError", String::new());
        // A page by its id or its name, in any case.
        call(&mut side, "INSIGHTGOTOPAGE", &["Regions & Channels"]);
        assert_eq!((side.get("Page").as_str(), side.get("View1Page").as_str()), ("2", "2"));
        call(&mut side, "INSIGHTGOTOPAGE", &["overview"]);
        assert_eq!(side.get("Page"), "1");
        call(&mut side, "INSIGHTGOTOPAGE", &["nope"]);
        assert_eq!(side.get("LastError"), "the insight has no page \"nope\": its pages are overview, regions");

        call(&mut side, "INSIGHTSETFILTER", &["region", "South"]);
        assert_eq!(side.events, ["onInsightFilterChanged"]);
        assert!(side.get("InsightFilters").contains("South") && side.get("View1InsightFilters") == side.get("InsightFilters"));
        side.set("InsightSelection", "{\"x\":1}".into());
        call(&mut side, "INSIGHTCLEARFILTERS", &[]);
        assert_eq!(side.events, ["onInsightFilterChanged", "onInsightSelectionChanged"]);
        assert!(side.get("InsightFilters").is_empty() && side.get("InsightSelection").is_empty());
        call(&mut side, "INSIGHTCLEARFILTERS", &[]);
        assert!(side.events.is_empty(), "nothing to clear raises nothing");

        call(&mut side, "INSIGHTASK", &["why"]);
        assert_eq!(side.get("LastError"), ASK_BAR_OFF);
        side.set("InsightAskBar", "true".into());
        call(&mut side, "INSIGHTASK", &["why"]);
        assert_eq!(side.get("LastError"), ASK_NOT_TAKEN);
        side.set(TAKES_QUESTIONS_PROP, "true".into());
        call(&mut side, "INSIGHTASK", &["  "]);
        assert!(side.get("LastError").contains("1 to 1000 characters") && side.get(ASK_PROP).is_empty(), "{}", side.get("LastError"));
        side.set("LastError", String::new());
        assert_eq!(call(&mut side, "INSIGHTASK", &["Sales by\n region? "]), Some(MethodDone::Done));
        assert_eq!((side.get(ASK_PROP).as_str(), side.events.len(), side.get("LastError").as_str()), ("Sales by region?", 0, ""), "the page asks it");
        call(&mut side, "INSIGHTEXPORT", &["DOCX", "a.docx"]);
        assert!(side.get("LastError").contains("\"DOCX\" is not one of them"), "{}", side.get("LastError"));
        call(&mut side, "INSIGHTEXPORT", &["CSV", "a.csv"]);
        assert!(side.get("LastError").starts_with("InsightAllowExport does not list CSV"), "{}", side.get("LastError"));
        side.set("InsightAllowExport", "CSV".into());
        side.set("LastError", String::new());
        assert_eq!(call(&mut side, "INSIGHTEXPORT", &["csv", "a.csv "]), Some(MethodDone::Export { format: "CSV", path: "a.csv".into(), if_listed: false }));
        assert!(side.events.is_empty() && side.get("LastError").is_empty(), "the host writes it, and says how it went");

        // The record is read again by the host, from where it is.
        side.set("LastError", String::new());
        assert_eq!(call(&mut side, "INSIGHTREFRESH", &[]), Some(MethodDone::Refresh));
        assert!(side.events.is_empty() && side.get("LastError").is_empty());
    }

    /// P13: the call a browser host makes for the manifest, its answer read, and a page that asks for it refused.
    #[test]
    fn a_host_asks_the_backend_to_vouch_for_a_manifest_and_a_page_cannot() {
        let sha = "ab".repeat(32);
        let call: Value = serde_json::from_str(&manifest_call("sales", 3, &sha)).unwrap();
        assert_eq!((call["program"].as_str(), call["returning"].as_bool()), (Some("INSIGHT-SERVICE"), Some(true)));
        let record = &call["args"][0]["json"];
        assert_eq!((record["IQ-INSIGHT"].as_str(), record["IQ-VERSION"].as_str(), record["IQ-PAGE"].as_str(), record["IQ-VISUAL"].as_str()), (Some("sales"), Some("3"), Some(""), Some("@manifest")));
        let filters = record["IQ-FILTERS"].as_str().unwrap();
        assert_eq!((filters, record["IQ-FILTERS-LEN"].as_u64()), (format!("{{\"sha256\":\"{sha}\"}}").as_str(), Some(filters.len() as u64)));

        let answer = |status: &str, message: &str, json: &str| serde_json::json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-JSON": json }).to_string();
        let table = format!("{{\"columns\":[\"manifest\"],\"rows\":[[\"{sha}\"]]}}");
        assert_eq!(vouched(&answer("00", "", &table), &sha), Ok(()));
        assert_eq!(vouched(&answer("00", "", &table), &"cd".repeat(32)), Err("the Backend vouched for another manifest".into()));
        assert_eq!(vouched(&answer("90", "not the published one.", ""), &sha), Err("not the published one.".into()));
        assert_eq!(vouched(&answer("90", "", ""), &sha), Err("the Backend answered 90".into()));
        assert!(vouched("pong", &sha).is_err());

        // The same call, sent by a page: refused before it leaves the window.
        let shown = ShownVersion { insight: "sales".into(), version: 3 };
        assert_eq!(checked_frame(&manifest_call("sales", 3, &sha), &shown), Err("the page asked for @manifest, which is not a visual".into()));

        // The values a filter offers (spec 124 R12): two ids, and nothing else.
        let values = |filters: &str| {
            let mut c = call.clone();
            let r = &mut c["args"][0]["json"];
            r["IQ-VISUAL"] = "@values".into();
            r["IQ-FILTERS"] = filters.into();
            r["IQ-FILTERS-LEN"] = filters.len().into();
            checked_frame(&c.to_string(), &shown)
        };
        assert!(values(r#"{"filter":"f-region","query":"q"}"#).is_ok());
        for bad in ["", "SELECT 1", r#"{"filter":"f-region"}"#, r#"{"filter":"f","query":"q","text":"SELECT 1"}"#] {
            assert!(values(bad).unwrap_err().contains("a filter's values was refused"), "{bad}");
        }

        // The insight's notes (M10): one of the requests a reader makes, with nobody's name in it.
        let notes = |filters: &str| {
            let mut c = call.clone();
            let r = &mut c["args"][0]["json"];
            (r["IQ-VISUAL"], r["IQ-FILTERS"], r["IQ-FILTERS-LEN"]) = ("@notes".into(), filters.into(), filters.len().into());
            checked_frame(&c.to_string(), &shown)
        };
        assert!(notes(r#"{"do":"list"}"#).is_ok() && notes(r#"{"do":"add","text":"x"}"#).is_ok());
        for bad in ["", "SELECT 1", r#"{"do":"add","text":"x","by":"Ana"}"#] {
            assert!(notes(bad).unwrap_err().contains("the notes was refused"), "{bad}");
        }
    }

    /// Spec 117 §12: a dashboard page prints with the filters its visuals last asked with, each once; a selection that is
    /// cleared, and another page, are forgotten.
    #[test]
    fn what_a_dashboards_visuals_asked_with_is_kept_for_print() {
        let shown = ShownVersion { insight: "sales".into(), version: 3 };
        let mut c: Value = serde_json::from_str(&manifest_call("sales", 3, "")).unwrap();
        let mut asked = AskedWith::default();
        let mut ask = |page: &str, visual: &str, filters: &str| {
            let r = &mut c["args"][0]["json"];
            (r["IQ-PAGE"], r["IQ-VISUAL"], r["IQ-FILTERS"], r["IQ-FILTERS-LEN"]) = (page.into(), visual.into(), filters.into(), filters.len().into());
            asked.note(&checked_frame(&c.to_string(), &shown).unwrap()).map(|n| match n {
                PageNote::Rows(n) => serde_json::from_str::<Value>(&n).unwrap(),
                other => panic!("{other:?}"),
            })
        };
        let region = r#"{"slicers":[{"field":"region","values":["South"]}]}"#;
        let web = r#"{"slicers":[{"field":"region","values":["South"]}],"selections":[{"visual":"v-a","field":"channel","values":["Web"]}]}"#;
        assert_eq!(ask("p", "v-a", region).unwrap()["slicers"][0]["values"][0], "South");
        assert_eq!(ask("p", "v-b", region), None, "nothing new");
        let selected = ask("p", "v-b", web).unwrap();
        assert_eq!((selected["slicers"].as_array().unwrap().len(), &selected["selections"][0]["values"][0]), (1, &Value::from("Web")));
        assert_eq!(ask("p", "@values", r#"{"filter":"f","query":"q"}"#), None, "what a filter offers is not the page's data");
        assert_eq!(ask("p", "v-b", region).unwrap()["selections"], serde_json::json!([]), "cleared");
        assert_eq!(ask("q", "v-c", "").unwrap(), serde_json::json!({ "page": "q", "slicers": [], "selections": [] }));
    }

    /// Spec 117 T78: a paper page asks for its rows by slicers and a number; what it asked is what is printed.
    #[test]
    fn a_paper_page_asks_for_its_rows_and_its_slicers_are_kept_for_print() {
        let shown = ShownVersion { insight: "sales".into(), version: 3 };
        let mut c: Value = serde_json::from_str(&manifest_call("sales", 3, "")).unwrap();
        let mut rows = |filters: &str| {
            let r = &mut c["args"][0]["json"];
            r["IQ-PAGE"] = "bill".into();
            r["IQ-VISUAL"] = "@rows".into();
            r["IQ-FILTERS"] = filters.into();
            r["IQ-FILTERS-LEN"] = filters.len().into();
            checked_frame(&c.to_string(), &shown)
        };
        let first = rows(r#"{"slicers":[{"field":"region","values":["South"]}],"from":0}"#).unwrap();
        let mut asked = AskedWith::default();
        let Some(PageNote::Rows(note)) = asked.note(&first) else { panic!("no note of the rows") };
        let note: Value = serde_json::from_str(&note).unwrap();
        assert_eq!((note["page"].as_str(), note["slicers"][0]["values"][0].as_str()), (Some("bill"), Some("South")));
        assert_eq!(asked.note(&rows(r#"{"from":40}"#).unwrap()), None, "a later part of the same rows");
        for bad in ["SELECT 1", r#"{"from":-1}"#, r#"{"from":0,"text":"SELECT 1"}"#] {
            assert!(rows(bad).unwrap_err().contains("its rows was refused"), "{bad}");
        }
    }

    /// A page whose reader went down a visual prints it at that level, and the others narrowed by the way there.
    #[test]
    fn a_visual_prints_at_the_level_its_reader_sees() {
        let insight: cobolt_insight::model::Insight = serde_json::from_value(serde_json::json!({ "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Q", "source": "x", "lang": "sql", "text": "" }],
            "pages": [{ "id": "p", "name": "P", "visuals": [
                { "id": "v-a", "type": "column", "title": "A", "query": "q", "dim": "region", "drill": ["country", "city"], "measure": "sales", "layout": {} },
                { "id": "v-b", "type": "bar", "title": "B", "query": "q", "dim": "city", "measure": "sales", "layout": {} }] }] })).unwrap();
        let mut doc = cobolt_insight::player::PlayerDoc::new(&insight, &Default::default());
        let dim = |n: &str, l: &str| serde_json::json!({ "name": n, "label": l, "kind": "dimension", "ty": "text" });
        doc.fields.insert("q".into(), serde_json::from_value(serde_json::json!([dim("region", "Region"), dim("country", "Country"), dim("city", "City"), { "name": "sales", "label": "Sales", "kind": { "measure": "sum" }, "ty": "integer" }])).unwrap());
        doc.visual_mut("p", "v-a").unwrap().go(vec!["North".into(), "Norway".into()]).unwrap();
        let page = doc.page("p").unwrap();
        let kept = doc.ways(page);
        let mut asked = AskedWith::default();
        let mut noted = String::new();
        for v in &page.visuals {
            let record = doc.query_record(page, v, "1", &doc.filters(v, &[], &kept).0).to_string();
            if let Some(PageNote::Rows(note)) = asked.note(&CheckedCall { program: "INSIGHT-SERVICE".into(), record }) {
                noted = note;
            }
        }
        let mut printed = doc.clone();
        printed.climb();
        go_down(&mut printed, "p", &noted);
        let page = printed.page("p").unwrap();
        assert_eq!((page.visuals[0].dim.as_deref(), page.visuals[0].way()), (Some("city"), &["North".to_string(), "Norway".into()][..]), "{noted}");
        assert_eq!(page.visuals[0].trail(printed.fields_of(&page.visuals[0])).as_deref(), Some("Region: North › Country: Norway › City"));
        assert_eq!(printed_selections(&printed, page, &noted), kept, "each step once");
        go_down(&mut printed, "p", "{}");
        assert!(read_filters(r#"{"path":["North"]}"#).is_err(), "a form sets filters; its reader goes down");
    }

    #[test]
    fn a_paper_page_s_summary_names_its_bands() {
        let v = serde_json::json!({ "format": 1, "id": "sales", "name": "Sales", "queries": [], "pages": [{ "id": "bill", "name": "Bill", "visuals": [], "paper": {
            "rows": { "query": "lines" }, "groups": [{ "field": "invoice" }],
            "bands": [{ "kind": { "groupHeader": 0 }, "height": 20.0 }, { "kind": "detail", "height": 20.0, "elements": [
                { "id": "e", "x": 0.0, "y": 0.0, "w": 90.0, "h": 20.0, "what": { "field": { "field": "total" } } }] }] } }] });
        let md = page_markdown(&serde_json::from_value(v).unwrap(), 0, false, Shown::Version(2));
        assert!(md.contains("A paper report page: A4, portrait, one row for each of the query lines."), "{md}");
        assert!(md.contains("| Group header: invoice | 0 |\n| Detail | 1 |") && !md.contains("no visual yet"), "{md}");
    }

    /// Spec 117 M12: a site and the Preview frame the page beside the application's; a phone, at the shell's own address.
    #[test]
    fn a_page_is_framed_from_the_shell_on_a_phone_and_from_the_site_elsewhere() {
        let page = "insights/sales/v0003/index.html";
        assert_eq!(frame_address("https:", "app.example.com", page), page);
        assert_eq!(frame_address("http:", "127.0.0.1", page), page);
        let (ios, android) = (frame_address("tauri:", "localhost", page), frame_address("http:", "tauri.localhost", page));
        assert_eq!((ios.as_str(), android.as_str()), ("prc-insight://localhost/sales/v0003/index.html", "http://prc-insight.localhost/sales/v0003/index.html"));
        assert!(ios.starts_with(MOBILE_FRAME_ORIGINS[0]) && android.starts_with(MOBILE_FRAME_ORIGINS[1]), "the policy allows them");
    }

    #[test]
    fn the_insights_a_text_names_are_found_with_their_versions() {
        let form = "<Property name=\"Source\">insight:sales</Property>\n MOVE \"insight:churn@3#overview\" TO VWR-1::Source\n MOVE 'INSIGHT:old@Live' TO X\n STRING \"insight:\" WS-NAME INTO WS-SOURCE\n *> my-insight:none";
        let named = insights_named(form);
        assert_eq!(
            named,
            [Some(("sales".to_string(), InsightPin::Live)), Some(("churn".to_string(), InsightPin::Version(3))), Some(("old".to_string(), InsightPin::Live)), None]
        );
        assert!(insights_named("insights/sales/insight.cins").is_empty());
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
        assert!(export_by_insight(" insight ") && export_by_insight("PDF,Insight") && !export_by_insight("All"));
        assert!(!export_allowed("Insight", "CSV"), "the insight's own list says it");
        assert!(exports("Insight") && exports("SQL") && !exports("PDF, PNG") && !exports(""));
        let files = r#"[{"name":"sales-overview.csv","text":"a\r\n"},{"name":"../x.csv","text":""},{"name":"x.html","text":"<b>"},{"name":".csv","text":""},{"name":"y.json"}]"#;
        assert_eq!(saved_files(files), [("sales-overview.csv".to_string(), "a\r\n".to_string())], "data files with plain names only");
        assert!(saved_files("no").is_empty());
        for (name, _) in SETTINGS {
            assert!(name.starts_with("Insight"), "{name}");
        }
    }
}
