// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The KPI card: the Value in full, large, and with a Reference its gap to it ("vs Target 70,000 ·
//! ▲ 3.2%"). The arrow says which way the Value is from the Reference; the color says whether that
//! is good, by the Value's *Better when* in the model: above is good for revenue, below for cost.
//! It counts up on enter.

use cobolt_insight::player::Answered;

use super::{full, label, measured, number, rgb, Cx};

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let v = cx.visual;
    let measure = v.measure.as_deref().ok_or("Choose the KPI's Value.")?;
    let m = measured(v, a, measure)?;
    let sum = |i: usize, rows: &[Vec<serde_json::Value>]| -> Option<f64> { rows.iter().filter_map(|r| number(&r[i])).fold(None, |acc, x| Some(acc.unwrap_or(0.0) + x)) };
    let value = sum(m, &a.rows);
    let before = cx.motion.previous.and_then(|p| measured(v, p, measure).ok().and_then(|i| sum(i, &p.rows)));
    let reference = match v.measure2.as_deref() {
        Some(n) => Some((cx.named(n), sum(measured(v, a, n)?, &a.rows))),
        None => None,
    };

    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let mut out = cx.svg_open("kpi");
    let big = (h * 0.36).min(w * 0.17).clamp(14.0, 64.0);
    let small = (big * 0.34).clamp(10.0, 14.0);
    let cy = if reference.is_some() { h * 0.46 } else { h * 0.55 };
    let shown = match value {
        Some(x) => full(cx.count(before, x)),
        None => "—".into(),
    };
    out.push_str(&label(w / 2.0, cy + big * 0.35, "middle", big, p.ink, &shown, " font-weight=\"600\" class=\"pr-iv-value\""));
    out.push_str(&format!("<title>{}: {}</title>", super::esc(&cx.named(measure)), value.map_or("—".into(), full)));
    if let Some((name, target)) = reference {
        let line = match (value, target) {
            (Some(x), Some(t)) if t != 0.0 => {
                let gap = (x - t) / t.abs() * 100.0;
                let arrow = if gap >= 0.0 { "▲" } else { "▼" };
                let color = if cx.better(measure).is_good(gap) { p.good } else { p.bad };
                Some((format!("vs {name} {} · ", full(t)), format!("{arrow} {}%", full((gap.abs() * 10.0).round() / 10.0)), color))
            }
            (_, Some(t)) => Some((format!("vs {name} {}", full(t)), String::new(), p.muted)),
            _ => None,
        };
        if let Some((text, gap, color)) = line {
            let y = cy + big * 0.35 + small * 2.0;
            out.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"{}\" fill=\"{}\">{}<tspan fill=\"{}\" font-weight=\"600\">{}</tspan></text>",
                super::num(w / 2.0),
                super::num(y),
                super::num(small),
                rgb(p.muted),
                super::esc(&text),
                rgb(color),
                super::esc(&gap)
            ));
        }
    }
    out.push_str("</svg>");
    Ok(out)
}
