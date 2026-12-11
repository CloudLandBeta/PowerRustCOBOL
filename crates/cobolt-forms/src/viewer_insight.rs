// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
//! The Viewer's `insight:` sources (spec 117 §11.2, T38).
//!
//! A Viewer whose `Source` is `insight:<name>[@Live | @<version>][#<page>]` shows a Visual
//! Insight instead of a document. This module is the reference's grammar, the files a reference
//! names in a project, and what each `Layout` shows for an insight. It reads no file and starts
//! nothing: the designer's paint (`paint.rs`) shows the draft, and the hosts (T39, T40) run the
//! insight player on the verified version.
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
}
