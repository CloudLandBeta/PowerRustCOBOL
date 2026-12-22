// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T23, A18: with *Auto* text, every text element on every card and on every filled mark has
//! a contrast ratio of at least 4.5:1, over every visual, the sample themes and three cross-filter states.
//!
//! ```text
//! cargo test -p cobolt-insight --test contrast -- --nocapture
//! ```

use cobolt_insight::contrast::{
    auto_ink, blend, card_colors, describe, ink_on_mark, palette, ratio, status_colors, tone, Rgb, AA, BLACK, DIM_ALPHA, NEAR_BLACK, NEAR_WHITE, WHITE,
};
use cobolt_insight::model::{Color, Insight, Style, Theme, VisualKind};
use cobolt_insight::validate::contrast_warnings;

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");

/// The sample themes: unset, the spec's cream, a dark card, a saturated blue, and a mid grey (the card
/// where neither soft ink reaches 4.5:1), plus a theme whose visuals override the card.
fn themes() -> Vec<(&'static str, Theme, Option<Style>)> {
    let theme = |card: Option<&str>| Theme { card: card.map(|c| Color::parse(c).unwrap()), ..Theme::default() };
    vec![
        ("unset", theme(None), None),
        ("cream", theme(Some("#fdf6e3")), None),
        ("dark", theme(Some("#0d1117")), None),
        ("blue", theme(Some("#2563eb")), None),
        ("mid grey", theme(Some("#777777")), None),
        ("violet visual", theme(Some("#fdf6e3")), Some(Style { bg: Color::parse("#7c3aed"), ..Style::default() })),
    ]
}

/// The cross-filter states, as the opacity each mark is drawn at: none, this category selected (the
/// others dimmed), another selected (this one dimmed).
const STATES: [(&str, f64); 3] = [("no selection", 1.0), ("selected", 1.0), ("dimmed", DIM_ALPHA)];

#[test]
fn every_text_on_every_card_and_mark_keeps_4_5_to_1() {
    let insight = Insight::from_json(SAMPLE).unwrap();
    let visuals: Vec<_> = insight.pages.iter().flat_map(|p| &p.visuals).collect();
    let mut checked = 0usize;
    let mut worst = (f64::MAX, String::new());
    let mut check = |r: f64, what: String| {
        checked += 1;
        assert!(r >= AA, "{what}: {r:.2}:1");
        if r < worst.0 {
            worst = (r, what);
        }
    };
    for (theme_name, theme, style) in themes() {
        for v in &visuals {
            let c = card_colors(&theme, style.as_ref().or(v.style.as_ref()));
            assert!(c.auto, "the sample leaves the ink Auto");
            let (good, bad) = status_colors(c.card);
            let marks = palette(v.scheme);
            for (state, alpha) in STATES {
                let at = |role: &str| format!("{theme_name} · {} ({:?}) · {state} · {role}", v.id, v.kind);
                // On the card: the title, values, legend and cells in the ink; axis labels, captions and a
                // dimmed category's labels in its tone (text is never dimmed by opacity).
                check(ratio(c.ink, c.card), at("ink"));
                check(ratio(c.muted, c.card), at("muted"));
                if v.kind == VisualKind::Kpi {
                    check(ratio(good, c.card), at("above target"));
                    check(ratio(bad, c.card), at("below target"));
                }
                // On a filled mark: each palette color at the state's opacity over the card.
                if matches!(v.kind, VisualKind::Donut | VisualKind::Treemap | VisualKind::Heatmap | VisualKind::Column | VisualKind::Bar | VisualKind::Bar3d) {
                    for (i, m) in marks.iter().enumerate() {
                        let under = blend(*m, c.card, alpha);
                        check(ratio(ink_on_mark(*m, alpha, c.card), under), at(&format!("label on mark {i}")));
                    }
                }
            }
        }
    }
    println!(
        "A18: {} visuals × {} themes × {} cross-filter states: {checked} text colors checked, all at least 4.5:1; the lowest is {:.2}:1 ({})",
        visuals.len(),
        themes().len(),
        STATES.len(),
        worst.0,
        worst.1
    );
}

/// Every background on a 17-step grid of each channel: the Auto ink and a label on a mark always reach
/// 4.5:1, at full opacity and dimmed, on a white and a black card.
#[test]
fn auto_ink_and_mark_labels_hold_on_any_background() {
    let steps: Vec<u8> = (0..=16).map(|i| (i * 255 / 16) as u8).collect();
    let mut lowest = f64::MAX;
    for &r in &steps {
        for &g in &steps {
            for &b in &steps {
                let bg: Rgb = [r, g, b];
                let ink = auto_ink(bg);
                lowest = lowest.min(ratio(ink, bg));
                assert!(ratio(ink, bg) >= AA, "auto ink on {bg:?}");
                assert!(ratio(tone(ink, bg, AA), bg) >= AA, "tone on {bg:?}");
                for card in [WHITE, BLACK] {
                    for alpha in [1.0, DIM_ALPHA] {
                        let under = blend(bg, card, alpha);
                        assert!(ratio(ink_on_mark(bg, alpha, card), under) >= AA, "label on {bg:?} at {alpha} over {card:?}");
                    }
                }
            }
        }
    }
    println!("auto ink over {} backgrounds: lowest {lowest:.2}:1", steps.len().pow(3));
}

#[test]
fn the_rules_read_as_the_spec_says() {
    // Near-white or near-black, whichever contrasts more.
    assert_eq!(auto_ink(WHITE), NEAR_BLACK);
    assert_eq!(auto_ink([13, 17, 23]), NEAR_WHITE);
    // The tone is lighter than the ink on white but keeps 4.5:1.
    let t = tone(NEAR_BLACK, WHITE, AA);
    assert!(t[0] > NEAR_BLACK[0] && ratio(t, WHITE) >= AA && ratio(t, WHITE) < 5.0, "{t:?} {:.2}", ratio(t, WHITE));
    // A custom pair below AA is kept and flagged; the inspector says it.
    let theme = Theme { card: Color::parse("#ffffff"), ink: Color::parse("#bbbbbb"), ..Theme::default() };
    let c = card_colors(&theme, None);
    assert!(!c.auto && c.flagged() && c.ink == [0xbb, 0xbb, 0xbb]);
    assert_eq!(describe(c.ratio), "Contrast 1.9:1 · below WCAG AA");
    assert_eq!(describe(ratio(NEAR_BLACK, WHITE)), "Contrast 15.7:1 · passes WCAG AAA");
    assert_eq!(describe(5.2), "Contrast 5.2:1 · passes WCAG AA");
    // A visual's colors win over the theme's.
    let style = Style { bg: Color::parse("#0d1117"), ..Style::default() };
    assert_eq!(card_colors(&Theme::default(), Some(&style)).ink, NEAR_WHITE);
    // A dark card gets the light green and red.
    let (good, bad) = status_colors([13, 17, 23]);
    assert!(good[1] > 150 && bad[0] > 200, "{good:?} {bad:?}");
}

#[test]
fn publish_warns_of_a_custom_pair_below_aa() {
    let mut insight = Insight::from_json(SAMPLE).unwrap();
    assert!(contrast_warnings(&insight).is_empty(), "the sample's Auto ink reads everywhere");
    // One card with a custom ink too dark for the default dark card (T45): one warning, naming it.
    let v = &mut insight.pages[0].visuals[0];
    let id = v.id.clone();
    v.style = Some(Style { ink: Color::parse("#2a2f3a"), ..Style::default() });
    let w = contrast_warnings(&insight);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].path.contains(&id) && w[0].message.contains("below WCAG AA"), "{}", w[0]);
    // A theme ink below AA: one warning for the theme, none repeated for cards that only inherit it.
    insight.pages[0].visuals[0].style = None;
    insight.theme.ink = Color::parse("#333333");
    let w = contrast_warnings(&insight);
    assert_eq!(w.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["theme"]);
}
