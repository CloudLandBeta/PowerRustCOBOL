// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T22 and M15: each of the visuals, drawn from fixed rows (the example's own totals), is the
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
use cobolt_insight::model::{Color, DataSource, Insight, SemanticModel, Style, Theme, View3d};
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
/// golden file it must equal. The first twelve are one of each kind the example has; then a frame of the column chart's
/// update tween and the line with March highlighted.
fn golden_cases() -> Vec<Value> {
    let text = std::fs::read_to_string(golden_dir().join("cases.json")).expect("tests/golden/cases.json");
    let doc: Value = serde_json::from_str(&text).expect("cases.json is JSON");
    doc["cases"].as_array().expect("cases.json has cases").clone()
}

/// The kinds the example draws: all but the word cloud, the narrative, the map and the pivot table, which have tests of their own.
const IN_EXAMPLE: usize = DRAWN.len() - 4;

/// `(name, page, visual, answer, width, height)`: one of each kind the player draws, from the shared cases.
fn cases() -> Vec<(String, String, String, Answered, f64, f64)> {
    golden_cases()
        .iter()
        .take(IN_EXAMPLE)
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
    let mut block = vec!["T22, M15: the example's visuals, drawn from fixed rows".to_string()];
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
        block.push(format!("  {name:<8} {visual:<10} {w:>4}×{h:<4} {:>4} nodes", drawn.nodes));
        index.push_str(&format!("<section style=\"display:inline-block;vertical-align:top;margin:8px;padding:12px;background:#131b2e;border-radius:10px;width:{w}px\"><h3 style=\"margin:0 0 6px;font-size:13px\">{name}</h3>{}</section>\n", drawn.markup));
    }
    // A frame of the column chart's update, halfway from the previous answer (half of each value); the line with March
    // highlighted.
    let shared = golden_cases();
    let (tween, highlight) = (DrawRequest::from_json(&shared[12]).unwrap(), DrawRequest::from_json(&shared[13]).unwrap());
    let (_, _, _, col, _, _) = &cases()[2];
    let mut before = col.clone();
    for row in &mut before.rows {
        row[2] = json!(row[2].as_f64().unwrap() * 0.5);
    }
    assert_eq!((shared[12]["file"].as_str(), tween.t, tween.previous.as_ref(), &tween.answer), (Some("column-tween.svg"), 0.5, Some(&before), col), "the tween case is half of each column");
    let mid = p.draw(&tween).unwrap();
    if let Err(e) = golden("column-tween.svg", &mid.markup) {
        failures.push(e);
    }
    assert_eq!((shared[13]["file"].as_str(), highlight.highlight.as_slice(), &highlight.answer), (Some("line-highlight.svg"), &["Mar".to_string()][..], &cases()[4].3), "the highlight case is the line with March");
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

    assert_eq!(kinds.len(), IN_EXAMPLE, "one golden per kind the player draws: {}", DRAWN.iter().map(|k| kind_name(*k)).collect::<Vec<_>>().join(", "));
    block.push(format!("  {} visuals, {total_nodes} nodes; the tween frame and the highlight also match", kinds.len()));
    println!("{}", block.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// BUG-025: with one measure, a column stands over its label (a bar beside it), and the one as tall as the chart keeps
/// its value.
#[test]
fn a_column_stands_over_its_label_and_the_tallest_keeps_its_value() {
    let p = player_with(|i| i.pages[0].visuals.iter_mut().filter(|v| v.id == "v-bar").for_each(|v| v.kind = cobolt_insight::model::VisualKind::Column));
    let a = answer(&["channel", "revenue"], json!([["Web", 40], ["Retail", 60]]));
    let numbers = |m: &str, tag: &str, attr: &str| -> Vec<f64> { m.split(tag).skip(1).map(|r| r.split(&format!(" {attr}=\"")).nth(1).unwrap().split('"').next().unwrap().parse().unwrap()).collect() };
    let names = |m: &str| m.split("pr-iv-categories").nth(1).unwrap().split("</g>").next().unwrap().to_owned();

    let column = p.draw(&request("overview", "v-bar", &a, 560.0, 300.0)).unwrap().markup;
    let (at, wide) = (numbers(&column, "<rect data-key=", "x"), numbers(&column, "<rect data-key=", "width"));
    let middles: Vec<f64> = at.iter().zip(&wide).map(|(x, w)| x + w / 2.0).collect();
    let labels = numbers(&names(&column), "<text", "x");
    assert!(middles.len() == 2 && middles.iter().zip(&labels).all(|(m, l)| (m - l).abs() < 0.1), "columns at {middles:?}, their names at {labels:?}");
    let values: Vec<&str> = column.split("pr-iv-label").skip(1).map(|r| r.split('>').nth(1).unwrap().split('<').next().unwrap()).collect();
    assert_eq!(values, ["40", "60"], "{column}");

    let bar = player().draw(&request("overview", "v-bar", &a, 380.0, 240.0)).unwrap().markup;
    let (at, tall) = (numbers(&bar, "<rect data-key=", "y"), numbers(&bar, "<rect data-key=", "height"));
    let labels = numbers(&names(&bar), "<text", "y");
    assert!(at.iter().zip(&tall).zip(&labels).all(|((y, h), l)| (y + h / 2.0 - l).abs() < 5.0), "bars at {at:?} of {tall:?}, their names at {labels:?}");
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
    assert_eq!(err("v-scatter", "regions", &a), "The answer has no column margin (it has channel, revenue).");
    // A file may leave out the second dimension the rows of these two come from.
    let bare = player_with(|i| i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).for_each(|v| v.dim2 = None));
    for visual in ["v-heat", "v-3d"] {
        assert_eq!(bare.draw(&request("overview", visual, &a, 300.0, 200.0)).unwrap_err(), "Choose the visual's Rows.");
    }
    assert_eq!(err("v-line", "overview", &a), "The answer has no column month (it has channel, revenue).");
    assert_eq!(err("v-nope", "overview", &a), "Page overview has no visual v-nope.");
    // Text from the data is text: a category cannot become markup.
    let evil = answer(&["channel", "revenue"], json!([["<script>alert(1)</script>", 5], ["A&B \"q\"", 3]]));
    for (visual, page) in [("v-bar", "overview"), ("v-donut", "overview"), ("v-table", "overview"), ("v-tree", "regions")] {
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
/// tspans by their `fill` (a label on a mark, a slice, a tile, a cell, a bubble or a box, against the mark as
/// drawn: its color at its opacity over the card).
fn text_colors(markup: &str, card: Rgb) -> Vec<(Rgb, Rgb, String)> {
    let mut out = Vec::new();
    let donut = markup.contains("pr-iv-donut");
    for (i, _) in markup.match_indices('<').filter(|(i, _)| markup[*i..].starts_with("<text ") || markup[*i..].starts_with("<tspan ")) {
        let tag = &markup[i..];
        let Some(fill) = attr(tag, "fill").filter(|f| f.starts_with('#')) else { continue };
        let text = &tag[tag.find('>').unwrap() + 1..];
        let class = attr(tag, "class").unwrap_or_default();
        let on_mark = donut && class.contains("pr-iv-label") || class.contains("pr-iv-on");
        let under = if on_mark {
            // A bubble's name is drawn after all of them, so it is found by its key; the others' label follows its mark.
            let at = if markup.contains("pr-iv-scatter") {
                markup.find(&format!("<circle data-key=\"{}\"", &text[..text.find('<').unwrap()]))
            } else {
                markup[..i].rfind(" data-key=\"").and_then(|k| markup[..k].rfind('<'))
            };
            let mark = &markup[at.expect("a label on a mark has its mark")..];
            let alpha = attr(mark, "opacity").map_or(1.0, |o| o.parse().unwrap());
            // A 3D column's color is its outline's, inside the group that holds its opacity.
            let filled = if mark.starts_with("<g ") { &mark[mark.find("<polygon ").unwrap()..] } else { mark };
            contrast::blend(hex(attr(filled, "fill").unwrap()), card, alpha)
        } else {
            card
        };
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

/// The boxes of the marks of `markup`: `(key, x0, y0, x1, y1)`, rects and circles.
fn boxes(markup: &str) -> Vec<(String, [f64; 4])> {
    let n = |t: &str, a: &str| attr(t, a).and_then(|v| v.parse::<f64>().ok());
    markup
        .match_indices(" data-key=\"")
        .map(|(k, _)| &markup[markup[..k].rfind('<').unwrap()..])
        .map(|t| {
            let b = match (n(t, "cx"), n(t, "cy"), n(t, "r")) {
                (Some(x), Some(y), Some(r)) => [x - r, y - r, x + r, y + r],
                _ => [n(t, "x").unwrap(), n(t, "y").unwrap(), n(t, "x").unwrap() + n(t, "width").unwrap(), n(t, "y").unwrap() + n(t, "height").unwrap()],
            };
            (attr(t, "data-key").unwrap().to_string(), b)
        })
        .collect()
}

/// M15: a treemap's tiles have their values' areas, the largest first, and one that is not above zero has none; they
/// move from their old places on an update.
#[test]
fn a_treemap_gives_each_category_its_share_of_the_area() {
    let p = player();
    let a = answer(&["channel", "revenue"], json!([["Small", 10], ["Big", 60], ["Mid", 30], ["None", 0], ["Minus", -5], ["Blank", null]]));
    let drawn = |r: &DrawRequest| boxes(&p.draw(r).unwrap().markup);
    let r = request("regions", "v-tree", &a, 508.0, 308.0);
    let tiles = drawn(&r);
    assert_eq!(tiles.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["Big", "Mid", "Small"]);
    for ((name, b), share) in tiles.iter().zip([0.6, 0.3, 0.1]) {
        // Each tile gives one pixel a side to the gap.
        let area = (b[2] - b[0] + 2.0) * (b[3] - b[1] + 2.0);
        assert!((area / (500.0 * 300.0) - share).abs() < 0.001, "{name}: {area}");
    }
    let before = answer(&["channel", "revenue"], json!([["Small", 60], ["Big", 10], ["Mid", 30]]));
    let old = drawn(&DrawRequest { answer: before.clone(), ..request("regions", "v-tree", &a, 508.0, 308.0) });
    let start = drawn(&DrawRequest { t: 0.0, previous: Some(before), ..request("regions", "v-tree", &a, 508.0, 308.0) });
    let find = |l: &[(String, [f64; 4])], n: &str| l.iter().find(|t| t.0 == n).unwrap().1;
    assert_eq!(find(&start, "Big"), find(&old, "Big"), "an update starts where the tile was");
    assert!(drawn(&DrawRequest { t: 0.0, ..request("regions", "v-tree", &a, 508.0, 308.0) }).iter().all(|t| t.1[0] == t.1[2]), "a tile opens from nothing");
}

/// BUG-027: a visual of a dimension and of how many rows have each of its values draws the counts, whichever kind it is,
/// from an answer whose count has a column of its own, and from an older Backend's, which names both alike.
#[test]
fn a_dimension_counted_beside_itself_draws_its_counts() {
    use cobolt_insight::model::semantic::Aggregation;
    for (page, visual) in [("overview", "v-bar"), ("overview", "v-donut"), ("overview", "v-table"), ("regions", "v-tree")] {
        let p = player_with(|i| {
            for v in i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).filter(|v| v.id == visual) {
                (v.dim, v.dim2, v.measure2, v.measure3) = (Some("channel".into()), None, None, None);
                v.measure = Some("channel".into());
                v.agg = [("measure".to_string(), Aggregation::Count)].into();
            }
        });
        for counted in ["channel_counted", "channel"] {
            let drawn = p.draw(&request(page, visual, &answer(&["channel", counted], json!([["Web", 57], ["Retail", 31]])), 560.0, 320.0)).unwrap().markup;
            for said in ["Web", "57", "Retail", "31"] {
                assert!(drawn.contains(said), "{visual}, {counted}: no {said} in {drawn}");
            }
        }
        let e = p.explain(&json!({ "page": page, "visual": visual, "answer": answer(&["channel", "channel_counted"], json!([["Web", 57], ["Retail", 31]])) })).unwrap();
        assert_eq!((e.columns.as_slice(), e.rows[0].as_slice()), (&["Channel".to_string(), "Count of Channel".to_string()][..], &["Web".to_string(), "57".to_string()][..]), "{visual}");
    }
}

/// The example's player with the treemap shown as a word cloud, and `change` made to it.
fn cloud(change: impl Fn(&mut cobolt_insight::model::Visual)) -> Player {
    player_with(|i| {
        let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-tree").unwrap();
        v.kind = cobolt_insight::model::VisualKind::Cloud;
        change(v);
    })
}

/// The words written: the name each is known by (none when it selects nothing), its text, its size, its color, its title.
fn written(m: &str) -> Vec<(Option<String>, String, f64, Rgb, String)> {
    let texts = m.split("<text ").skip(1).filter(|t| t.contains("pr-iv-word"));
    texts
        .map(|t| {
            let (head, rest) = t.split_once('>').unwrap();
            let head = format!("<text {head}");
            let title = rest.split("<title>").nth(1).unwrap().split('<').next().unwrap();
            (attr(&head, "data-key").map(str::to_string), rest.split('<').next().unwrap().to_string(), attr(&head, "font-size").unwrap().parse().unwrap(), hex(attr(&head, "fill").unwrap()), title.to_string())
        })
        .collect()
}

/// The word cloud: any dimension's values, the size going up with the square root of the measure, each selectable and
/// each readable on its card, whatever the scheme.
#[test]
fn a_word_cloud_writes_each_value_as_large_as_it_is_worth() {
    use cobolt_insight::model::insight::Scheme;
    let a = answer(&["channel", "revenue"], json!([["Web", 400], ["Retail", 100], ["Partner <x>", 25], ["None", 0], ["Blank", null]]));
    let p = cloud(|_| {});
    let drawn = p.draw(&request("regions", "v-tree", &a, 560.0, 320.0)).unwrap();
    golden("cloud.svg", &drawn.markup).unwrap();
    well_formed("cloud", &drawn.markup).unwrap();
    let words = written(&drawn.markup);
    assert_eq!(words.iter().map(|w| w.0.as_deref().unwrap()).collect::<Vec<_>>(), ["Web", "Retail", "Partner &lt;x&gt;"], "the largest first, and nothing for nothing");
    assert!((words[0].2 / words[1].2 - 2.0).abs() < 0.02 && (words[0].2 / words[2].2 - 4.0).abs() < 0.04, "four times the value is twice the size: {words:?}");
    assert_eq!(words[0].4, "Web: Revenue 400");
    for dark in [false, true] {
        for scheme in [Scheme::Spectrum, Scheme::Cool, Scheme::Warm] {
            let p = player_with(|i| {
                let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-tree").unwrap();
                (v.kind, v.scheme) = (cobolt_insight::model::VisualKind::Cloud, scheme);
                i.theme.card = Color::parse(if dark { "#101418" } else { "#ffffff" });
            });
            let d = p.draw(&request("regions", "v-tree", &a, 560.0, 320.0)).unwrap();
            for w in written(&d.markup) {
                assert!(contrast::ratio(w.3, hex(&d.colors.card)) >= AA, "{scheme:?} dark {dark}: {w:?}");
            }
        }
    }
    // One selected: the others are muted, and still read.
    let r = DrawRequest { highlight: vec!["Retail".into()], ..request("regions", "v-tree", &a, 560.0, 320.0) };
    let some = written(&p.draw(&r).unwrap().markup);
    assert_eq!((some[1].3 == words[1].3, some[0].3 == words[0].3), (true, false));
    // No room for them all: it says how many, and which.
    let many: Vec<Value> = (0..150).map(|i| json!([format!("Customer number {i}"), 1000 - i])).collect();
    let small = p.draw(&request("regions", "v-tree", &answer(&["channel", "revenue"], json!(many)), 220.0, 120.0)).unwrap().markup;
    let n = written(&small).len();
    assert!(n > 3 && small.contains(&format!(">+{}<", 150 - n)), "{n} of 150: {small}");
    // Nothing at all still draws.
    assert!(written(&p.draw(&request("regions", "v-tree", &answer(&["channel", "revenue"], json!([])), 300.0, 200.0)).unwrap().markup).is_empty());
}

/// The example's player with the treemap shown as a map of `key`, and `change` made to its insight.
fn map(key: Option<&str>, labels: bool, change: impl Fn(&mut Insight)) -> Player {
    player_with(|i| {
        change(i);
        let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-tree").unwrap();
        (v.kind, v.map, v.labels) = (cobolt_insight::model::VisualKind::Map, key.map(str::to_string), labels);
    })
}

/// The regions with a value: the name each is known by, its color and what its tooltip says.
fn shaded(m: &str) -> Vec<(String, Rgb, String)> {
    let of = |t: &str| Some((attr(t, "data-key")?.to_string(), hex(attr(t, "fill")?), t.split("<title>").nth(1)?.split('<').next()?.to_string()));
    m.split("<path ").skip(1).flat_map(|p| p.split("<circle ")).filter_map(|t| of(&format!("<path {t}"))).collect()
}

/// The map: one country alone, its states cut out by lines, each as dark as its measure and selectable; those the data
/// does not have are there too, near the card's color; a name or a code finds a state; what is no state is counted.
#[test]
fn a_map_shades_each_region_by_its_measure() {
    let a = answer(&["channel", "revenue"], json!([["California", 400], ["TX", 100], ["texas", 60], ["Rhode Island", 50], ["Ohio", null], ["Nowhere <x>", 5]]));
    let p = map(Some("US"), false, |_| {});
    let m = p.draw(&request("regions", "v-tree", &a, 560.0, 360.0)).unwrap();
    golden("map.svg", &m.markup).unwrap();
    well_formed("map", &m.markup).unwrap();
    let of = shaded(&m.markup);
    let named = |n: &str| of.iter().find(|r| r.0 == n).unwrap_or_else(|| panic!("{n}: {of:?}"));
    assert_eq!(of.len(), 3, "{of:?}");
    assert_eq!((named("California").2.as_str(), named("TX").2.as_str()), ("California: 400", "TX + texas: 160"));
    // The larger, the farther from the card, and one with no value the nearest of all.
    let card = hex(&m.colors.card);
    let far = |c: Rgb| contrast::ratio(c, card);
    let ohio = m.markup.split("<path ").find(|t| t.contains("<title>Ohio</title>")).unwrap();
    assert!(far(named("California").1) > far(named("TX").1) && far(named("TX").1) > far(named("Rhode Island").1));
    assert!(far(named("Rhode Island").1) > far(hex(attr(&format!("<path {ohio}"), "fill").unwrap())) && !ohio.contains("data-key"));
    assert_eq!(m.markup.matches("<title>").count(), 51 + 1, "the 50 states and the District of Columbia, and what is none of them");
    assert!(m.markup.contains("<title>Nowhere &lt;x&gt;</title>") && m.markup.contains(">+1<") && !m.markup.contains("pr-iv-on"), "{}", &m.markup[m.markup.len() - 400..]);
    // The names, on request, where they fit; over the color of each they can be read.
    let l = map(Some("us"), true, |_| {}).draw(&request("regions", "v-tree", &a, 900.0, 560.0)).unwrap().markup;
    assert!(l.contains(">California<") && l.contains(">400<") && !l.contains(">Rhode Island<"), "{}", &l[l.len() - 900..]);
    // Part of the way in, a region is between the card's color and its own.
    let half = p.draw(&DrawRequest { t: 0.4, ..request("regions", "v-tree", &a, 560.0, 360.0) }).unwrap().markup;
    assert!(far(shaded(&half)[0].1) < far(of[0].1));
}

/// No name or value of a map is written over another, whatever its size, and the largest states keep theirs.
#[test]
fn the_names_of_a_map_are_never_over_each_other() {
    let states = ["California", "Texas", "New York", "Pennsylvania", "New Jersey", "Maryland", "Virginia", "West Virginia", "North Carolina", "South Carolina", "Tennessee", "Kentucky", "Ohio", "Indiana",
        "Massachusetts", "Connecticut", "Vermont", "New Hampshire", "Maine", "Georgia", "Alabama", "Mississippi", "Louisiana", "Florida", "Michigan", "Wisconsin", "Illinois", "Missouri"];
    let rows: Vec<Value> = states.iter().enumerate().map(|(i, s)| json!([s, 1234 + 997 * i])).collect();
    let a = answer(&["channel", "revenue"], json!(rows));
    let p = map(Some("US"), true, |_| {});
    for (w, h) in [(360.0, 260.0), (440.0, 330.0), (560.0, 360.0), (670.0, 420.0), (900.0, 560.0)] {
        let m = p.draw(&request("regions", "v-tree", &a, w, h)).unwrap().markup;
        // What each takes: its middle, its line and its width, a letter a little narrower than it is.
        let said: Vec<(String, [f64; 4])> = m
            .split("<text ")
            .skip(1)
            .filter(|t| t.contains("pr-iv-on"))
            .map(|t| {
                let (tag, n) = (format!("<text {t}"), |t: &str, k: &str| attr(t, k).unwrap().parse::<f64>().unwrap());
                let words = t.split('>').nth(1).unwrap().split('<').next().unwrap().to_string();
                let (x, y, size) = (n(&tag, "x"), n(&tag, "y"), n(&tag, "font-size"));
                let half = words.chars().count() as f64 * size * 0.2;
                (words, [x - half, y - size * 0.7, x + half, y])
            })
            .collect();
        assert!(said.iter().any(|t| t.0 == "California" || t.0 == "CA") && said.len() > 8, "{w}: {said:?}");
        for (i, (one, b)) in said.iter().enumerate() {
            for (other, o) in &said[..i] {
                assert!(b[0] >= o[2] || b[2] <= o[0] || b[1] >= o[3] || b[3] <= o[1], "{w} by {h}: {one} is over {other}");
            }
        }
    }
}

/// The world is the map nobody chose; one of the insight's own goes before the product's; and it says why it draws none.
#[test]
fn a_map_is_of_the_area_chosen() {
    let a = answer(&["channel", "revenue"], json!([["Brazil", 3], ["DEU", 2], ["Côte d'Ivoire", 1]]));
    let r = |a: &Answered| request("regions", "v-tree", a, 700.0, 400.0);
    let m = map(None, false, |_| {}).draw(&r(&a)).unwrap().markup;
    assert_eq!(shaded(&m).len(), 3, "{:?}", shaded(&m));
    let square = |x: f64| json!([[[x, 0.0], [x + 1.0, 0.0], [x + 1.0, 1.0], [x, 1.0], [x, 0.0]]]);
    let file = json!({"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"bairro": "Centro"}, "geometry": {"type": "Polygon", "coordinates": square(0.0)}},
        {"type": "Feature", "properties": {"bairro": "Lapa"}, "geometry": {"type": "Polygon", "coordinates": square(1.0)}}]});
    let own = |i: &mut Insight| {
        i.maps.insert("Bairros".into(), cobolt_insight::maps::build::from_geojson("Bairros", &file.to_string()).unwrap());
    };
    let b = answer(&["channel", "revenue"], json!([["LAPA", 3], ["centro", 2]]));
    let m = map(Some("Bairros"), false, own).draw(&r(&b)).unwrap().markup;
    assert_eq!(shaded(&m).iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["centro", "LAPA"]);
    let said = map(Some("Bairros"), false, own).draw(&r(&a)).unwrap_err().to_string();
    assert!(said.contains("None of the 3 values of Channel is a region of the map Bairros"), "{said}");
    let said = map(Some("Atlantis"), false, |_| {}).draw(&r(&a)).unwrap_err().to_string();
    assert!(said.contains("The map Atlantis is not in this insight"), "{said}");
    // Nothing answered: the area alone.
    assert!(shaded(&map(Some("BR"), false, |_| {}).draw(&r(&answer(&["channel", "revenue"], json!([])))).unwrap().markup).is_empty());
}

/// The example's player with the treemap shown as a narrative that says `text`, and `change` made to it.
fn narrative(text: &str, change: impl Fn(&mut cobolt_insight::model::Visual)) -> Player {
    player_with(|i| {
        let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-tree").unwrap();
        (v.kind, v.text) = (cobolt_insight::model::VisualKind::Narrative, Some(text.to_string()));
        change(v);
    })
}

/// What `text` says of `a`, as the page has it: without the element around it.
fn told(text: &str, a: &Answered) -> String {
    let p = narrative(text, |_| {});
    let r = DrawRequest { now: "2026-12-25T07:30:00".into(), language: "pt-BR".into(), ..request("regions", "v-tree", a, 560.0, 320.0) };
    let m = p.draw(&r).unwrap_or_else(|e| panic!("{text}: {e}")).markup;
    well_formed("narrative", &m).unwrap();
    m.strip_prefix("<div class=\"pr-iv-text\">").and_then(|m| m.strip_suffix("</div>")).unwrap().to_string()
}

/// The narrative says each thing its text asks of its fields, worked out from the parts the Backend sent.
#[test]
fn a_narrative_says_what_its_text_asks() {
    let a = answer(&["channel", "month", "revenue"], json!([["Web", "Feb", 300], ["Web", "Jan", 100], ["Retail", "Jan", 50], ["Retail", "Feb", 70], ["Phone", "Feb", null], ["<b>", "Jan", 80]]));
    for (text, want) in [
        ("[Revenue] [revenue:total]", "600 600"),
        ("[channel:highest] [revenue:highest] [revenue:highest%]", "Web 400 66.7%"),
        ("[channel:lowest] [revenue:lowest] [revenue:lowest%]", "&lt;b&gt; 80 13.3%"),
        ("[revenue:average] [channel:count] [channel:list:2] [channel:list]", "200 4 Web, Retail +2 Web, Retail, &lt;b&gt;, Phone"),
        ("[month:first] [revenue:first:month] [month:last] [revenue:last:month]", "Jan 230 Feb 370"),
        ("[channel] [revenue:trend:month] [revenue:change:month] [revenue:change%:month]", "Web, Retail, &lt;b&gt;, Phone ▲ 140 60.9%"),
        ("[revenue:trend:up|down|flat] [revenue:trend:up|down|flat:month]", "down up"),
        ("[value:name] [by:name] [value] [by:highest]", "Revenue Channel 600 Web"),
        ("[param:current_date] [param:time] [param:weekday] [param:current_date:YYYY] [[x]", "25/12/2026 07:30 sexta-feira 2026 [x]"),
    ] {
        // The month is asked for whatever the text says, as the answer has it.
        let full = told(&format!("{text}\n\n[month:count]"), &a);
        assert_eq!(full, format!("<p>{want}</p><p>2</p>"), "{text}");
    }
}

/// Its headings, lists and bold words, a value read as none of them, and the analysis on lines of its own.
#[test]
fn a_narrative_is_laid_out_as_it_is_written() {
    let a = answer(&["channel", "revenue"], json!([["# **Web**", 300], ["Retail", 100]]));
    let text = "# Revenue\nWe made **[revenue]**\nthis year.\n\n- [channel:highest]\n- Lowest: **[channel:lowest]**\n[analysis]";
    let m = told(text, &a);
    assert!(m.starts_with("<h4>Revenue</h4><p>We made <strong>400</strong><br/>this year.</p><ul><li># **Web**</li><li>Lowest: <strong>Retail</strong></li><li>Revenue adds up to 400"), "{m}");
    assert!(m.contains("<li># **Web** has the highest Revenue: 300, 75% of the total.</li>") && m.ends_with("</ul>"), "{m}");
    // What it says is what Explain says.
    let p = narrative(text, |_| {});
    let explained = p.explain(&json!({ "page": "regions", "visual": "v-tree", "answer": a })).unwrap();
    assert!(explained.facts.iter().all(|f| m.contains(&f.text)) && explained.facts.len() > 1, "{explained:?}");
    // Nothing in the answer: dashes, not an error.
    assert_eq!(told("[revenue] [revenue:highest] [channel] [channel:highest] [channel:count] [revenue:trend]", &answer(&["channel", "revenue"], json!([]))), "<p>— — — — 0 —</p>");
}

/// An average over all the rows weighs each part by how many it is of, and another measure is compared with it.
#[test]
fn a_narrative_works_an_average_out_from_its_parts() {
    use cobolt_insight::model::semantic::Aggregation;
    let p = narrative("[value] [value:highest] [value:vs:margin] [value:vs:margin:above|below|on] [margin]", |v| v.agg = [("measure".to_string(), Aggregation::Avg)].into());
    let a = answer(&["channel", "revenue", "revenue_counted", "margin"], json!([["Web", 10, 9, 15], ["Retail", 20, 1, 5]]));
    let m = p.draw(&request("regions", "v-tree", &a, 560.0, 320.0));
    match m {
        Ok(m) => assert!(m.markup.contains("11 20 45% below 20"), "{}", m.markup),
        Err(e) => panic!("{e}"),
    }
}

/// With a Color by, a word has the color of the series it has the most of, and the legend names the series.
#[test]
fn a_word_cloud_colors_a_word_by_the_series_it_has_the_most_of() {
    let p = cloud(|v| v.dim2 = Some("region".into()));
    let a = answer(&["channel", "region", "revenue"], json!([["Web", "East", 300], ["Web", "West", 100], ["Retail", "West", 90], ["Retail", "East", 10], ["Phone", "East", 50]]));
    let m = p.draw(&request("regions", "v-tree", &a, 560.0, 320.0)).unwrap().markup;
    let words = written(&m);
    assert_eq!(words.iter().map(|w| w.4.as_str()).collect::<Vec<_>>(), ["Web · East: Revenue 400", "Retail · West: Revenue 100", "Phone · East: Revenue 50"]);
    assert!(words[0].3 == words[2].3 && words[0].3 != words[1].3, "{words:?}");
    assert!(m.contains(">East<") && m.contains(">West<"));
}

/// Read as text, the words of the values are counted, the joining ones left out; a word selects nothing.
#[test]
fn a_word_cloud_of_a_text_counts_its_words() {
    use cobolt_insight::model::semantic::Aggregation;
    let p = cloud(|v| {
        v.split = true;
        v.measure = v.dim.clone();
        v.agg = [("measure".to_string(), Aggregation::Count)].into();
    });
    let a = answer(&["channel", "channel_counted"], json!([["The delivery was late", 3], ["Late again, and the box broken", 2], [null, 9]]));
    let words = written(&p.draw(&request("regions", "v-tree", &a, 560.0, 320.0)).unwrap().markup);
    assert!(words.iter().all(|w| w.0.is_none()));
    let said: Vec<&str> = words.iter().map(|w| w.4.as_str()).collect();
    assert_eq!(said, ["late: Count of Channel 5", "delivery: Count of Channel 3", "again: Count of Channel 2", "box: Count of Channel 2", "broken: Count of Channel 2"]);
    let e = p.explain(&json!({ "page": "regions", "visual": "v-tree", "answer": a })).unwrap();
    let facts: Vec<String> = e.facts.iter().map(|f| f.text.clone()).collect();
    assert_eq!(facts[0], "5 different words of Channel are shown.");
    assert!(facts[1].starts_with("late has the highest Count of Channel: 5"), "{facts:?}");
}

/// M15: a heatmap's colors go up with the values, one hue; on both sides of zero, two that meet at the card's color.
/// A place with no value has no cell.
#[test]
fn a_heatmap_says_the_value_by_the_strength_of_one_hue() {
    let p = player();
    let card = hex(&p.draw(&request("overview", "v-heat", &answer(&["month", "region", "csat"], json!([])), 560.0, 300.0)).unwrap().colors.card);
    let fills = |a: &Answered| -> Vec<Rgb> {
        let m = p.draw(&request("overview", "v-heat", a, 560.0, 300.0)).unwrap().markup;
        m.match_indices("<rect data-key=").map(|(i, _)| hex(attr(&m[i..], "fill").unwrap())).collect()
    };
    let up = fills(&answer(&["month", "region", "csat"], json!([["Jan", "East", 1], ["Jan", "West", 2], ["Feb", "East", 3], ["Feb", "West", null], ["Mar", "East", 4], ["Mar", "West", 5]])));
    assert_eq!(up.len(), 5, "the blank has no cell");
    let strength: Vec<f64> = up.iter().map(|c| contrast::ratio(*c, card)).collect();
    assert!(strength.windows(2).all(|w| w[0] < w[1]) && strength[0] > 1.05, "stronger with the value, and the lowest still seen: {strength:?}");
    let both = fills(&answer(&["month", "region", "csat"], json!([["Jan", "East", -10], ["Jan", "West", -1], ["Feb", "East", 1], ["Feb", "West", 10]])));
    let hue = |c: Rgb| (c[0] as i32 - c[2] as i32).signum();
    assert_eq!(both.iter().map(|c| hue(*c)).collect::<Vec<_>>(), [1, 1, -1, -1], "warm below zero, blue above: {both:?}");
    // Rows the first month has not are where the other months put them; months that disagree keep the order met.
    let rows = |a: &Answered| -> Vec<String> {
        let m = p.draw(&request("overview", "v-heat", a, 560.0, 300.0)).unwrap().markup;
        m.match_indices("text-anchor=\"end\"").map(|(i, _)| m[i..].split('>').nth(1).unwrap().split('<').next().unwrap().to_string()).collect()
    };
    let gaps = json!([["Jan", "East", 1], ["Jan", "West", 2], ["Feb", "East", 3], ["Feb", "South", 1], ["Feb", "West", 1]]);
    assert_eq!(rows(&answer(&["month", "region", "csat"], gaps)), ["East", "South", "West"]);
    let odd = json!([["Jan", "West", 1], ["Jan", "East", 2], ["Feb", "East", 3], ["Feb", "West", 1]]);
    assert_eq!(rows(&answer(&["month", "region", "csat"], odd)), ["West", "East"]);
    // One value alone, and none at all, still draw.
    assert_eq!(fills(&answer(&["month", "region", "csat"], json!([["Jan", "East", 4]]))).len(), 1);
    assert!(fills(&answer(&["month", "region", "csat"], json!([]))).is_empty());
}

/// M15: a scatter's dot is where its two measures put it, its area its Size, and no name is written over a dot or
/// another name, however close the dots are.
#[test]
fn a_scatter_places_its_dots_and_its_names_never_cover_anything() {
    let p = player();
    let cols = ["channel", "revenue", "margin", "orders"];
    let a = answer(&cols, json!([["A", 10, 100, 100], ["B", 20, 50, 25], ["C", 30, null, 5], ["D", 30, 200, 1]]));
    let dots = boxes(&p.draw(&request("regions", "v-scatter", &a, 500.0, 400.0)).unwrap().markup);
    let at = |n: &str| dots.iter().find(|d| d.0 == n).map(|d| ((d.1[0] + d.1[2]) / 2.0, (d.1[1] + d.1[3]) / 2.0, (d.1[2] - d.1[0]) / 2.0));
    let (a1, b1, d1) = (at("A").unwrap(), at("B").unwrap(), at("D").unwrap());
    assert!(at("C").is_none(), "a row without its Reference has no place");
    assert!(((b1.0 - a1.0) - (d1.0 - b1.0)).abs() < 0.05 && a1.0 < b1.0, "across by revenue");
    assert!(d1.1 < a1.1 && a1.1 < b1.1, "up by margin");
    assert!((a1.2 / b1.2 - 2.0).abs() < 0.01, "four times the orders, twice the radius: {} {}", a1.2, b1.2);
    let crowd: Vec<Value> = (0..36).map(|i| json!([format!("Channel {i}"), 1000 + (i * 37) % 90, 500 + (i * 53) % 70, 1 + (i * 7) % 40])).collect();
    let m = p.draw(&request("regions", "v-scatter", &answer(&cols, json!(crowd)), 640.0, 420.0)).unwrap().markup;
    let dots = boxes(&m);
    let names: Vec<[f64; 4]> = m
        .match_indices("<text ")
        .map(|(i, _)| &m[i..])
        .filter(|t| attr(t, "class").is_some_and(|c| c == "pr-iv-label"))
        .map(|t| {
            let (x, y) = (attr(t, "x").unwrap().parse::<f64>().unwrap(), attr(t, "y").unwrap().parse::<f64>().unwrap());
            let w = 7.0 * 5.0;
            let left = match attr(t, "text-anchor").unwrap() { "start" => x, "end" => x - w, _ => x - w / 2.0 };
            [left, y - 7.0, left + w, y]
        })
        .collect();
    let meet = |a: &[f64; 4], b: &[f64; 4]| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
    assert!(names.len() > 5, "some have the room: {}", names.len());
    for (i, n) in names.iter().enumerate() {
        assert!(!names[i + 1..].iter().any(|o| meet(n, o)), "two names meet");
        assert!(!dots.iter().any(|d| meet(n, &d.1)), "a name is on a dot");
    }
    // One dot, equal values and no rows still have axes.
    for rows in [json!([["A", 5, 5, 1]]), json!([["A", 5, 5, 1], ["B", 5, 5, 0]]), json!([])] {
        let m = p.draw(&request("regions", "v-scatter", &answer(&cols, rows), 300.0, 200.0)).unwrap().markup;
        assert!(m.contains("pr-iv-axis") && !m.contains("NaN"));
    }
}

/// The outlines of the boxes of a 3D chart by their tips: the highest and the lowest point of each.
fn heights(m: &str) -> Vec<(String, f64, f64)> {
    let one = |g: &str| {
        let ys: Vec<f64> = attr(&g[g.find("<polygon").unwrap()..], "points").unwrap().split(' ').map(|p| p.split_once(',').unwrap().1.parse().unwrap()).collect();
        let tip = g.split("<title>").nth(1).unwrap().split('<').next().unwrap().to_string();
        (tip, ys.iter().copied().fold(f64::MAX, f64::min), ys.iter().copied().fold(f64::MIN, f64::max))
    };
    m.split("<g data-key=").skip(1).map(one).collect()
}

/// M15: a 3D chart has a box for each value, the farthest drawn first, standing on zero whichever side of it they are.
#[test]
fn the_3d_columns_stand_on_zero_and_the_farthest_is_drawn_first() {
    let p = player();
    let a = answer(&["channel", "month", "revenue"], json!([["Web", "Jan", 10], ["Web", "Feb", 20], ["Shop", "Jan", -10], ["Shop", "Feb", 5], ["Shop", "Mar", null]]));
    let m = p.draw(&request("overview", "v-3d", &a, 560.0, 320.0)).unwrap().markup;
    let tips: Vec<&str> = m.split("<g data-key=").skip(1).map(|g| g.split("<title>").nth(1).unwrap().split('<').next().unwrap()).collect();
    assert_eq!(tips, ["Web · Feb: 20", "Web · Jan: 10", "Shop · Feb: 5", "Shop · Jan: -10"], "seen from the right");
    // From straight ahead, a row's boxes meet the floor at one height: a value of zero lies on it, one above stands on
    // it and one below hangs from it.
    let ahead = player_with(|i| i.pages.iter_mut().flat_map(|p| &mut p.visuals).find(|v| v.id == "v-3d").unwrap().view = Some(View3d { turn: 0.0, tilt: 28.0 }));
    let row = answer(&["channel", "month", "revenue"], json!([["Web", "Jan", 10], ["Phone", "Jan", 0], ["Shop", "Jan", -10]]));
    let h = heights(&ahead.draw(&request("overview", "v-3d", &row, 560.0, 320.0)).unwrap().markup);
    let of = |n: &str| h.iter().find(|x| x.0.starts_with(n)).unwrap();
    assert!((of("Web").2 - of("Phone").2).abs() < 0.02 && of("Web").1 < of("Phone").1 - 40.0, "{h:?}");
    assert!((of("Shop").1 - of("Phone").1).abs() < 0.02 && of("Shop").2 > of("Phone").2 + 40.0, "{h:?}");
    let start = p.draw(&DrawRequest { t: 0.0, ..request("overview", "v-3d", &a, 560.0, 320.0) }).unwrap().markup;
    assert_eq!(start.matches("<g data-key=").count(), 4, "the boxes rise from the floor");
}

/// A reader turns a 3D chart and puts it back; another kind is not turned.
#[test]
fn a_reader_turns_a_3d_chart() {
    let mut p = player();
    let a = answer(&["channel", "month", "revenue"], json!([["Web", "Jan", 10], ["Shop", "Jan", 20], ["Shop", "Feb", 5]]));
    let seen = |p: &Player| p.draw(&request("overview", "v-3d", &a, 560.0, 320.0)).unwrap().markup;
    let opened = seen(&p);
    let start = p.turn("v-3d", Some((0.0, 0.0))).unwrap();
    assert_eq!((start, seen(&p) == opened), (View3d::START, true));
    let to = p.turn("v-3d", Some((100.0, 20.0))).unwrap();
    assert!(to.turn > start.turn && to.tilt > start.tilt, "the near side follows the pointer, down shows more from above: {to:?}");
    assert_ne!(seen(&p), opened);
    // Round and round, and never under the floor nor past the top.
    for _ in 0..40 {
        let v = p.turn("v-3d", Some((300.0, -90.0))).unwrap();
        assert!((-180.0..180.0).contains(&v.turn) && v.tilt >= View3d::TILTS.0);
    }
    assert_eq!(p.turn("v-3d", None).unwrap(), View3d::START);
    assert_eq!(seen(&p), opened, "put back");
    let other = p.turn("v-bar", Some((5.0, 5.0))).unwrap_err();
    assert!(other.contains("not a 3D chart"), "{other}");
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

/// The example's donut as a pivot table: channels with their months under them, and `across` beside.
fn pivot(change: impl Fn(&mut cobolt_insight::model::Visual)) -> Player {
    player_with(|i| {
        let v = i.pages.iter_mut().flat_map(|p| p.visuals.iter_mut()).find(|v| v.id == "v-donut").unwrap();
        (v.kind, v.drill) = (cobolt_insight::model::VisualKind::Pivot, vec!["month".into()]);
        change(v);
    })
}

/// The text of each row's cells.
fn table_rows(m: &str) -> Vec<Vec<String>> {
    let plain = |c: &str| { let mut out = String::new(); let mut tag = false; for ch in c.chars() { match ch { '<' => tag = true, '>' => tag = false, _ if !tag => out.push(ch), _ => {} } } out };
    m.split("<tr").skip(1).map(|r| { let r = r.split("</tr>").next().unwrap(); let r = &r[r.find('>').unwrap() + 1..]; r.replace("</td>", "|").replace("</th>", "|").split('|').map(plain).filter(|_| true).collect::<Vec<_>>() }).map(|mut r| { r.pop(); r }).collect()
}

/// The pivot table: rows under rows, a dimension across, the totals the answer brings and no other, a pair with no value
/// left empty; every value is text; and on paper what does not fit is counted.
#[test]
fn a_pivot_table_shows_its_rows_its_columns_and_the_totals_it_is_given() {
    let a: Answered = serde_json::from_value(json!({
        "status": "00", "message": "", "truncated": false, "columns": ["channel", "month", "revenue"],
        "rows": [["Web", "Jan", 10], ["Web", "Feb", 20], ["A <b>", "Jan", 5]],
        "totals": [{ "by": [], "rows": [[null, null, 35]] }, { "by": [0], "rows": [["Web", null, 30], ["A <b>", null, 5]] }]
    }))
    .unwrap();
    let m = pivot(|_| {}).draw(&request("overview", "v-donut", &a, 420.0, 300.0)).unwrap().markup;
    golden("pivot.html", &m).unwrap();
    well_formed("pivot", &m).unwrap();
    assert_eq!(table_rows(&m), [["Channel › Month", "Revenue"], ["Web", "30"], ["Jan", "10"], ["Feb", "20"], ["A &lt;b&gt;", "5"], ["Jan", "5"], ["Total", "35"]]);
    let off = pivot(|v| v.totals = false).draw(&request("overview", "v-donut", &a, 420.0, 300.0)).unwrap().markup;
    assert_eq!(table_rows(&off), [["Channel › Month", "Revenue"], ["Web", ""], ["Jan", "10"], ["Feb", "20"], ["A &lt;b&gt;", ""], ["Jan", "5"]]);

    // Months across: the total of each month, of each channel and of all; no value where there is none.
    let across: Answered = serde_json::from_value(json!({
        "status": "00", "message": "", "truncated": false, "columns": ["channel", "month", "revenue"], "rows": a.rows,
        "totals": [{ "by": [], "rows": [[null, null, 35]] }, { "by": [1], "rows": [[null, "Jan", 15], [null, "Feb", 20]] }, { "by": [0], "rows": [["Web", null, 30], ["A <b>", null, 5]] }]
    }))
    .unwrap();
    let wide = pivot(|v| { v.drill.clear(); v.dim2 = Some("month".into()); v.captions.insert("total".into(), "合計".into()); });
    let m = wide.draw(&request("overview", "v-donut", &across, 420.0, 300.0)).unwrap().markup;
    assert_eq!(table_rows(&m), [["Channel", "Jan", "Feb", "合計"], ["Web", "10", "20", "30"], ["A &lt;b&gt;", "5", "", "5"], ["合計", "15", "20", "35"]]);
    assert!(!m.contains("pr-iv-fold"), "nothing is under these rows");
}
