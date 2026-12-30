// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 125: the Styles tab. A theme on one visual, on several and on the insight; every control's change as one patch
//! of the draft that validates; the insight's own CSS themes; moving, resizing and leaving the grid.

use cobolt_insight::layout::cards;
use cobolt_insight::look::BUILT_IN;
use cobolt_insight::model::{Cell, FormFactor, Hover, Insight, StopColor};
use cobolt_insight_studio::{copy_visual, look_change, look_pane, look_place, page_pane, paste_visual, remove_visual, theme_check, theme_delete, theme_open, theme_save};
use serde_json::{json, Value};

fn example() -> Value {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../examples/PowerInsights/insights/sales-performance-2026/insight.cins");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn request(insight: &Value, extra: Value) -> String {
    let mut v = json!({"lang": "en", "opened": {"insight": insight, "readOnly": null, "undo": 0, "redo": 0, "model": null, "errors": []}, "catalog": {"model": null, "sources": [], "problems": []}});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    v.to_string()
}

/// The insight after the answer's patch, which must read and validate as a file.
fn apply(doc: &Value, answer: &str) -> Value {
    let a: Value = serde_json::from_str(answer).unwrap();
    let mut doc = doc.clone();
    for op in a["patch"].as_array().unwrap() {
        let path = op["path"].as_str().unwrap();
        let (parent, last) = path.rsplit_once('/').unwrap();
        match op["op"].as_str().unwrap() {
            "test" => assert_eq!(doc.pointer(path).unwrap(), &op["value"], "{path}"),
            "remove" => match doc.pointer_mut(parent).unwrap() {
                Value::Array(a) => drop(a.remove(last.parse().unwrap())),
                o => drop(o.as_object_mut().unwrap().remove(last).unwrap_or_else(|| panic!("{path} is not there to remove"))),
            },
            "add" => match doc.pointer_mut(parent).unwrap() {
                Value::Array(a) if last == "-" => a.push(op["value"].clone()),
                Value::Array(_) => panic!("{path}"),
                o => drop(o.as_object_mut().unwrap().insert(last.into(), op["value"].clone())),
            },
            other => panic!("{other}"),
        }
    }
    let i = Insight::from_json(&doc.to_string()).unwrap_or_else(|e| panic!("{e}"));
    let looks: Vec<String> = i.pages.iter().flat_map(|p| &p.visuals).flat_map(|v| v.style.iter().flat_map(cobolt_insight::look::style_problems)).map(|(k, m)| format!("{k}: {m}")).collect();
    assert_eq!((looks, cobolt_insight::look::problems(&i.theme)), (vec![], vec![]));
    doc
}

fn typed(doc: &Value) -> Insight {
    Insight::from_json(&doc.to_string()).unwrap()
}

fn set(doc: &Value, visuals: &[&str], what: &str, value: &str) -> Value {
    apply(doc, &look_change(&request(doc, json!({"visuals": visuals, "what": what, "value": value}))).unwrap_or_else(|e| panic!("{what} = {value}: {e}")))
}

const A: &str = "v-kpi-rev";
const B: &str = "v-bar";

#[test]
fn one_click_puts_a_theme_on_one_visual_on_several_or_on_the_insight() {
    let doc = example();
    let style = |d: &Value, id: &str| typed(d).pages.iter().flat_map(|p| p.visuals.clone()).find(|v| v.id == id).unwrap().style;
    let two = set(&set(&doc, &[A], "radius", "30"), &[A, B], "theme", "neon");
    for id in [A, B] {
        let s = style(&two, id).unwrap();
        assert_eq!((s.theme.as_deref(), s.radius), (Some("neon"), None), "{id}: the theme alone, nothing left over it");
    }
    let html = look_pane(&request(&two, json!({"visuals": [A, B]}))).unwrap();
    assert!(html.contains("class=\"theme on\" data-look=\"theme\" data-value=\"neon\" aria-pressed=\"true\"") && html.contains("the 2 selected visuals"), "{html}");
    // Back to the insight's: no style is left in the file.
    assert_eq!(style(&set(&two, &[A, B], "theme", ""), A), None);
    let all = look_change(&request(&two, json!({"visuals": [], "what": "theme", "value": "ocean"}))).unwrap();
    assert!(all.contains("Theme “ocean” applied. 2 visuals keep a style of their own."), "{all}");
    assert_eq!(typed(&apply(&two, &all)).theme.look.as_deref(), Some("ocean"));
    assert!(look_change(&request(&doc, json!({"visuals": [A], "what": "theme", "value": "nope"}))).unwrap_err().contains("is not a theme"));
}

/// Every control the tab draws, on every theme, makes a change the file takes.
#[test]
fn every_control_changes_what_it_shows() {
    let mut tried = 0;
    for look in ["", "glass", "neon", "paper"] {
        let doc = set(&example(), &[A], "theme", look);
        let doc = if look == "neon" { set(&set(&doc, &[A], "backdrop.anim", "waves"), &[A], "shadow", "on") } else if look == "paper" { set(&doc, &[A], "backdrop.anim", "stars") } else { doc };
        for ids in [vec![A], vec![]] {
            let html = if ids.is_empty() { page_pane(&request(&doc, json!({}))) } else { look_pane(&request(&doc, json!({"visuals": ids}))) }.unwrap();
            assert!(!html.contains("style="), "the CSP drops a style attribute");
            for tag in html.split('<').filter(|t| t.contains("data-look=\"")) {
                let attr = |n: &str| tag.split(&format!(" {n}=\"")).nth(1).map(|v| v.split('"').next().unwrap().to_string());
                let what = attr("data-look").unwrap();
                let values: Vec<String> = if let Some(v) = attr("data-value") {
                    vec![v]
                } else if tag.starts_with("select") {
                    let list = html.split(&format!("<select data-look=\"{what}\"")).nth(1).unwrap().split("</select>").next().unwrap();
                    list.split("<option value=\"").skip(1).map(|o| o.split('"').next().unwrap().to_string()).collect()
                } else if tag.contains("type=\"checkbox\"") {
                    vec![attr("data-on").unwrap(), attr("data-off").unwrap()]
                } else if tag.contains("type=\"range\"") {
                    vec![attr("min").unwrap(), attr("max").unwrap()]
                } else {
                    vec!["#123456".into()]
                };
                for v in values {
                    set(&doc, &ids, &what, &v);
                    tried += 1;
                }
            }
        }
    }
    println!("{tried} changes");
    assert!(tried > 250, "{tried}");
}

#[test]
fn what_a_theme_gives_can_be_changed_in_part_and_turned_off() {
    let doc = set(&example(), &[A], "theme", "neon");
    let look = |d: &Value| {
        let i = typed(d);
        cobolt_insight::look::resolve(&i.theme, i.pages[0].visuals.iter().find(|v| v.id == A).unwrap().style.as_ref())
    };
    let before = look(&doc);
    // A part changed keeps the rest of what the theme gave.
    let d = set(&doc, &[A], "glow.size", "50");
    assert_eq!((look(&d).glow.as_ref().unwrap().size, &look(&d).glow.unwrap().color), (50.0, &before.glow.clone().unwrap().color));
    // Off is off, though the theme has it; on again is there.
    let off = set(&doc, &[A], "markGlow", "off");
    assert_eq!(look(&off).mark_glow.unwrap().alpha, 0.0);
    assert!(look(&set(&off, &[A], "markGlow", "on")).mark_glow.unwrap().alpha > 0.0);
    // Two gradients more, one taken out, then all: none is left, not the theme's.
    let mut d = set(&set(&doc, &[A], "+layers", ""), &[A], "+layers.1.stops", "");
    assert_eq!((look(&d).layers.len(), look(&d).layers[1].stops.len()), (2, 3));
    d = set(&set(&d, &[A], "-layers.0", ""), &[A], "-layers.0", "");
    assert!(look(&d).layers.is_empty());
    d = set(&doc, &[A], "fills.0.stops.0.color", "#ff0000");
    assert_eq!(look(&d).fills[0].stops[0].color, StopColor::parse("#ff0000").unwrap());
    // A stop moved past the next takes its turn.
    d = set(&d, &[A], "fills.0.stops.0.at", "100");
    assert!(look(&d).fills[0].stops.windows(2).all(|w| w[0].at <= w[1].at));
    d = set(&doc, &[A], "hover", "none");
    assert_eq!(look(&d).hover, Some(Hover::None));
    d = set(&doc, &[], "canvas.anim", "drift");
    d = set(&set(&d, &[], "canvas.colors.1", "#00ff00"), &[], "canvas.strength", "0.7");
    let c = typed(&d).theme.canvas;
    assert_eq!((c.colors[1].as_str(), c.strength), ("#00ff00", Some(0.7)));
}

#[test]
fn a_theme_is_written_saved_worn_renamed_and_deleted() {
    let doc = example();
    let open = |d: &Value, extra: Value| -> Value { serde_json::from_str(&theme_open(&request(d, extra)).unwrap()).unwrap() };
    let mine = set(&doc, &[A], "radius", "33");
    let mut e = open(&mine, json!({"visual": A, "save": true}));
    assert!(e["css"].as_str().unwrap().contains("border-radius: 33px") && e["name"] == "my-theme", "{e}");
    e["name"] = json!("House");
    let save = |d: &Value, e: &Value, ids: &[&str]| theme_save(&request(d, json!({"edit": e, "visuals": ids})));
    let d = apply(&mine, &save(&mine, &e, &[A, B]).unwrap());
    let i = typed(&d);
    let wear = |i: &Insight, n: &str| i.pages.iter().flat_map(|p| &p.visuals).filter(|v| v.style.as_ref().and_then(|s| s.theme.as_deref()) == Some(n)).count();
    assert_eq!((i.theme.themes.len(), wear(&i, "House")), (1, 2));
    let mut again = open(&d, json!({"name": "House"}));
    again["name"] = json!("Home");
    let d = apply(&d, &save(&d, &again, &[]).unwrap());
    assert_eq!((typed(&d).theme.themes.len(), wear(&typed(&d), "Home"), wear(&typed(&d), "House")), (1, 2, 0));
    let d = apply(&d, &theme_delete(&request(&d, json!({"name": "Home"}))).unwrap());
    assert_eq!((typed(&d).theme.themes.len(), wear(&typed(&d), "Home")), (0, 0));
    // What cannot be saved says why; the editor says it while it is written.
    assert!(save(&doc, &json!({"name": "glass", "css": ".visual { color: red }"}), &[]).unwrap_err().contains("is a theme of the Studio's"));
    assert!(save(&doc, &json!({"name": "x", "css": "\n.visual { background: url(a.png) }"}), &[]).unwrap_err().contains("line 2"));
    assert!(theme_check("pt", ".visual { nope: 1 }").contains("<li>line 1: ") && theme_check("pt", BUILT_IN[0].1).contains("O tema está certo."));
    assert!(page_pane(&request(&doc, json!({"edit": {"name": "a\"<", "css": "</textarea>", "was": ""}}))).unwrap().contains("&lt;/textarea&gt;"));
}

#[test]
fn a_visual_moves_from_cell_to_cell_leaves_the_grid_and_comes_back() {
    let doc = example();
    let place = |d: &Value, id: &str, ff: &str, what: &str, value: &str| apply(d, &look_place(&request(d, json!({"visual": id, "ff": ff, "what": what, "value": value}))).unwrap());
    let cells = |d: &Value, ff: FormFactor| -> Vec<(String, Cell, bool)> { cards(&typed(d).pages[0], ff).iter().map(|c| (c.visual.id.clone(), c.cell, c.free.is_some())).collect() };
    let clear = |l: &[(String, Cell, bool)]| {
        for (i, a) in l.iter().enumerate().filter(|(_, a)| !a.2) {
            for b in l[i + 1..].iter().filter(|b| !b.2) {
                assert!(a.1.x + a.1.w <= b.1.x || b.1.x + b.1.w <= a.1.x || a.1.y + a.1.h <= b.1.y || b.1.y + b.1.h <= a.1.y, "{a:?} over {b:?}");
            }
        }
    };
    let of = |l: &[(String, Cell, bool)], id: &str| l.iter().find(|c| c.0 == id).unwrap().1;
    for (ff, name) in [(FormFactor::Desktop, "desktop"), (FormFactor::Tablet, "tablet"), (FormFactor::Phone, "phone")] {
        // Dropped on the first card, with a size of its own: there it is, and nothing overlaps.
        let d = place(&doc, B, name, "rect", r#"{"x": 0, "y": 0, "w": 2, "h": 4}"#);
        assert_eq!(of(&cells(&d, ff), B), Cell { x: 0, y: 0, w: 2, h: 4 }, "{name}");
        clear(&cells(&d, ff));
        assert_eq!(cells(&d, ff).len(), cells(&doc, ff).len());
        // Off the grid where it was, then to a pixel, and back on the grid where it lies.
        let f = place(&d, B, name, "free", "true");
        assert_eq!(of(&cells(&f, ff), B), Cell { x: 0, y: 0, w: 2, h: 4 });
        let f = place(&f, B, name, "rect", r#"{"x": 10, "y": 500.4, "w": 45.678, "h": 222}"#);
        let v = typed(&f).pages[0].visuals.iter().find(|v| v.id == B).unwrap().free[&ff];
        assert_eq!((v.x, v.y, v.w, v.h), (10.0, 500.0, 45.68, 222.0));
        let g = place(&f, B, name, "free", "false");
        assert!(cells(&g, ff).iter().all(|c| !c.2));
        clear(&cells(&g, ff));
    }
    // In front and behind.
    let d = place(&place(&doc, A, "desktop", "free", "true"), B, "desktop", "free", "true");
    let z = |d: &Value, id: &str| typed(d).pages[0].visuals.iter().find(|v| v.id == id).unwrap().free[&FormFactor::Desktop].z;
    assert!(z(&d, B) > z(&d, A));
    let d = place(&d, A, "desktop", "front", "");
    assert!(z(&d, A) > z(&d, B));
    assert!(look_pane(&request(&d, json!({"visuals": [A], "ff": "desktop"}))).unwrap().contains("data-place=\"back\""));
    assert!(look_place(&request(&doc, json!({"visual": A, "what": "x", "value": "abc"}))).unwrap_err().contains("not a number"));
}

#[test]
fn several_visuals_are_cut_and_pasted_together() {
    let doc = example();
    let n = typed(&doc).pages[0].visuals.len();
    let cut = remove_visual(&request(&doc, json!({"visuals": [A, B]}))).unwrap();
    let gone = apply(&doc, &cut);
    assert_eq!(typed(&gone).pages[0].visuals.len(), n - 2);
    let clip = serde_json::from_str::<Value>(&cut).unwrap()["clip"].clone();
    let p = paste_visual(&request(&gone, json!({"page": "overview", "clip": clip}))).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&p).unwrap()["visuals"], json!([A, B]));
    assert_eq!(typed(&apply(&gone, &p)).pages[0].visuals.len(), n);
    // A theme the other insight has not is left behind.
    let mut c: Value = serde_json::from_str(serde_json::from_str::<Value>(&copy_visual(&request(&doc, json!({"visual": A}))).unwrap()).unwrap()["clip"].as_str().unwrap()).unwrap();
    c["visual"]["style"] = json!({"theme": "Elsewhere"});
    let d = apply(&doc, &paste_visual(&request(&doc, json!({"page": "overview", "clip": c.to_string()}))).unwrap());
    assert!(typed(&d).pages[0].visuals.last().unwrap().style.is_none());
}

/// Spec 117 M11: the vector image behind the page: a pattern or a file, how it fits, and what its cleaning took out.
#[test]
fn the_page_takes_a_pattern_or_an_svg_file_cleaned() {
    use cobolt_insight::look::svg;
    use cobolt_insight::model::insight::{Anim, CanvasKind, Fit};
    let doc = example();
    let canvas = |d: &Value| typed(d).theme.canvas;
    let pane = |d: &Value| page_pane(&request(d, json!({}))).unwrap();
    assert!(pane(&doc).contains("data-look=\"canvas.picture\"") && !pane(&doc).contains("data-look=\"canvas.fit\""));
    let mut d = set(&set(&doc, &[], "canvas.anim", "waves"), &[], "canvas.picture", "blueprint");
    let c = canvas(&d);
    assert_eq!((c.kind, c.anim, c.image.as_ref().and_then(svg::pattern_of)), (CanvasKind::Image, Some(Anim::Waves), Some("blueprint")));
    assert!(c.color.is_some(), "the picture has a color under it");
    d = set(&set(&d, &[], "canvas.fit", "contain"), &[], "canvas.pictureOpacity", "0.8");
    let i = canvas(&d).image.unwrap();
    assert_eq!((i.fit, i.opacity), (Fit::Contain, 0.8));
    // A file: cleaned, said, and it keeps the fit and the opacity shown.
    let file = json!({"name": "hills <1>.svg", "svg": "<svg viewBox=\"0 0 9 9\" onload=\"x()\"><script>1</script><path d=\"M0 0\"/></svg>"}).to_string();
    let answer = look_change(&request(&d, json!({"visuals": [], "what": "canvas.file", "value": file}))).unwrap();
    assert!(answer.contains("without 2 parts"), "{answer}");
    d = apply(&d, &answer);
    let i = canvas(&d).image.unwrap();
    assert_eq!((i.name.as_str(), i.fit, i.opacity), ("hills <1>.svg", Fit::Contain, 0.8));
    assert_eq!(i.svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\" viewBox=\"0 0 9 9\"><path d=\"M0 0\"/></svg>");
    assert!(pane(&d).contains("<option value=\"own\" selected>hills &lt;1&gt;.svg</option>") && pane(&d).contains("data-look=\"canvas.fit\""));
    // Taken off, it is kept and can be put back; an animation takes its place.
    d = set(&d, &[], "canvas.picture", "none");
    assert_eq!((canvas(&d).kind, canvas(&d).image.as_ref()), (CanvasKind::Color, Some(&i)));
    d = set(&d, &[], "canvas.picture", "own");
    assert_eq!((canvas(&d).kind, canvas(&d).image.as_ref()), (CanvasKind::Image, Some(&i)));
    assert_eq!(canvas(&set(&d, &[], "canvas.anim", "drift")).kind, CanvasKind::Anim);
    for (svg, says) in [("\u{89}PNG", "not an SVG picture"), ("<svg/>", "neither its viewBox")] {
        let value = json!({"name": "a.svg", "svg": svg}).to_string();
        let e = look_change(&request(&d, json!({"visuals": [], "what": "canvas.file", "value": value}))).unwrap_err();
        assert!(e.contains(says), "{e}");
    }
}

/// Passing stars have a speed and a number of their own in the Studio (operator, 2026-12-29).
#[test]
fn passing_stars_have_a_speed_and_a_number() {
    let doc = set(&example(), &[], "theme", "glass");
    let canvas = |d: &Value| typed(d).theme.canvas;
    let d = set(&doc, &[], "canvas.anim", "stars");
    let page = page_pane(&request(&d, json!({}))).unwrap();
    assert!(page.contains("data-look=\"canvas.speed\"") && page.contains("data-look=\"canvas.stars\"") && !page.contains("canvas.seconds"), "{page}");
    assert_eq!(canvas(&d).strength, Some(0.85), "stars are seen, though the theme's aurora is faint");
    let d = set(&set(&d, &[], "canvas.speed", "2"), &[], "canvas.stars", "120");
    assert_eq!((canvas(&d).seconds, canvas(&d).stars), (Some(12.0), Some(120)));
    assert!(look_change(&request(&d, json!({"visuals": [], "what": "canvas.stars", "value": "900"}))).is_err());
    // Another animation: its own strength, and its turn in seconds.
    let back = set(&d, &[], "canvas.anim", "waves");
    assert_eq!(canvas(&back).strength, Some(0.45));
    assert!(page_pane(&request(&back, json!({}))).unwrap().contains("canvas.seconds"));
    // One visual's too.
    let d = set(&set(&set(&doc, &[A], "backdrop.anim", "stars"), &[A], "backdrop.stars", "40"), &[A], "backdrop.speed", "0.5");
    let b = typed(&d).pages[0].visuals.iter().find(|v| v.id == A).unwrap().style.clone().unwrap().backdrop.unwrap();
    assert_eq!((b.anim.name(), b.stars, b.seconds, b.strength), ("stars", Some(40), 48.0, 0.85));
}
