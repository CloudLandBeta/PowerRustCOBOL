// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Visual Insight Studio** (spec 117 §3.3, D1; T32): the browser editor of an insight's draft.
//!
//! The IDE serves the Studio's files on `127.0.0.1` under a path that carries the launch's token
//! (`/s/<token>/`), and the API beside them (`/s/<token>/api/…`, `cobolt-project-tools`
//! `insight_studio`). The page (`web/index.js`) asks `api/session` and hands its text to
//! [`shell`], which answers the Studio's markup in the IDE's language: the title bar with the
//! insight and its state, and the five panes of Phase 1 (Data, Visuals, Format, Query, Theme),
//! which T33–T36 fill.
//!
//! The Studio holds no secret and opens no connection of its own: everything goes through the API
//! of the IDE that launched it, under the same path.

use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[cfg(not(target_arch = "wasm32"))]
pub mod fingerprint;
pub mod texts;

use texts::Texts;

/// What `api/session` answers.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Session {
    /// The project's name.
    pub project: String,
    /// The IDE's language: `en`, `es`, `pt`, `ja`, `zh` or `fr`.
    pub lang: String,
    /// The insight the Studio was opened on, if one.
    #[serde(default)]
    pub insight: Option<InsightInfo>,
    /// The project's insights, for the picker.
    #[serde(default)]
    pub insights: Vec<InsightInfo>,
}

/// One insight, as the Studio lists it.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct InsightInfo {
    pub id: String,
    pub name: String,
    /// `created`, `edited`, `published`, `archived` or `removed`.
    pub state: String,
    /// The version Development serves.
    #[serde(default)]
    pub live: Option<u32>,
}

impl InsightInfo {
    /// §8.2: an Archived or Removed insight's draft cannot be changed.
    pub fn read_only(&self) -> bool {
        matches!(self.state.as_str(), "archived" | "removed")
    }
}

/// The Studio's markup for `session` (the JSON text of `api/session`), or why it cannot be read.
#[wasm_bindgen]
pub fn shell(session: &str) -> Result<String, String> {
    let s: Session = serde_json::from_str(session).map_err(|e| format!("api/session: {e}"))?;
    Ok(markup(&s))
}

/// The page's `lang` attribute for `session`, so the browser reads the text in its language.
#[wasm_bindgen]
pub fn lang(session: &str) -> String {
    serde_json::from_str::<Session>(session).map(|s| Texts::of(&s.lang).code.to_string()).unwrap_or_else(|_| "en".to_string())
}

/// The Studio's markup. Every value from the session is escaped.
pub fn markup(s: &Session) -> String {
    let t = Texts::of(&s.lang);
    let mut out = String::new();
    out.push_str("<header class=\"bar\">");
    out.push_str(&format!("<span class=\"product\">{}</span>", esc(t.title)));
    out.push_str(&format!("<span class=\"project\">{}</span>", esc(&s.project)));
    match &s.insight {
        Some(i) => {
            out.push_str(&format!("<span class=\"insight\">{}</span>", esc(&i.name)));
            let mut state = t.state(&i.state).to_string();
            if let Some(v) = i.live {
                state.push_str(&format!(" · {} v{v}", t.live));
            }
            out.push_str(&format!("<span class=\"state state-{}\">{}</span>", esc(&i.state), esc(&state)));
            if i.read_only() {
                out.push_str(&format!("<span class=\"readonly\">{}</span>", esc(t.read_only)));
            }
        }
        None => out.push_str(&format!("<span class=\"insight none\">{}</span>", esc(t.choose))),
    }
    out.push_str("</header>");
    if s.insight.is_none() {
        out.push_str("<main class=\"picker\"><ul>");
        for i in &s.insights {
            out.push_str(&format!(
                "<li><a href=\"#insight={}\">{}</a> <span class=\"state state-{}\">{}</span></li>",
                esc(&i.id),
                esc(&i.name),
                esc(&i.state),
                esc(t.state(&i.state))
            ));
        }
        if s.insights.is_empty() {
            out.push_str(&format!("<li class=\"empty\">{}</li>", esc(t.no_insights)));
        }
        out.push_str("</ul></main>");
        return out;
    }
    out.push_str("<main class=\"studio\">");
    out.push_str(&format!("<nav class=\"pane data\" aria-label=\"{0}\"><h2>{0}</h2></nav>", esc(t.data)));
    out.push_str(&format!("<nav class=\"pane visuals\" aria-label=\"{0}\"><h2>{0}</h2></nav>", esc(t.visuals)));
    out.push_str(&format!("<section class=\"canvas\" aria-label=\"{0}\"></section>", esc(t.canvas)));
    out.push_str(&format!("<aside class=\"pane format\" aria-label=\"{0}\"><h2>{0}</h2></aside>", esc(t.format)));
    out.push_str("</main>");
    out.push_str(&format!(
        "<footer class=\"tabs\"><button type=\"button\" class=\"tab\" data-tab=\"query\">{}</button><button type=\"button\" class=\"tab\" data-tab=\"theme\">{}</button></footer>",
        esc(t.query),
        esc(t.theme)
    ));
    out
}

/// Text for HTML: `& < > " '` escaped.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(lang: &str, state: &str) -> String {
        format!(
            r#"{{"project":"PowerInsights","lang":"{lang}","insight":{{"id":"sales","name":"Sales <2026>","state":"{state}","live":2}},"insights":[]}}"#
        )
    }

    /// The shell in the IDE's language, the insight's name escaped, its state and live version.
    #[test]
    fn the_shell_speaks_the_ides_language_and_escapes_what_it_shows() {
        let en = shell(&session("en", "published")).unwrap();
        assert!(en.contains(">Visual Insight Studio<") && en.contains(">PowerInsights<"));
        assert!(en.contains("Sales &lt;2026&gt;") && !en.contains("<2026>"), "{en}");
        assert!(en.contains(">Published · live v2<"));
        for pane in ["Data", "Visuals", "Format"] {
            assert!(en.contains(&format!("<h2>{pane}</h2>")), "{pane}");
        }
        assert!(en.contains("data-tab=\"query\">Query<") && en.contains("data-tab=\"theme\">Theme<"));
        assert!(!en.contains("class=\"readonly\""));
        let pt = shell(&session("pt", "archived")).unwrap();
        assert!(pt.contains(">Dados<") && pt.contains(">Arquivado · no ar v2<") && pt.contains("class=\"readonly\""), "{pt}");
        let ja = shell(&session("ja", "edited")).unwrap();
        assert!(ja.contains("<h2>データ</h2>"), "{ja}");
        assert_eq!(lang(&session("zh", "created")), "zh");
        assert_eq!(lang(&session("xx", "created")), "en", "an unknown language is English");
        assert!(shell("{").is_err());
    }

    /// Opened without an insight: the project's insights to choose from.
    #[test]
    fn without_an_insight_the_shell_lists_the_project_s() {
        let s = r#"{"project":"P","lang":"fr","insights":[{"id":"a-1","name":"A \"x\"","state":"created"},{"id":"b","name":"B","state":"removed"}]}"#;
        let fr = shell(s).unwrap();
        assert!(fr.contains("href=\"#insight=a-1\">A &quot;x&quot;</a>"), "{fr}");
        assert!(fr.contains(">Retiré<") && fr.contains(">Choisissez un insight<"), "{fr}");
        assert!(!fr.contains("class=\"studio\""));
        let none = shell(r#"{"project":"P","lang":"es","insights":[]}"#).unwrap();
        assert!(none.contains("class=\"empty\""), "{none}");
    }

    /// Every language has every text, and none is empty.
    #[test]
    fn every_language_has_every_text() {
        for code in texts::CODES {
            let t = Texts::of(code);
            assert_eq!(t.code, *code);
            for s in t.all() {
                assert!(!s.trim().is_empty(), "{code}");
            }
            if *code != "en" {
                for (mine, english) in [(t.choose, Texts::of("en").choose), (t.no_insights, Texts::of("en").no_insights), (t.read_only, Texts::of("en").read_only)] {
                    assert_ne!(mine, english, "{code} is translated");
                }
            }
        }
    }
}
