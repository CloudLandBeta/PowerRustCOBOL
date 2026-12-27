// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The gauge: a half ring from zero to a round maximum above the Value and the Reference, the Value's
//! arc in the first color, the Reference as a tick across the ring, the Value in full below. The arc
//! sweeps on enter.

use cobolt_insight::player::Answered;

use super::{full, label, measured, num, number, rgb, Cx, Scale};

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let v = cx.visual;
    let measure = v.measure.as_deref().ok_or("Choose the gauge's Value.")?;
    let total = |p: &Answered, name: &str| -> Option<f64> {
        let i = measured(v, p, name).ok()?;
        p.rows.iter().filter_map(|r| number(&r[i])).fold(None, |acc, x| Some(acc.unwrap_or(0.0) + x))
    };
    measured(v, a, measure)?;
    let value = total(a, measure);
    let reference = match v.measure2.as_deref() {
        Some(n) => {
            measured(v, a, n)?;
            total(a, n).map(|r| (cx.named(n), r))
        }
        None => None,
    };
    let before = cx.motion.previous.and_then(|p| total(p, measure));

    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let scale = Scale::of([value.unwrap_or(0.0), reference.as_ref().map_or(0.0, |r| r.1)], 4);
    let max = scale.hi;
    // The ring and its stroke inside the card, with room under its ends for the 0 and the maximum.
    let outer = (w / 2.0 - 8.0).min(h - 8.0 - 30.0).max(16.0);
    let stroke = (outer * 0.18).clamp(6.0, 24.0);
    let r = outer - stroke / 2.0;
    let (cxp, cyp) = (w / 2.0, 8.0 + outer);
    let arc = |sweep: f64| -> String {
        cobolt_insight::shapes::arc_points(cxp, cyp, r, 180.0, sweep).iter().map(|(x, y)| format!("{},{}", num(*x), num(*y))).collect::<Vec<_>>().join(" ")
    };

    let mut out = cx.svg_open("gauge");
    out.push_str(&cx.defs(1));
    out.push_str(&format!("<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"/>", arc(180.0), rgb(p.rule), num(stroke)));
    if let Some(x) = value {
        let shown = cx.tween(before, x);
        let frac = (shown / max).clamp(0.0, 1.0);
        if frac > 0.0 {
            out.push_str(&format!(
                "<polyline class=\"pr-iv-mark\" points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"{}{}><title>{}: {}</title></polyline>",
                arc(180.0 * frac),
                p.fill(0),
                num(stroke),
                p.marks.stroke_opacity(),
                p.marks.filter(),
                super::esc(&cx.named(measure)),
                full(x)
            ));
        }
    }
    if let Some((name, rv)) = &reference {
        let a = (180.0 + 180.0 * (rv / max).clamp(0.0, 1.0)).to_radians();
        let (i, o) = (r - stroke * 0.85, r + stroke * 0.85);
        out.push_str(&format!(
            "<line class=\"pr-iv-reference\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.5\"><title>{}: {}</title></line>",
            num(cxp + i * a.cos()),
            num(cyp + i * a.sin()),
            num(cxp + o * a.cos()),
            num(cyp + o * a.sin()),
            rgb(p.ink),
            super::esc(name),
            full(*rv)
        ));
    }
    let size = (r * 0.42).clamp(12.0, 36.0);
    let shown = value.map_or("—".into(), |x| full(cx.count(before, x)));
    out.push_str(&label(cxp, cyp - 4.0, "middle", size, p.ink, &shown, " font-weight=\"600\" class=\"pr-iv-value\""));
    let small = (size * 0.42).clamp(10.0, 13.0);
    let under = cyp + small + 6.0;
    out.push_str(&label(cxp - r, under, "middle", small, p.muted, "0", ""));
    out.push_str(&label(cxp + r, under, "middle", small, p.muted, &scale.short(max), ""));
    if let Some((name, rv)) = &reference {
        out.push_str(&label(cxp, under + small + 4.0, "middle", small, p.muted, &format!("{name} {}", scale.short(*rv)), ""));
    }
    out.push_str("</svg>");
    Ok(out)
}
