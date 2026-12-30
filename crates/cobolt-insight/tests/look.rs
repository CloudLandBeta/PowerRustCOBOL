// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 125: the cascade of themes and settings, the text that reads on every background, and free placement.

use cobolt_insight::contrast::{self, card_colors, AA};
use cobolt_insight::layout::{cards, free_of};
use cobolt_insight::look::{self, Dress, BUILT_IN};
use cobolt_insight::model::{Cell, Color, CssTheme, FormFactor, Free, Gradient, Hover, Insight, StopColor, Style, Theme};

fn color(s: &str) -> Option<Color> {
    Color::parse(s)
}

#[test]
fn a_look_nobody_set_is_the_one_before() {
    let t = Theme::default();
    let s = look::resolve(&t, None);
    assert_eq!(s, Style::default());
    assert_eq!(look::card_css(&s, &color("#2563eb").unwrap()), []);
    assert_eq!((look::canvas_css(&look::canvas(&t)), look::canvas_backdrop(&look::canvas(&t))), (None, None));
    assert_eq!(card_colors(&t, None).card, contrast::DEFAULT_CARD);
}

#[test]
fn a_visuals_theme_replaces_the_insights_and_its_own_settings_win() {
    let t = Theme { look: Some("neon".into()), card: color("#101010"), ..Theme::default() };
    let s = look::resolve(&t, None);
    assert_eq!((s.bg.clone(), s.layers.len(), s.hover), (color("#101010"), 0, Some(Hover::Tilt)), "the insight's card color over its theme");
    let own = Style { theme: Some("paper".into()), radius: Some(30.0), ..Style::default() };
    let s = look::resolve(&t, Some(&own));
    assert_eq!((s.bg.clone(), s.radius, s.hover), (color("#fffdf8"), Some(30.0), Some(Hover::None)));
    assert!(s.mark_glow.is_none(), "nothing of neon is left");
    // A background of its own leaves the theme's gradients and text color behind.
    let own = Style { theme: Some("ocean".into()), bg: color("#ffffff"), ..Style::default() };
    let s = look::resolve(&t, Some(&own));
    assert!(s.layers.is_empty() && s.bg_alpha.is_none() && s.ink.is_none());
    assert!(card_colors(&t, Some(&own)).ratio > AA);
    // The insight's own theme wins over a built-in one of its name; one that does not read says nothing.
    let mine = |css: &str| Theme { look: Some("neon".into()), themes: vec![CssTheme { name: "neon".into(), css: css.into() }], ..Theme::default() };
    assert_eq!(look::resolve(&mine(".visual { border-radius: 3px }"), None).radius, Some(3.0));
    assert_eq!(look::resolve(&mine(".visual { nope }"), None), Style::default());
}

/// R11: on every built-in theme, the text and the muted text keep 4.5:1 on the darkest and the lightest place.
#[test]
fn every_theme_keeps_its_text_readable() {
    for (name, _) in BUILT_IN {
        let t = Theme { look: Some(name.into()), ..Theme::default() };
        let c = card_colors(&t, None);
        let g = look::card_ground(&t, &look::resolve(&t, None));
        let low = [g.dark, g.light].map(|b| contrast::ratio(c.muted, b)).into_iter().fold(f64::MAX, f64::min);
        println!("{name}: text {:.1}:1, muted {low:.1}:1", c.ratio);
        assert!(c.ratio >= AA && low >= AA, "{name}: {:.2}, muted {low:.2}, {g:?}", c.ratio);
        // Alone on a page of the default color, too: a theme put on one visual.
        let alone = card_colors(&Theme::default(), Some(&Style { theme: Some(name.into()), ..Style::default() }));
        assert!(alone.ratio >= AA, "{name} on one visual: {:.2}", alone.ratio);
    }
}

#[test]
fn text_is_judged_on_the_whole_of_a_gradient() {
    let t = Theme::default();
    let fixed = |s: &str| StopColor::Fixed(color(s).unwrap());
    let layered = |a: &str, b: &str| Style { layers: vec![Gradient::linear(90.0, fixed(a), fixed(b))], ..Style::default() };
    let ok = card_colors(&t, Some(&layered("#000000", "#3a3a3a")));
    assert!(ok.ratio >= AA && !ok.flagged());
    let bad = card_colors(&t, Some(&layered("#000000", "#ffffff")));
    assert!(bad.flagged(), "no one color reads on black and on white: {:.2}", bad.ratio);
    // A see-through card is judged with the page behind it.
    let light = Theme { canvas: cobolt_insight::model::Canvas { color: color("#ffffff"), ..Default::default() }, ..Theme::default() };
    let glass = Style { opacity: Some(0.0), ..Style::default() };
    assert_eq!((card_colors(&light, Some(&glass)).ink, card_colors(&t, Some(&glass)).ink), (contrast::NEAR_BLACK, contrast::NEAR_WHITE));
}

#[test]
fn a_free_visual_leaves_the_grid_and_the_others_flow_without_it() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights/insights/sales-performance-2026/insight.cins")).unwrap();
    let mut i = Insight::from_json(&text).unwrap();
    let page = &mut i.pages[0];
    let id = page.visuals[4].id.clone();
    let was: Vec<_> = cards(page, FormFactor::Desktop).iter().map(|c| (c.visual.id.clone(), c.cell)).collect();
    page.visuals[4].free.insert(FormFactor::Desktop, Free { x: 25.0, y: 100.0, w: 50.0, h: 300.0, z: 3 });
    let now = cards(page, FormFactor::Desktop);
    let last = now.last().unwrap();
    assert_eq!((last.visual.id.as_str(), last.free.map(|f| f.z), last.cell), (id.as_str(), Some(3), Cell { x: 3, y: 1, w: 6, h: 5 }));
    assert!(now[..now.len() - 1].iter().all(|c| was.contains(&(c.visual.id.clone(), c.cell))), "the others stay where they were");
    assert!(cards(page, FormFactor::Phone).iter().all(|c| c.free.is_none()), "free on Desktop only");
    // Off the grid and back, it covers the same cells.
    for cell in [Cell { x: 0, y: 0, w: 3, h: 2 }, Cell { x: 8, y: 7, w: 4, h: 5 }] {
        i.pages[0].visuals[4].free.insert(FormFactor::Desktop, free_of(cell, FormFactor::Desktop, 0));
        assert_eq!(cards(&i.pages[0], FormFactor::Desktop).last().unwrap().cell, cell);
    }
    // The file keeps it, byte for byte.
    let json = i.to_json();
    assert_eq!(Insight::from_json(&json).unwrap(), i);
    assert!(json.contains("\"free\""));
}

/// The Developer's Guide's example theme loads, and the guide names every theme there is.
#[test]
fn the_guides_theme_is_one() {
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let section = guide.split("#### Themes and style").nth(1).unwrap().split("### 27.4").next().unwrap();
    let css = section.split("```css").nth(1).unwrap().split("```").next().unwrap();
    assert_eq!(cobolt_insight::look::css_problems(css), Vec::<String>::new());
    for (name, _) in cobolt_insight::look::BUILT_IN {
        let shown = format!("**{}{}**", name[..1].to_uppercase(), &name[1..]);
        assert!(section.contains(&shown), "{shown}");
    }
}

/// BUG-013: the page's own color, and an ink that is read on it.
#[test]
fn a_page_has_a_color_of_its_own_and_an_ink_read_on_it() {
    use cobolt_insight::contrast::{ratio, AA};
    let colors = |canvas: &str| look::page_colors(&look::canvas(&serde_json::from_str(&format!(r#"{{"canvas":{canvas}}}"#)).unwrap()));
    assert_eq!(colors(r#"{"kind":"color"}"#).0, look::DEFAULT_CANVAS, "nobody colored it");
    for (canvas, ground) in [(r##"{"kind":"color","color":"#ffffff"}"##, [255, 255, 255]), (r##"{"kind":"color","color":"#101a30"}"##, [0x10, 0x1a, 0x30]), (r##"{"kind":"color","color":"#808080"}"##, [128, 128, 128])] {
        let (is, ink) = colors(canvas);
        assert!(is == ground && ratio(ink, is) >= AA, "{canvas}: {is:?} {ink:?}");
    }
}

/// A reader looks at an insight in another theme: all of it wears it, whatever each visual wore, its text reads, and the
/// design comes back as it was.
#[test]
fn a_reader_looks_at_the_insight_in_another_theme_and_back() {
    let designed: Insight = serde_json::from_value(serde_json::json!({
        "format": 1, "id": "i", "name": "I",
        "pages": [{ "id": "p", "name": "P", "visuals": [
            { "id": "a", "type": "column", "title": "A", "query": "q", "layout": {}, "style": { "theme": "neon", "radius": 3, "hover": "tilt", "colors": ["#123456"] } },
            { "id": "b", "type": "column", "title": "B", "query": "q", "layout": {}, "style": { "ink": "#ffffff", "bg": "#000000", "opacity": 0.0, "enter": "zoom" } },
            { "id": "c", "type": "column", "title": "C", "query": "q", "layout": {} }
        ] }],
        "theme": { "look": "midnight", "card": "#101010", "ink": "#ffffff", "canvas": { "kind": "color", "color": "#010203" },
            "themes": [{ "name": "house", "css": ".visual { background: #ffeedd; }" }, { "name": "paper", "css": ".visual { background: #ffffff; }" }] }
    }))
    .unwrap();
    let dress = Dress::of(&designed.theme, &designed.pages);
    let offered = dress.offers();
    let names: Vec<&str> = offered.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["house", "paper", "glass", "midnight", "aurora", "neon", "ocean", "sunset", "executive"], "its own first, and in place of a built-in one of the same name");
    assert_eq!(offered[0].1[1], "#ffeedd");
    let mut seen = designed.clone();
    for name in names {
        dress.wear(&mut seen.theme, &mut seen.pages, Some(name)).unwrap();
        let plain = Theme { look: Some(name.into()), themes: designed.theme.themes.clone(), ..Theme::default() };
        assert_eq!(look::canvas(&seen.theme), look::canvas(&plain), "{name}: the page behind");
        for v in &seen.pages[0].visuals {
            let worn = look::resolve(&seen.theme, v.style.as_ref());
            let theirs = look::resolve(&plain, None);
            assert_eq!((&worn.bg, &worn.ink, &worn.layers, &worn.colors, worn.opacity), (&theirs.bg, &theirs.ink, &theirs.layers, &theirs.colors, theirs.opacity), "{name}, {}", v.id);
            assert!(contrast::look_colors(&seen.theme, &worn).ratio >= AA, "{name}, {}: its text reads", v.id);
        }
        let first = seen.pages[0].visuals[0].style.as_ref().unwrap();
        assert_eq!((first.radius, first.hover), (Some(3.0), Some(Hover::Tilt)), "the shape and the movement of its own");
    }
    assert!(dress.wear(&mut seen.theme, &mut seen.pages, Some("nope")).unwrap_err().contains("is not a theme"));
    dress.wear(&mut seen.theme, &mut seen.pages, None).unwrap();
    assert_eq!(seen, designed);
}

#[test]
fn a_theme_says_how_many_stars_pass() {
    let text = ".canvas {\n  --animation: stars 12s 0.9 120 #ffffff;\n}\n";
    let l = look::css::read(text).unwrap();
    assert_eq!((l.canvas.stars, l.canvas.seconds, l.canvas.colors.len()), (Some(120), Some(12.0), 1));
    assert_eq!(look::css::write(&l), text);
    assert!(look::css::read(".canvas { --animation: aurora 12s 0.9 120; }").is_err(), "only stars are counted");
    assert_eq!(look::css_problems(".canvas { --animation: stars 12s 0.9 900; }").len(), 1);
}
