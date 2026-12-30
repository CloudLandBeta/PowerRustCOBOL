// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 125: what the part draws and tells the host for a visual with a look: gradients, opacity, corners, shadow and
//! glow on the marks; CSS, background animation, movement and place for its card.

use cobolt_insight::fields::Catalog;
use cobolt_insight::look::BUILT_IN;
use cobolt_insight::model::{DataSource, FormFactor, Free, Insight, SemanticModel, Style};
use cobolt_insight::player::PlayerDoc;
use cobolt_web_part_insight::{DrawRequest, Player};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../examples/PowerInsights");

fn player(change: impl FnOnce(&mut Insight)) -> Player {
    let read = |rel: &str| std::fs::read_to_string(format!("{EXAMPLE}/{rel}")).unwrap();
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    change(&mut insight);
    Player::open(&PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()).unwrap()
}

fn cases() -> Vec<(String, DrawRequest)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/cases.json")).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    doc["cases"].as_array().unwrap().iter().take(12).map(|c| (c["file"].as_str().unwrap().to_string(), DrawRequest::from_json(c).unwrap())).collect()
}

fn style(json: Value) -> Style {
    serde_json::from_value(json).unwrap()
}

fn dress(json: Value) -> Player {
    let s = style(json);
    player(|i| i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).for_each(|v| v.style = Some(s.clone())))
}

#[test]
fn the_marks_wear_their_gradients_corners_shadow_and_glow() {
    let p = dress(json!({
        "colors": ["#ff0000", "#00ff00"],
        "fills": [{"angle": 90, "stops": [{"color": "series", "at": 0}, {"color": "#0000ff", "alpha": 0.5, "at": 100}]}, {"kind": "radial", "stops": [{"color": "#ffffff", "at": 0}, {"color": "series", "at": 100}]}],
        "markOpacity": 0.8, "markRadius": 7,
        "markShadow": {"y": 4, "blur": 6, "color": "#000000", "alpha": 0.5},
        "markGlow": {"color": "series", "size": 10, "alpha": 0.5}
    }));
    for (file, r) in cases() {
        let m = p.draw(&r).unwrap().markup;
        assert!(!m.contains("style="), "{file}: the CSP drops a style attribute");
        if ["table.html", "kpi.svg"].contains(&file.as_str()) {
            assert!(!m.contains("<defs>"), "{file} has no marks");
            continue;
        }
        assert!(m.contains("<filter id=\"pr-") && m.contains("feOffset dx=\"0\" dy=\"4\"") && m.contains("filter=\"url(#pr-"), "{file}: {}", &m[..900.min(m.len())]);
        // Every name used is defined once.
        for used in m.split("url(#").skip(1).map(|u| u.split(')').next().unwrap()) {
            assert_eq!(m.matches(&format!("id=\"{used}\"")).count(), 1, "{file}: {used}");
        }
        if file == "bar.svg" {
            assert!(m.contains("x1=\"0\" y1=\"0.5\" x2=\"1\" y2=\"0.5\"") && m.contains("stop-color=\"#ff0000\"") && m.contains("stop-color=\"#0000ff\" stop-opacity=\"0.5\""), "{m}");
            assert!(m.contains("rx=\"7\"") && m.contains("fill-opacity=\"0.8\""));
            let marks = m.split("<g class=\"pr-iv-marks\"").nth(1).unwrap().split("</g>").next().unwrap();
            assert!(!marks.contains("<text") && m.contains("pr-iv-label"), "a label neither glows nor throws a shadow");
        }
        if file == "donut.svg" {
            assert!(m.contains("<radialGradient") && m.contains("<linearGradient"), "the slices take the gradients in turn");
        }
    }
}

#[test]
fn the_host_is_told_what_each_card_wears_and_where_it_lies() {
    let p = player(|i| {
        i.theme.look = Some("glass".into());
        let vs = &mut i.pages[0].visuals;
        vs[0].style = Some(style(json!({"theme": "neon", "idle": "float", "backdrop": {"anim": "waves", "strength": 0.3}})));
        vs[1].free.insert(FormFactor::Desktop, Free { x: 10.0, y: 900.0, w: 40.0, h: 500.0, z: 4 });
        vs[2].anim = false;
    });
    let s = p.skeleton("", FormFactor::Desktop).unwrap();
    assert!(s["canvas"].as_str().unwrap().starts_with("linear-gradient(160deg, #0b1226"), "{}", s["canvas"]);
    assert!(s["backdrop"]["html"].as_str().unwrap().contains("pr-bd-aurora") && s["backdrop"]["seconds"] == 36.0);
    assert_eq!(s["bottom"], 1400.0);
    let card = |n: usize| s["cards"].as_array().unwrap().iter().find(|c| c["visual"] == ["v-kpi-rev", "v-kpi-mar", "v-kpi-ord"][n]).unwrap().clone();
    let neon = card(0);
    assert_eq!((&neon["look"]["hover"], &neon["look"]["ease"], &neon["look"]["idle"], &neon["look"]["ms"]), (&json!("tilt"), &json!("spring"), &json!("float"), &json!(900.0)));
    assert!(neon["look"]["backdrop"]["html"].as_str().unwrap().contains("pr-bd-waves") && neon["free"].is_null());
    let glass = card(1);
    assert_eq!((&glass["look"]["css"]["backdrop-filter"], &glass["free"]["z"], &glass["look"]["enter"]), (&json!("blur(16px)"), &json!(4), &json!("rise")));
    assert_eq!(s["cards"].as_array().unwrap().last().unwrap()["visual"], "v-kpi-mar", "a card off the grid is over the others");
    assert_eq!(card(2)["look"]["enter"], "none", "a visual whose animation is off does not come in");
    // Nothing set: nothing to set on the card.
    let plain = player(|_| {}).skeleton("", FormFactor::Desktop).unwrap();
    assert!(plain["cards"].as_array().unwrap().iter().all(|c| c["look"]["css"] == json!({}) && c["look"]["enter"] == "grow" && c["look"]["backdrop"].is_null() && c["free"].is_null()));
    assert!(plain["canvas"].is_null() && plain["backdrop"].is_null());
}

/// Every theme draws every kind, and a label on a slice reads on both ends of its gradient, or as well as black or white can.
#[test]
fn every_theme_draws_every_visual() {
    for (name, _) in BUILT_IN {
        let p = player(|i| i.theme.look = Some(name.into()));
        for (file, r) in cases() {
            let d = p.draw(&r).unwrap_or_else(|e| panic!("{name} {file}: {e}"));
            assert!(!d.markup.contains("NaN") && !d.markup.contains("inf"), "{name} {file}");
        }
    }
}

#[test]
fn values_follow_each_other_and_a_spring_goes_past_the_end() {
    let widths = |p: &Player, t: f64| -> Vec<f64> {
        let (_, mut r) = cases().remove(3);
        r.t = t;
        p.draw(&r).unwrap().markup.split("<rect data-key=").skip(1).map(|x| x.split(" width=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap()).collect()
    };
    let after = dress(json!({"stagger": true}));
    let (half, end) = (widths(&after, 0.5), widths(&after, 1.0));
    assert!((half[0] - end[0]).abs() < 0.1 && *half.last().unwrap() == 0.0, "the first is there when the last starts: {half:?} {end:?}");
    let spring = dress(json!({"ease": "spring"}));
    assert!((0..100).any(|i| widths(&spring, f64::from(i) / 100.0)[0] > end[0] + 0.5));
    assert_eq!(widths(&spring, 1.0), end);
    // The other entrances move the finished picture: the values are there from the first frame.
    assert_eq!(widths(&dress(json!({"enter": "rise"})), 0.0), end);
}

/// The page's Theme button: offered when the insight allows it, and the cards, the marks and the page change with it.
#[test]
fn a_reader_changes_the_theme_when_the_insight_allows_it() {
    assert_eq!(player(|_| {}).summary()["themes"], json!([]));
    let mut p = player(|i| i.change_theme = true);
    let offered = p.summary()["themes"].clone();
    assert_eq!(offered.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), BUILT_IN.map(|(n, _)| n));
    assert_eq!(offered[7]["colors"], json!(["#f4efe6", "#fffdf8", "#35524a"]), "the page, a card and the first series of Paper");
    let page = p.summary()["pages"][0]["id"].as_str().unwrap().to_string();
    let (_, r) = cases().swap_remove(0);
    let look = |p: &Player| (p.skeleton(&page, FormFactor::Desktop).unwrap(), p.draw(&r).unwrap().markup);
    let designed = look(&p);
    p.wear(Some("paper")).unwrap();
    let paper = look(&p);
    assert_eq!((&paper.0["ground"], &paper.0["dark"]), (&json!("#f4efe6"), &json!(false)));
    assert!(paper.0["cards"].as_array().unwrap().iter().all(|c| c["colors"]["card"] == "#fffdf8"), "{}", paper.0["cards"]);
    assert_ne!(paper.1, designed.1);
    assert!(p.wear(Some("nope")).is_err());
    assert_eq!(look(&p), paper, "one it has not changes nothing");
    p.wear(None).unwrap();
    assert_eq!(look(&p), designed);
}

/// Passing stars (operator, 2026-12-29): each at its own speed, the biggest four times a dot, some with a glow, and comets.
#[test]
fn passing_stars_differ_in_speed_and_size_and_are_as_many_as_asked() {
    let html = |n: Option<u32>| {
        let p = player(|i| {
            i.theme.look = Some("glass".into());
            i.pages[0].visuals[0].style = Some(style(json!({"backdrop": {"anim": "stars", "colors": ["#ffffff", "#4cc9f0"], "seconds": 12.0, "strength": 0.9, "stars": n}})));
        });
        let s = p.skeleton("", FormFactor::Desktop).unwrap();
        let b = s["cards"].as_array().unwrap().iter().find(|c| c["visual"] == "v-kpi-rev").unwrap()["look"]["backdrop"].clone();
        assert_eq!((&b["seconds"], &b["strength"]), (&json!(12.0), &json!(0.9)));
        b["html"].as_str().unwrap().to_string()
    };
    if let Ok(to) = std::env::var("PRC_LOOK_STARS") {
        std::fs::write(to, html(Some(90))).unwrap();
    }
    for n in [None, Some(5), Some(200)] {
        let h = html(n);
        assert!(h.contains("pr-bd-stars") && !h.contains("style="), "the page's CSP drops a style attribute: {h}");
        let stars: Vec<Vec<f64>> = h.split("<i").skip(1).map(|t| t.split("data-fly=\"").nth(1).unwrap().split(' ').take(4).map(|v| v.parse().unwrap()).collect()).collect();
        assert_eq!(stars.len(), n.unwrap_or(60) as usize);
        let mut turns: Vec<String> = stars.iter().map(|s| s[2].to_string()).collect();
        turns.sort();
        turns.dedup();
        assert_eq!(turns.len(), stars.len(), "each at its own speed");
        assert!(stars.iter().all(|s| (0.0..=100.0).contains(&s[0]) && (1.0..=4.0).contains(&s[1]) && s[2] > 0.3 && (0.0..=1.0).contains(&s[3])), "{stars:?}");
        if stars.len() > 50 {
            assert!(stars.iter().any(|s| s[1] < 1.05) && stars.iter().any(|s| s[1] > 3.4), "from a dot to near four times one");
        }
        assert!(h.contains("pr-bd-glow") && h.matches("<b ").count() == 2, "{h}");
    }
}
