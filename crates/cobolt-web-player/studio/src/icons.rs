// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Studio's icons (spec 117 §4.2, T45): line drawings on a 24-unit grid, stroked in the text's color by
//! `.i` in `studio.css`. Drawn for this crate; nothing here comes from the prototype's file (plan §7).

/// The paths of each icon, by name.
fn paths(name: &str) -> &'static str {
    match name {
        "logo" => "<path d='M6 18V11'/><path d='M10 18V6'/><path d='M14 18v-9'/><path d='M18 18v-4'/>",
        "back" => "<path d='M14 6l-6 6 6 6'/>",
        "desktop" => "<rect x='3' y='4' width='18' height='12' rx='2'/><path d='M8 20h8'/><path d='M12 16v4'/>",
        "tablet" => "<rect x='5' y='3' width='14' height='18' rx='2'/><path d='M11 18h2'/>",
        "phone" => "<rect x='7' y='3' width='10' height='18' rx='2'/><path d='M11 18h2'/>",
        "paper" => "<path d='M7 3h7l4 4v14H7z'/><path d='M14 3v4h4'/><path d='M10 12h5'/><path d='M10 16h5'/>",
        "undo" => "<path d='M9 8l-4 4 4 4'/><path d='M5 12h9a4 4 0 010 8h-3'/>",
        "redo" => "<path d='M15 8l4 4-4 4'/><path d='M19 12h-9a4 4 0 000 8h3'/>",
        "data" => "<ellipse cx='12' cy='6' rx='7' ry='3'/><path d='M5 6v6c0 1.7 3.1 3 7 3s7-1.3 7-3V6'/><path d='M5 12v6c0 1.7 3.1 3 7 3s7-1.3 7-3v-6'/>",
        "visuals" => "<path d='M4 20h16'/><path d='M7 16v-5'/><path d='M12 16V7'/><path d='M17 16v-8'/>",
        "templates" => "<rect x='4' y='4' width='7' height='7' rx='1'/><rect x='13' y='4' width='7' height='7' rx='1'/><rect x='4' y='13' width='7' height='7' rx='1'/><rect x='13' y='13' width='7' height='7' rx='1'/>",
        "layers" => "<path d='M12 4l8 4-8 4-8-4z'/><path d='M4 12l8 4 8-4'/><path d='M4 16l8 4 8-4'/>",
        "format" => "<path d='M4 20l4-1 10-10-3-3L5 16z'/><path d='M13 7l3 3'/>",
        "query" => "<circle cx='11' cy='11' r='6'/><path d='M20 20l-4.5-4.5'/>",
        "notes" => "<path d='M5 4h14v12l-4 4H5z'/><path d='M15 20v-4h4'/><path d='M8 9h8'/><path d='M8 13h5'/>",
        "code" => "<path d='M9 7l-5 5 5 5'/><path d='M15 7l5 5-5 5'/>",
        "spark" => "<path d='M12 3v4'/><path d='M12 17v4'/><path d='M3 12h4'/><path d='M17 12h4'/><path d='M6 6l2.5 2.5'/><path d='M15.5 15.5L18 18'/><path d='M18 6l-2.5 2.5'/><path d='M8.5 15.5L6 18'/>",
        "info" => "<circle cx='12' cy='12' r='9'/><path d='M12 11v5'/><path d='M12 8h.01'/>",
        "lock" => "<rect x='5' y='11' width='14' height='9' rx='2'/><path d='M8 11V8a4 4 0 018 0v3'/>",
        "versions" => "<circle cx='12' cy='12' r='8'/><path d='M12 8v4l3 2'/>",
        "export" => "<path d='M12 4v11'/><path d='M7 10l5 5 5-5'/><path d='M5 20h14'/>",
        "share" => "<circle cx='6' cy='12' r='2.5'/><circle cx='18' cy='6' r='2.5'/><circle cx='18' cy='18' r='2.5'/><path d='M8.2 10.8l7.6-3.6'/><path d='M8.2 13.2l7.6 3.6'/>",
        "publish" => "<path d='M12 16V4'/><path d='M7 9l5-5 5 5'/><path d='M5 20h14'/>",
        "close" => "<path d='M6 6l12 12'/><path d='M18 6L6 18'/>",
        "plus" => "<path d='M12 5v14'/><path d='M5 12h14'/>",
        "trash" => "<path d='M5 7h14'/><path d='M10 7V4h4v3'/><path d='M7 7l1 13h8l1-13'/>",
        "fold" => "<path d='M11 6l-6 6 6 6'/><path d='M19 6l-6 6 6 6'/>",
        "range" => "<path d='M4 8h9'/><path d='M19 8h1'/><path d='M4 16h1'/><path d='M11 16h9'/><circle cx='16' cy='8' r='2.6'/><circle cx='8' cy='16' r='2.6'/>",
        "period" => "<rect x='4' y='5' width='16' height='15' rx='2'/><path d='M4 10h16'/><path d='M8 3v4'/><path d='M16 3v4'/>",
        "filter" => "<path d='M4 5h16l-6 7v6l-4 2v-8z'/>",
        "dim" => "<path d='M4 12V5h7l9 9-7 7z'/><circle cx='8' cy='9' r='1.2'/>",
        "measure" => "<path d='M17 5H7l6 7-6 7h10'/>",
        "key" => "<circle cx='8' cy='12' r='4'/><path d='M12 12h8'/><path d='M17 12v3'/><path d='M20 12v2'/>",
        "kpi" => "<rect x='3' y='5' width='18' height='14' rx='2'/><path d='M7 14l3-3 3 2 4-4'/>",
        "gauge" => "<path d='M4 16a8 8 0 0116 0'/><path d='M12 16l4-5'/>",
        "column" => "<path d='M4 20h16'/><rect x='6' y='11' width='3' height='9'/><rect x='11' y='6' width='3' height='14'/><rect x='16' y='13' width='3' height='7'/>",
        "bar" => "<path d='M4 4v16'/><rect x='4' y='6' width='12' height='3'/><rect x='4' y='11' width='16' height='3'/><rect x='4' y='16' width='8' height='3'/>",
        "line" => "<path d='M4 20h16'/><path d='M4 15l5-5 4 3 7-7'/>",
        "area" => "<path d='M4 20h16'/><path d='M4 20v-6l5-4 4 3 7-6v13z'/>",
        "donut" => "<circle cx='12' cy='12' r='8'/><circle cx='12' cy='12' r='3.5'/><path d='M12 4v4.5'/><path d='M19 15l-4-1.5'/>",
        "table" => "<rect x='3' y='5' width='18' height='14' rx='2'/><path d='M3 10h18'/><path d='M3 14.5h18'/><path d='M9 5v14'/>",
        "pivot" => "<rect x='3' y='5' width='18' height='14' rx='2'/><path d='M3 9.5h18'/><path d='M9 5v14'/><path d='M12 14l2.2-2.2'/><path d='M12 14l2.2 2.2'/><path d='M12 14h6'/>",
        "treemap" => "<rect x='3' y='4' width='18' height='16' rx='1'/><path d='M12 4v16'/><path d='M12 11h9'/><path d='M16 11v9'/>",
        "scatter" => "<path d='M4 4v16h16'/><circle cx='9' cy='14' r='1.5'/><circle cx='13' cy='9' r='1.5'/><circle cx='17' cy='12' r='1.5'/><circle cx='11' cy='16' r='1'/>",
        "heatmap" => "<rect x='3' y='4' width='5' height='5'/><rect x='9.5' y='4' width='5' height='5'/><rect x='16' y='4' width='5' height='5'/><rect x='3' y='10.5' width='5' height='5'/><rect x='9.5' y='10.5' width='5' height='5'/><rect x='16' y='10.5' width='5' height='5'/>",
        "pane-left" => "<rect x='3' y='4' width='18' height='16' rx='2'/><path d='M9 4v16'/><path d='M5.5 8h1.5'/><path d='M5.5 11h1.5'/>",
        "pane-inspector" => "<rect x='3' y='4' width='18' height='16' rx='2'/><path d='M7.5 4v16'/><path d='M13.5 4v16'/><path d='M9.75 8h1.5'/><path d='M9.75 11h1.5'/>",
        "check" => "<path d='M5 12.5l4.5 4.5L19 7.5'/>",
        "page" => "<rect x='4' y='4' width='16' height='16' rx='2.5'/><path d='M4 9h16'/>",
        "up" => "<path d='M12 19V6'/><path d='M6 11l6-6 6 6'/>",
        "chev" => "<path d='M14.5 6l-6 6 6 6'/>",
        "bar3d" => "<path d='M4 20h16'/><path d='M6 20v-8l3-2v8'/><path d='M6 12h3'/><path d='M12 20V7l3-2v13'/><path d='M12 7h3'/>",
        "cloud" => "<path d='M4 9h9'/><path d='M4 6v6'/><path d='M13 6v6'/><path d='M16 7h5'/><path d='M16 11h4'/><path d='M6 16h4'/><path d='M13 16h8'/><path d='M9 20h7'/>",
        "narrative" => "<path d='M4 6h7'/><path d='M4 11h16'/><path d='M4 15h16'/><path d='M4 19h9'/><path d='M17 3l1 2.5L20.5 6.5 18 7.5 17 10l-1-2.5L13.5 6.5 16 5.5z'/>",
        "map" => "<path d='M9 4L3 6.5v13.5l6-2.5 6 2.5 6-2.5V4l-6 2.5z'/><path d='M9 4v13.5'/><path d='M15 6.5V20'/>",
        "p-text" => "<path d='M5 7V5h14v2'/><path d='M12 5v14'/><path d='M9 19h6'/>",
        "p-paragraph" => "<path d='M4 6h16'/><path d='M4 10h16'/><path d='M4 14h16'/><path d='M4 18h9'/>",
        "p-line" => "<path d='M4 18L20 6'/>",
        "p-box" => "<rect x='4' y='6' width='16' height='12'/>",
        "p-image" => "<rect x='3' y='5' width='18' height='14' rx='2'/><circle cx='8.5' cy='10' r='1.5'/><path d='M4 18l5-5 3 3 4-5 5 6'/>",
        "p-barcode" => "<path d='M4 6v12'/><path d='M7 6v12'/><path d='M11 6v12'/><path d='M13 6v12'/><path d='M17 6v12'/><path d='M20 6v12'/>",
        _ => "<circle cx='12' cy='12' r='8'/>",
    }
}

/// The icon `name` as inline SVG, hidden from assistive technology (its button or label names it).
pub fn icon(name: &str) -> String {
    format!(
        "<svg class=\"i\" viewBox=\"0 0 24 24\" aria-hidden=\"true\" focusable=\"false\">{}</svg>",
        paths(name).replace('\'', "\"")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every icon the Studio draws has its own drawing, and none carries a script or a style.
    #[test]
    fn every_icon_is_drawn_and_inert() {
        for name in [
            "logo", "back", "desktop", "tablet", "phone", "paper", "undo", "redo", "data", "visuals", "templates", "layers", "format", "query",
            "notes", "code", "spark", "info", "lock", "versions", "export", "share", "publish", "plus", "up", "close", "check", "page", "filter", "dim", "measure", "key", "kpi",
            "gauge", "column", "bar", "line", "area", "donut", "table", "treemap", "scatter", "heatmap", "bar3d", "cloud", "narrative", "map", "pivot", "pane-left", "pane-inspector", "chev",
            "p-text", "p-paragraph", "p-line", "p-box", "p-image", "p-barcode",
        ] {
            assert_ne!(paths(name), paths("no such icon"), "{name}");
            let svg = icon(name);
            assert!(svg.starts_with("<svg class=\"i\"") && svg.ends_with("</svg>"), "{name}");
            assert!(!svg.contains("script") && !svg.contains("style") && !svg.contains('\''), "{name}");
        }
    }
}
