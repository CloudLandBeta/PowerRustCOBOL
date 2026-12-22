// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! CSS colors: hex, `rgb()`, `rgba()`, `hsl()`, `hsla()` and CSS's names, as a color and an opacity.

use crate::contrast::hex;
use crate::model::Color;

/// CSS's named colors (CSS Color 4, §6.1).
const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

/// `text` as a color and its opacity, 0 to 1. `transparent` is black at 0.
pub fn parse(text: &str) -> Option<(Color, f64)> {
    let t = text.trim().to_ascii_lowercase();
    if t == "transparent" {
        return Some((Color::parse("#000000")?, 0.0));
    }
    if let Some(h) = t.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let long: String = match h.len() {
            3 | 4 => h.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => h.to_string(),
            _ => return None,
        };
        let alpha = if long.len() == 8 { round(f64::from(u8::from_str_radix(&long[6..], 16).ok()?) / 255.0) } else { 1.0 };
        return Some((Color::parse(&format!("#{}", &long[..6]))?, alpha));
    }
    if let Some((name, rest)) = t.split_once('(') {
        let parts: Vec<&str> = rest.strip_suffix(')')?.split([',', '/', ' ']).map(str::trim).filter(|p| !p.is_empty()).collect();
        if !(3..=4).contains(&parts.len()) {
            return None;
        }
        let alpha = match parts.get(3) {
            Some(a) => match a.strip_suffix('%') {
                Some(p) => number(p)? / 100.0,
                None => number(a)?,
            },
            None => 1.0,
        };
        let rgb = match name.trim() {
            "rgb" | "rgba" => {
                let ch = |p: &str| -> Option<u8> {
                    let v = match p.strip_suffix('%') {
                        Some(p) => number(p)? * 2.55,
                        None => number(p)?,
                    };
                    Some(v.round().clamp(0.0, 255.0) as u8)
                };
                [ch(parts[0])?, ch(parts[1])?, ch(parts[2])?]
            }
            "hsl" | "hsla" => hsl(number(parts[0].strip_suffix("deg").unwrap_or(parts[0]))?, number(parts[1].strip_suffix('%')?)? / 100.0, number(parts[2].strip_suffix('%')?)? / 100.0),
            _ => return None,
        };
        return Some((Color::parse(&hex(rgb))?, round(alpha.clamp(0.0, 1.0))));
    }
    let mut names = NAMES.split(' ');
    while let (Some(n), Some(h)) = (names.next(), names.next()) {
        if n == t {
            return Some((Color::parse(&format!("#{h}"))?, 1.0));
        }
    }
    None
}

fn hsl(h: f64, s: f64, l: f64) -> [u8; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// A finite number.
pub(super) fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Two decimals.
pub(super) fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A number as CSS writes it, two decimals at most.
pub fn num(v: f64) -> String {
    let r = round(v);
    if r == 0.0 {
        "0".into()
    } else {
        format!("{r}")
    }
}

/// `#rrggbb`, or `rgba(…)` when it is not opaque.
pub fn css(c: &Color, alpha: f64) -> String {
    if alpha >= 1.0 {
        return c.as_str().to_ascii_lowercase();
    }
    let (r, g, b) = c.rgb();
    format!("rgba({r}, {g}, {b}, {})", num(alpha.max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_read_as_a_browser_reads_them() {
        let p = |s: &str| parse(s).map(|(c, a)| (c.as_str().to_string(), a));
        for (text, want, a) in [
            ("#4cf", "#44ccff", 1.0),
            ("#4CC9F080", "#4cc9f0", 0.5),
            ("rgb(255 0 0 / 50%)", "#ff0000", 0.5),
            ("rgba(10, 20, 30, .4)", "#0a141e", 0.4),
            ("hsl(120, 100%, 25%)", "#008000", 1.0),
            ("hsla(210deg 100% 50% / 0.2)", "#0080ff", 0.2),
            ("RebeccaPurple", "#663399", 1.0),
            ("transparent", "#000000", 0.0),
        ] {
            assert_eq!(p(text), Some((want.to_string(), a)), "{text}");
        }
        for bad in ["", "#12345", "#ggg", "rgb(1,2)", "notacolor", "url(x)", "rgb(a,b,c)", "hsl(1,2,3)"] {
            assert_eq!(p(bad), None, "{bad}");
        }
        assert_eq!(NAMES.split(' ').count(), 148 * 2);
    }
}
