// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T22: each of the eight visuals, drawn from fixed rows (the example's own totals), is the
//! stored golden file, byte for byte; so are a frame of an update tween and a highlighted line.
//!
//! ```text
//! cargo test --manifest-path crates/cobolt-web-player/Cargo.toml -p cobolt-web-part-insight --test visuals -- --nocapture
//! UPDATE_GOLDEN=1 …   # writes the golden files again, after a change meant to alter the pictures
//! ```
//!
//! The golden files are SVG (the table, HTML): open `tests/golden/index.html` to look at them all.

use std::path::PathBuf;

use cobolt_insight::fields::Catalog;
use cobolt_insight::contrast::{self, Rgb, AA};
use cobolt_insight::model::{Color, DataSource, Insight, SemanticModel, Style, Theme};
use cobolt_insight::player::{Answered, PlayerDoc};
use cobolt_web_part_insight::visuals::{kind_name, DRAWN};
use cobolt_web_part_insight::{DrawRequest, Player};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../examples/PowerInsights");

fn player() -> Player {
    player_with(|_| {})
}

/// The example's player, with `change` made to its insight first.
fn player_with(change: impl FnOnce(&mut Insight)) -> Player {
    let read = |rel: &str| std::fs::read_to_string(format!("{EXAMPLE}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    change(&mut insight);
    Player::open(&PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()).unwrap()
}

fn answer(columns: &[&str], rows: Value) -> Answered {
    Answered { status: "00".into(), columns: columns.iter().map(|c| c.to_string()).collect(), rows: serde_json::from_value(rows).unwrap(), ..Answered::default() }
}

/// The golden cases, shared with the browser host's test (`tests/golden/cases.json`): each a draw request and the
/// golden file it must equal. The first eight are one of each kind Phase 1 draws; then a frame of the column chart's
/// update tween and the line with March highlighted.
fn golden_cases() -> Vec<Value> {
    let text = std::fs::read_to_string(golden_dir().join("cases.json")).expect("tests/golden/cases.json");
    let doc: Value = serde_json::from_str(&text).expect("cases.json is JSON");
    doc["cases"].as_array().expect("cases.json has cases").clone()
}

/// `(name, page, visual, answer, width, height)`: one of each kind Phase 1 draws, from the shared cases.
fn cases() -> Vec<(String, String, String, Answered, f64, f64)> {
    golden_cases()
        .iter()
        .take(8)
        .map(|c| {
            let r = DrawRequest::from_json(c).unwrap_or_else(|e| panic!("{c}: {e}"));
            let name = c["file"].as_str().unwrap().split('.').next().unwrap().to_string();
            (name, r.page, r.visual, r.answer, r.width, r.height)
        })
        .collect()
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// Compare `markup` with the golden file `name`, or write it when `UPDATE_GOLDEN` is set.
fn golden(name: &str, markup: &str) -> Result<(), String> {
    let path = golden_dir().join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden_dir()).unwrap();
        std::fs::write(&path, format!("{markup}\n")).unwrap();
        return Ok(());
    }
    let want = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}; run with UPDATE_GOLDEN=1 to write it"))?;
    if want.trim_end() == markup {
        Ok(())
    } else {
        let at = want.chars().zip(markup.chars()).position(|(a, b)| a != b).unwrap_or(want.len().min(markup.len()));
        let from = at.saturating_sub(60);
        Err(format!("{name} differs at character {at}:\n  golden: …{}…\n  now:    …{}…", want.chars().skip(from).take(140).collect::<String>(), markup.chars().skip(from).take(140).collect::<String>()))
    }
}

/// No element of `markup` carries an attribute twice (the XML rule a standalone SVG must keep).
fn well_formed(name: &str, markup: &str) -> Result<(), String> {
    for tag in markup.split('<').skip(1) {
        let head = tag.split('>').next().unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        for attr in head.split_whitespace().skip(1).filter_map(|a| a.split_once('=').map(|(n, _)| n)) {
            if !seen.insert(attr) {
                return Err(format!("{name}: <{head}> has {attr} twice"));
            }
        }
    }
    Ok(())
}

fn request(page: &str, visual: &str, a: &Answered, w: f64, h: f64) -> DrawRequest {
    DrawRequest { page: page.into(), visual: visual.into(), answer: a.clone(), width: w, height: h, t: 1.0, ..DrawRequest::default() }
}

/// Spec 118 T22: what a licence asks to show is under every kind of visual, inside the size asked for, as text.
#[test]
fn every_visual_shows_the_credits_of_its_answer() {
    let p = player();
    for (name, page, visual, a, w, h) in cases() {
        assert!(!p.draw(&request(&page, &visual, &a, w, h)).unwrap().markup.contains("pr-iv-credit"), "{name}: none asked");
        let a = Answered { credits: vec!["© OpenStreetMap contributors, ODbL 1.0".into(), "A <b> & c".into()], ..a };
        let drawn = p.draw(&request(&page, &visual, &a, w, h)).unwrap().markup;
        let (main, credit) = drawn.split_at(drawn.find("<svg class=\"pr-iv pr-iv-credit\"").unwrap_or_else(|| panic!("{name}: {drawn}")));
        assert_eq!(credit.matches("© OpenStreetMap contributors, ODbL 1.0 · A &lt;b&gt; &amp; c").count(), 2, "{name}: {credit}");
        well_formed(&name, credit).unwrap();
        if name != "table" {
            assert!(main.contains(&format!("height=\"{}\"", h - 14.0)), "{name}: the picture leaves the line its room: {}", &main[..300.min(main.len())]);
        }
    }
}

#[test]
fn each_visual_is_its_golden_picture() {
    let p = player();
    let mut block = vec!["T22: the eight visuals, drawn from fixed rows".to_string()];
    let mut failures = Vec::new();
    let mut kinds = Vec::new();
    let mut index = String::from("<!doctype html><meta charset=\"utf-8\"><title>Spec 117 T22 golden visuals</title><body style=\"font-family:system-ui,sans-serif;background:#0a0f1d;color:#f6f8fa;margin:24px\">\n");
    let mut total_nodes = 0;
    for (name, page, visual, a, w, h) in cases() {
        let drawn = p.draw(&request(&page, &visual, &a, w, h)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let file = if name == "table" { "table.html".to_string() } else { format!("{name}.svg") };
        if let Err(e) = well_formed(&file, &drawn.markup).and_then(|_| golden(&file, &drawn.markup)) {
            failures.push(e);
        }
        kinds.push(name.clone());
        total_nodes += drawn.nodes;
        block.push(format!("  {name:<7} {visual:<10} {w:>4}×{h:<4} {:>4} nodes", drawn.nodes));
        index.push_str(&format!("<section style=\"display:inline-block;vertical-align:top;margin:8px;padding:12px;background:#131b2e;border-radius:10px;width:{w}px\"><h3 style=\"margin:0 0 6px;font-size:13px\">{name}</h3>{}</section>\n", drawn.markup));
    }
    // A frame of the column chart's update, halfway from the previous answer (half of each value); the line with March
    // highlighted.
    let shared = golden_cases();
    let (tween, highlight) = (DrawRequest::from_json(&shared[8]).unwrap(), DrawRequest::from_json(&shared[9]).unwrap());
    let (_, _, _, col, _, _) = &cases()[2];
    let mut before = col.clone();
    for row in &mut before.rows {
        row[2] = json!(row[2].as_f64().unwrap() * 0.5);
    }
    assert_eq!((shared[8]["file"].as_str(), tween.t, tween.previous.as_ref(), &tween.answer), (Some("column-tween.svg"), 0.5, Some(&before), col), "the tween case is half of each column");
    let mid = p.draw(&tween).unwrap();
    if let Err(e) = golden("column-tween.svg", &mid.markup) {
        failures.push(e);
    }
    assert_eq!((shared[9]["file"].as_str(), highlight.highlight.as_slice(), &highlight.answer), (Some("line-highlight.svg"), &["Mar".to_string()][..], &cases()[4].3), "the highlight case is the line with March");
    let lit = p.draw(&highlight).unwrap();
    if let Err(e) = well_formed("line-highlight.svg", &lit.markup).and_then(|_| golden("line-highlight.svg", &lit.markup)) {
        failures.push(e);
    }
    assert_eq!(lit.markup.matches(" pr-iv-dim\"").count(), 5 * 2, "the five other months' markers and labels are dimmed");
    index.push_str(&format!("<section style=\"display:inline-block;margin:8px;padding:12px;background:#131b2e;border-radius:10px\"><h3 style=\"margin:0 0 6px;font-size:13px\">column, update tween at t = 0.5</h3>{}</section>\n", mid.markup));
    index.push_str(&format!("<section style=\"display:inline-block;margin:8px;padding:12px;background:#131b2e;border-radius:10px\"><h3 style=\"margin:0 0 6px;font-size:13px\">line, March highlighted</h3>{}</section>\n", lit.markup));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(golden_dir().join("index.html"), index).unwrap();
    }

    assert_eq!(kinds.len(), DRAWN.len(), "one golden per kind Phase 1 draws: {}", DRAWN.iter().map(|k| kind_name(*k)).collect::<Vec<_>>().join(", "));
    block.push(format!("  {} visuals, {total_nodes} nodes; the tween frame and the highlight also match", kinds.len()));
    println!("{}", block.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn motion_enters_tweens_and_stops_under_reduce_motion() {
    let p = player();
    let (_, page, visual, a, w, h) = cases().remove(3); // the bar chart
    let at = |t: f64, reduce: bool, previous: Option<Answered>| p.draw(&DrawRequest { t, reduce_motion: reduce, previous, ..request(&page, &visual, &a, w, h) }).unwrap().markup;
    let widths = |m: &str| -> Vec<f64> {
        m.split("<rect data-key=").skip(1).map(|r| r.split("width=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap()).collect()
    };
    let (start, half, end) = (widths(&at(0.0, false, None)), widths(&at(0.5, false, None)), widths(&at(1.0, false, None)));
    assert!(start.iter().all(|w| *w == 0.0), "enter starts at the baseline: {start:?}");
    assert!(half.iter().zip(&end).all(|(h, e)| *h > 0.0 && h < e), "half way is between: {half:?} {end:?}");
    assert_eq!(widths(&at(0.0, true, None)), end, "reduce motion draws the final picture at once");
    // An update starts where the previous answer was.
    let mut before = a.clone();
    before.rows[0][1] = json!(12000);
    let from = widths(&at(0.0, false, Some(before.clone())));
    let ratio = from[0] / end[0];
    assert!((ratio - 12000.0 / 24223.0).abs() < 0.01, "the Web bar starts at its old value: {ratio}");
    assert_eq!(from[1], end[1], "a value that did not change does not move");
    // A visual whose animation is off never moves either.
    let still = player_with(|i| i.pages[0].visuals.iter_mut().for_each(|v| v.anim = false));
    assert_eq!(widths(&still.draw(&DrawRequest { t: 0.0, ..request(&page, &visual, &a, w, h) }).unwrap().markup), end);
}

#[test]
fn what_cannot_be_drawn_says_why() {
    let p = player();
    let a = answer(&["channel", "revenue"], json!([["Web", 1]]));
    let err = |visual: &str, page: &str, a: &Answered| p.draw(&request(page, visual, a, 300.0, 200.0)).unwrap_err();
    assert_eq!(err("v-tree", "regions", &a), "treemap visuals are drawn from a later phase (plan D8).");
    assert_eq!(err("v-line", "overview", &a), "The answer has no column month (it has channel, revenue).");
    assert_eq!(err("v-nope", "overview", &a), "Page overview has no visual v-nope.");
    // Text from the data is text: a category cannot become markup.
    let evil = answer(&["channel", "revenue"], json!([["<script>alert(1)</script>", 5], ["A&B \"q\"", 3]]));
    for (visual, page) in [("v-bar", "overview"), ("v-donut", "overview"), ("v-table", "overview")] {
        let m = p.draw(&request(page, visual, &evil, 400.0, 260.0)).map(|d| d.markup).unwrap_or_else(|e| e);
        assert!(!m.contains("<script"), "{visual}: {m}");
    }
}

/// `#rrggbb` as a color.
fn hex(s: &str) -> Rgb {
    let h = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap();
    [h(1), h(3), h(5)]
}

/// The value of attribute `name` in the tag that starts at `tag`.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let head = &tag[..tag.find('>').unwrap_or(tag.len())];
    let at = head.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&head[at..at + head[at..].find('"')?])
}

/// Every text color in `markup`, with what it is read against: `(color, background, text)`. SVG text and
/// tspans by their `fill` (a label on a donut slice against the slice as drawn: its color at its opacity
/// over the card).
fn text_colors(markup: &str, card: Rgb) -> Vec<(Rgb, Rgb, String)> {
    let mut out = Vec::new();
    let donut = markup.contains("pr-iv-donut");
    for (i, _) in markup.match_indices('<').filter(|(i, _)| markup[*i..].starts_with("<text ") || markup[*i..].starts_with("<tspan ")) {
        let tag = &markup[i..];
        let Some(fill) = attr(tag, "fill").filter(|f| f.starts_with('#')) else { continue };
        let on_mark = donut && attr(tag, "class").is_some_and(|c| c.contains("pr-iv-label"));
        let under = if on_mark {
            let poly = &markup[markup[..i].rfind("<polygon ").expect("a label on a slice follows it")..];
            let alpha = attr(poly, "opacity").map_or(1.0, |o| o.parse().unwrap());
            contrast::blend(hex(attr(poly, "fill").unwrap()), card, alpha)
        } else {
            card
        };
        let text = &tag[tag.find('>').unwrap() + 1..];
        out.push((hex(fill), under, text[..text.find('<').unwrap_or(0)].to_string()));
    }
    assert!(!markup.contains("style="), "no style attribute: the host's CSP is style-src 'self'");
    out
}

/// A18 on what the part actually draws: every text color of every visual, on five themes and a visual's
/// own card, with no highlight, its first category highlighted, and its second (so the first is dimmed),
/// reads at 4.5:1 or more against what lies under it.
#[test]
fn every_drawn_text_keeps_4_5_to_1() {
    let theme = |card: &str| Theme { card: Color::parse(card), ..Theme::default() };
    let themes: Vec<(&str, Theme, Option<Style>)> = vec![
        ("white", Theme::default(), None),
        ("cream", theme("#fdf6e3"), None),
        ("dark", theme("#0d1117"), None),
        ("blue", theme("#2563eb"), None),
        ("mid grey", theme("#777777"), None),
        ("violet card", theme("#fdf6e3"), Some(Style { bg: Color::parse("#7c3aed"), ..Style::default() })),
    ];
    let (mut checked, mut lowest) = (0usize, (f64::MAX, String::new()));
    for (name, t, style) in &themes {
        let p = player_with(|i| {
            i.theme = t.clone();
            if let Some(st) = style {
                i.pages.iter_mut().flat_map(|pg| pg.visuals.iter_mut()).for_each(|v| v.style = Some(st.clone()));
            }
        });
        let card = contrast::card_colors(t, style.as_ref()).card;
        for (case, page, visual, a, w, h) in cases() {
            let cat = |k: usize| a.rows.get(k).and_then(|r| r.first()).and_then(|c| c.as_str()).map(str::to_string);
            for highlight in [None, cat(0), cat(1)] {
                let mut r = request(&page, &visual, &a, w, h);
                r.highlight = highlight.clone().into_iter().collect();
                let drawn = p.draw(&r).unwrap();
                let mut texts = text_colors(&drawn.markup, card);
                // The table's text takes the card's ink, and its headers and dimmed rows the muted tone, from insight.css.
                if drawn.markup.contains("pr-iv-table") {
                    assert_eq!(hex(&drawn.colors.card), card);
                    texts.push((hex(&drawn.colors.ink), card, "(table cells)".into()));
                    texts.push((hex(&drawn.colors.muted), card, "(table headers, dimmed rows)".into()));
                }
                for (fg, bg, text) in texts {
                    let ratio = contrast::ratio(fg, bg);
                    let at = format!("{name} · {case} · highlight {highlight:?} · {text:?} {} on {}", contrast::hex(fg), contrast::hex(bg));
                    assert!(ratio >= AA, "{at}: {ratio:.2}:1");
                    checked += 1;
                    if ratio < lowest.0 {
                        lowest = (ratio, at);
                    }
                }
            }
        }
    }
    println!("A18 in the part: {checked} drawn texts, all at least 4.5:1; the lowest is {:.2}:1 ({})", lowest.0, lowest.1);
    assert!(checked > 1000, "the walk found the texts ({checked})");
}

/// The skeleton paints the canvas and each card in the theme's colors.
#[test]
fn the_skeleton_wears_the_theme() {
    let p = player_with(|i| {
        i.theme.canvas.color = Color::parse("#101830");
        i.theme.card = Color::parse("#0d1117");
    });
    let s = p.skeleton("", cobolt_insight::model::FormFactor::Desktop).unwrap();
    assert_eq!(s["canvas"], "#101830", "the canvas");
    let card = &s["cards"][0]["colors"];
    assert_eq!((card["card"].as_str(), card["ink"].as_str()), (Some("#0d1117"), Some("#f6f8fa")), "a dark card gets the near-white ink");
    assert!(!s["html"].as_str().unwrap().contains("style="));
}

/// The KPI's change against its reference: the arrow says which way, the color whether that is good, by
/// the Value's *Better when* in the model. Revenue is better up; set it down and the same numbers turn
/// from bad news to good, the arrow staying where the value is.
#[test]
fn a_kpi_colors_its_change_by_which_way_the_measure_is_better() {
    use cobolt_insight::model::semantic::Better;
    let read = |rel: &str| std::fs::read_to_string(format!("{EXAMPLE}/{rel}")).unwrap();
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let gap = |better: Better, rows: Value| -> (String, String) {
        let mut model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
        model.measures.iter_mut().find(|m| m.name == "revenue").unwrap().better = better;
        let doc = PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap();
        let json = doc.to_json();
        let told: Vec<String> = serde_json::from_str::<Value>(&json).unwrap()["fields"].as_object().unwrap().values().flat_map(|f| f.as_array().unwrap().clone()).filter(|f| f.get("better").is_some()).map(|f| format!("{}={}", f["name"].as_str().unwrap(), f["better"].as_str().unwrap())).collect();
        // The example's model has cost better down already; revenue is told only when it is set down.
        assert!(told.iter().all(|t| t == "cost=down" || t == "revenue=down") && told.contains(&"cost=down".to_string()), "{told:?}");
        assert_eq!(told.contains(&"revenue=down".to_string()), better == Better::Down, "the page is told only when it is down: {told:?}");
        let drawn = Player::open(&json).unwrap().draw(&request("overview", "v-kpi-rev", &answer(&["revenue", "target"], rows), 280.0, 120.0)).unwrap();
        let tspan = drawn.markup.split("<tspan fill=\"").nth(1).expect("a change against the reference");
        let (fill, rest) = tspan.split_once('"').unwrap();
        (rest.split('>').nth(1).unwrap().chars().take(1).collect(), fill.to_string())
    };
    let (below, above) = (json!([[72225, 73800]]), json!([[75000, 73800]]));
    let (up_below, up_above) = (gap(Better::Up, below.clone()), gap(Better::Up, above.clone()));
    let (down_below, down_above) = (gap(Better::Down, below), gap(Better::Down, above));
    let (good, bad) = (up_above.1.clone(), up_below.1.clone());
    assert_ne!(good, bad);
    assert_eq!(up_below, ("▼".into(), bad.clone()), "revenue under target: bad news");
    assert_eq!(up_above, ("▲".into(), good.clone()));
    assert_eq!(down_below, ("▼".into(), good), "better down: under the reference is good news, the arrow still down");
    assert_eq!(down_above, ("▲".into(), bad));
}

/// T53's leftover: a measure the visual adds up its own way is named so wherever it shows, not only in the
/// title. A table's header, here: the visual's caption, in the language it was made in; without one, the
/// aggregation's own words; a slot that follows the model, the label alone.
#[test]
fn a_measure_added_up_another_way_says_so_in_the_table_header() {
    use cobolt_insight::model::semantic::Aggregation;
    let header = |change: &dyn Fn(&mut cobolt_insight::model::insight::Visual)| -> String {
        let p = player_with(|i| {
            let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-table").unwrap();
            change(v);
        });
        let a = answer(&["channel", "revenue", "margin", "orders"], json!([["Web", 24223, 9484.23, 111]]));
        let markup = p.draw(&request("overview", "v-table", &a, 620.0, 300.0)).unwrap().markup;
        markup.split("<thead>").nth(1).unwrap().split("</thead>").next().unwrap().to_string()
    };
    let column = |key: &str| key.to_string();
    let plain = header(&|_| {});
    assert!(plain.contains(">Revenue</th>"), "{plain}");
    let avg = header(&|v| {
        v.agg.insert(column("measure"), Aggregation::Avg);
    });
    assert!(avg.contains(">Average of Revenue</th>") && avg.contains(">Margin</th>"), "only the slot that adds up its own way: {avg}");
    let pt = header(&|v| {
        v.agg.insert(column("measure"), Aggregation::Avg);
        v.captions.insert(column("measure"), "Média de {}".into());
    });
    assert!(pt.contains(">Média de Revenue</th>"), "{pt}");
}
