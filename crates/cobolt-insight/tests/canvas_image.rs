// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M11 (A19): the vector image behind the page is cleaned before it is stored, and drawn as a CSS background.

use cobolt_insight::look::{self, svg};
use cobolt_insight::model::insight::{CanvasImage, CanvasKind, Fit, Theme};
use cobolt_insight::model::Color;

const ROOT: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">";

fn inside(body: &str) -> (String, usize) {
    let c = svg::clean(&format!("{ROOT}{body}</svg>")).unwrap_or_else(|e| panic!("{body}: {e}"));
    let again = svg::clean(&c.svg).unwrap();
    assert_eq!((again.svg.as_str(), again.removed), (c.svg.as_str(), 0), "cleaning a cleaned picture changes nothing: {body}");
    (c.svg.strip_prefix(ROOT).unwrap_or_else(|| panic!("{}", c.svg)).strip_suffix("</svg>").unwrap().to_string(), c.removed)
}

#[test]
fn what_runs_or_reads_from_elsewhere_is_taken_out_and_counted() {
    let rect = "<rect width=\"4\" height=\"4\"/>";
    for (body, left, removed) in [
        ("<script>alert(1)</script><rect width=\"4\" height=\"4\"/>", rect, 1),
        ("<rect onclick=\"x()\" width=\"4\" ONLOAD=\"y()\" height=\"4\"/>", rect, 2),
        ("<foreignObject><div xmlns=\"http://www.w3.org/1999/xhtml\"><img src=\"a.png\"/></div></foreignObject>", "", 1),
        ("<image href=\"data:image/png;base64,AAAA\"/><g><image xlink:href=\"https://x.test/a.png\"/></g>", "<g></g>", 2),
        ("<a href=\"https://x.test\"><rect width=\"4\" height=\"4\"/></a>", rect, 1),
        ("<use href=\"https://x.test/s.svg#a\"/><use xlink:href=\"#a\"/>", "<use/><use href=\"#a\"/>", 1),
        ("<use href=\"&#106;avascript:alert(1)\"/>", "<use/>", 1),
        ("<rect fill=\"url(https://x.test/p.svg#a)\" stroke=\"url( '#b' )\"/>", "<rect fill=\"none\" stroke=\"url(#b)\"/>", 1),
        ("<rect style=\"fill:URL(//x.test/a);stroke:red\"/>", "<rect style=\"fill:none;stroke:red\"/>", 1),
        ("<rect fill=\"u\\72l(https://x.test/a)\" width=\"4\"/>", "<rect width=\"4\"/>", 1),
        ("<style>@import url(https://x.test/a.css); .a{fill:red} @font-face{src:url(x)} .b{fill:url(#g)}</style>", "<style>.a{fill:red}  .b{fill:url(#g)}</style>", 2),
        ("<style><![CDATA[.a > .b { fill: blue /* no */ }]]></style>", "<style>.a &gt; .b { fill: blue   }</style>", 0),
        ("<style>.a{fill:image-set('https://x.test/a')}</style>", "<style></style>", 1),
        ("<rect width=\"4\" height=\"4\"><animate attributeName=\"href\" to=\"javascript:x\"/><set attributeName=\"x\"/></rect>", "<rect width=\"4\" height=\"4\"></rect>", 2),
        // An editor's notes are no part of the picture, and are not counted.
        ("<metadata><rdf:RDF/></metadata><sodipodi:namedview id=\"n\"><rect/></sodipodi:namedview><rect inkscape:label=\"a\" width=\"4\" height=\"4\"/>", rect, 0),
        ("<text x=\"1\">a &amp; <tspan>b</tspan></text>\n  <title>T</title>", "<text x=\"1\">a &amp; <tspan>b</tspan></text><title>T</title>", 0),
        ("<switch><foreignObject/><g><path d=\"M0 0\"/></g></switch>", "<g><path d=\"M0 0\"/></g>", 1),
    ] {
        assert_eq!(inside(body), (left.to_string(), removed), "{body}");
    }
}

#[test]
fn a_drawing_programs_file_is_read_and_its_size_is_kept_both_ways() {
    let file = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- Generator -->\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [<!ELEMENT a (b)>]>\n<svg:svg xmlns:svg='http://www.w3.org/2000/svg' width='100%' viewBox='0,0 30 20'><svg:g id='g'><svg:path d='M0 0'/></svg:g></svg:svg>\n";
    let c = svg::clean(file).unwrap();
    assert_eq!(c.svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"30\" height=\"20\" viewBox=\"0 0 30 20\"><g id=\"g\"><path d=\"M0 0\"/></g></svg>");
    let c = svg::clean("<svg width=\"30mm\" height=\"20mm\"/>").unwrap();
    assert_eq!(c.svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"30mm\" height=\"20mm\" viewBox=\"0 0 30 20\"></svg>");
    let deep = format!("<svg viewBox=\"0 0 1 1\">{}{}</svg>", "<g>".repeat(300), "</g>".repeat(300));
    let big = format!("<svg viewBox=\"0 0 1 1\"><title>{}</title></svg>", "x".repeat(svg::MAX_BYTES));
    for (text, says) in [
        ("", "it is empty"),
        ("\u{89}PNG\r\n", "text outside"),
        ("<html><body/></html>", "it begins with <html>"),
        ("<svg/>", "neither its viewBox nor its width and height"),
        ("<svg viewBox=\"0 0 0 9\"/>", "neither its viewBox"),
        ("<svg viewBox=\"0 0 1 1\"><g></svg>", "closes nothing"),
        ("<svg viewBox=\"0 0 1 1\"><g>", "<g> is not closed"),
        ("<svg viewBox=\"0 0 1 1\"", "a tag has no name"),
        ("<svg viewBox=\"0 0 1 1\"/><svg viewBox=\"0 0 1 1\"/>", "more than one picture"),
        ("<svg viewBox=\"0 0 1 1\"><title>&mine;</title></svg>", "the entity &mine;"),
        (deep.as_str(), "nested too deep"),
        (big.as_str(), "at most 512 KB"),
    ] {
        let e = svg::clean(text).unwrap_err();
        assert!(e.contains(says), "{:.60}: {e}", text);
    }
}

#[test]
fn the_page_draws_the_image_over_its_gradients_and_its_color() {
    let mut theme = Theme::default();
    theme.canvas.color = Color::parse("#101830");
    let mut image = svg::pattern("isometric").unwrap();
    image.svg = image.svg.replace("<g ", "<script>x</script><g ");
    theme.canvas.image = Some(image);
    let css = |t: &Theme| look::canvas_css(&look::canvas(t)).unwrap();
    assert_eq!(css(&theme), "#101830", "it is kept, and not shown, while the page is a color");
    theme.canvas.kind = CanvasKind::Image;
    let drawn = css(&theme);
    assert!(drawn.starts_with("url(\"data:image/svg+xml;charset=utf-8,%3Csvg xmlns=%22") && drawn.ends_with("%3C/g%3E%3C/svg%3E\") 0 0 / auto repeat, #101830"), "{drawn}");
    assert!(drawn.contains("%3Cg opacity=%220.35%22%3E") && !drawn.contains("script"), "{drawn}");
    assert_eq!(drawn.matches('"').count(), 2, "nothing closes the address before its end: {drawn}");
    for (fit, place) in [(Fit::Cover, "center / cover no-repeat"), (Fit::Contain, "center / contain no-repeat")] {
        theme.canvas.image.as_mut().unwrap().fit = fit;
        assert!(css(&theme).contains(place));
    }
    theme.canvas.layers = vec![cobolt_insight::model::Gradient::linear(90.0, cobolt_insight::model::StopColor::parse("#000000").unwrap(), cobolt_insight::model::StopColor::parse("#ffffff").unwrap())];
    let at = |t: &Theme, what: &str| css(t).find(what).unwrap();
    assert!(at(&theme, "no-repeat") < at(&theme, "linear-gradient") && at(&theme, "linear-gradient") < at(&theme, "#101830"), "a theme's gradient, often opaque, hides no picture");
    theme.canvas.layers.clear();
    // The check names what may not be in it.
    let said: Vec<String> = look::problems(&theme).into_iter().map(|(at, m)| format!("{at}: {m}")).collect();
    assert!(said.len() == 1 && said[0].starts_with("canvas.image.svg: 1 parts"), "{said:?}");
    theme.canvas.image = Some(CanvasImage { name: String::new(), svg: "<svg".into(), fit: Fit::Tile, opacity: 2.0 });
    let at: Vec<String> = look::problems(&theme).into_iter().map(|(at, _)| at).collect();
    assert_eq!(at, ["canvas.image.name", "canvas.image.opacity", "canvas.image.svg"]);
    assert_eq!(css(&theme), "#101830", "what is no picture draws nothing");
}

#[test]
fn the_studios_patterns_are_clean_and_text_over_a_picture_is_measured_on_it() {
    for name in svg::PATTERNS {
        let p = svg::pattern(name).unwrap();
        assert_eq!(svg::clean(&p.svg), Ok(svg::Cleaned { svg: p.svg.clone(), removed: 0 }), "{name}");
        assert!(svg::pattern_of(&p) == Some(name) && p.svg.len() < 16 * 1024, "{name}: {} bytes", p.svg.len());
        assert_eq!(svg::colors(&p), [[0x7f, 0x95, 0xbf]]);
    }
    assert!(svg::pattern("other").is_none());
    let mut theme = Theme::default();
    theme.canvas.color = Color::parse("#000000");
    let dark = look::canvas_ground(&theme);
    theme.canvas.kind = CanvasKind::Image;
    theme.canvas.image = Some(CanvasImage { name: "a.svg".into(), svg: format!("{ROOT}<rect fill=\"white\" id=\"a\"/><use href=\"#abcdef\"/></svg>"), fit: Fit::Cover, opacity: 1.0 });
    let ground = look::canvas_ground(&theme);
    assert_eq!((dark.light, ground.dark, ground.light), ([0; 3], [0; 3], [255; 3]), "white text is not read over a white picture");
}
