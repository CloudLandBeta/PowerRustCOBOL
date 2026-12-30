// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The page of a Visual Insights bundle (spec 117 §5.1, T25): `index.html`, `insight.css` and
//! `index.js`, written by Rust at every publish and never kept as hand-edited files (WASM-002 Q6, as
//! the host page of a Web Build). Each starts with the generated-code banner and carries no timestamp,
//! so the same input gives the same bytes. `{{TITLE}}`, `{{CSS_SRI}}` and `{{JS_SRI}}` in the page are
//! filled by [`super::assemble_insight_bundle`].

use super::ask::{ASK_CSS, ASK_JS};
use super::behind::BEHIND_JS;
use super::explain::{EXPLAIN_CSS, EXPLAIN_JS};
use super::export::{EXPORT_CSS, EXPORT_JS};
use super::filters::{FILTERS_CSS, FILTERS_JS};
use super::look::LOOK_JS;
use super::notes::{NOTES_CSS, NOTES_JS};
use super::sheets::SHEETS_JS;
use super::theme::{THEME_CSS, THEME_JS};
use crate::hostpage::{BANNER_CSS, BANNER_HTML, BANNER_JS};

/// `index.html`: the doctype, the banner, then the page.
/// The page's Content Security Policy, as its `<meta>` says it. A server that serves a version's files sends it as a
/// header too, with `frame-ancestors 'self'`, which a `<meta>` cannot carry ([`crate::csp::nginx_insights`]). `blob:` is
/// for the worker the page makes of the script it has checked ([`super::behind`]); no script comes from one.
pub const PAGE_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; connect-src 'self'; img-src 'self' data:; worker-src blob:; base-uri 'none'; form-action 'none'";

pub fn index_html() -> String {
    let body = r###"<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- A Visual Insights bundle's page (spec 117 §5.1). -->
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="{{CSP}}">
<title>{{TITLE}}</title>
<meta name="pr-insight-wasm" content="{{PART_WASM_SRI}}">
<link rel="stylesheet" href="insight.css" integrity="{{CSS_SRI}}" crossorigin="anonymous">
<link rel="modulepreload" href="insight.js" integrity="{{PART_JS_SRI}}" crossorigin="anonymous">
<script type="module" src="index.js" integrity="{{JS_SRI}}" crossorigin="anonymous"></script>
</head>
<body>
<main id="pr-insight" class="pr-insight">
  <div class="pr-insight-head">
    <button type="button" class="pr-insight-filters-open" hidden></button>
    <nav class="pr-insight-tabs" aria-label="Pages" hidden></nav>
    <details class="pr-insight-drop pr-insight-theme" hidden><summary>Theme</summary><div></div></details>
    <details class="pr-insight-drop pr-insight-export" hidden><summary>Export</summary><div></div></details>
    <button type="button" class="pr-insight-notes-open" aria-expanded="false" hidden>Notes</button>
  </div>
  <div class="pr-insight-ask" role="search" hidden>
    <input type="text" maxlength="1000" autocomplete="off" aria-label="Ask in words" placeholder="Ask in words, such as: sales by region this year">
    <button type="button">Ask</button>
    <p role="status" hidden></p>
  </div>
  <div class="pr-insight-work">
    <aside class="pr-insight-side" aria-label="Filters" hidden></aside>
    <div class="pr-insight-main">
      <div class="pr-insight-bar" role="group" aria-label="Filters"></div>
      <div class="pr-insight-filters" aria-label="Selections"></div>
      <p class="pr-insight-notice" hidden></p>
      <div class="pr-insight-asked" role="region" aria-label="Asked in words" hidden></div>
      <div class="pr-insight-pages"></div>
    </div>
  </div>
  <aside class="pr-insight-notes" aria-label="Notes" hidden></aside>
  <aside class="pr-insight-explained" aria-label="Explain" hidden></aside>
  <div class="pr-insight-toast" role="status" aria-live="polite"></div>
</main>
<noscript>This insight needs JavaScript and WebAssembly.</noscript>
</body>
</html>
"###;
    format!("<!DOCTYPE html>\n{BANNER_HTML}{}", body.replace("{{CSP}}", PAGE_CSP))
}

/// `insight.css`.
pub fn insight_css() -> String {
    let mut s = String::from(BANNER_CSS);
    s.push_str(
        r###"/* SPDX-License-Identifier: Apache-2.0 */
/* A Visual Insights bundle's stylesheet (spec 117 §5.1).
   The part's markup carries classes, never style attributes (the page's CSP is style-src 'self'): the
   page sets each card's place and colors through the CSSOM, as --pr-insight-columns, --pr-iv-card,
   --pr-iv-ink, --pr-iv-muted and --pr-iv-rule. */

.pr-insight {
  font: 14px/1.4 system-ui, -apple-system, "Segoe UI", Roboto, Ubuntu, sans-serif;
  margin: 0;
  padding: 12px;
  box-sizing: border-box;
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}
body { margin: 0; }
.pr-insight-pages { flex: 1; display: flex; flex-direction: column; }

.pr-insight-tabs { display: flex; gap: 4px; margin-bottom: 8px; flex-wrap: wrap; }
.pr-insight-tabs button {
  font: inherit; border: 1px solid transparent; border-radius: 6px; padding: 4px 12px;
  background: transparent; color: inherit; cursor: pointer;
}
.pr-insight-tabs button[aria-current="page"] { border-color: currentColor; font-weight: 600; }

/* The insight's own filters (spec 124 R16) in the bar: a list opens over the page; a range and a period have two ends. */
.pr-insight-bar { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 8px; }
.pr-insight-bar:empty { display: none; }
.pr-insight-filter {
  display: inline-flex; align-items: center; gap: 6px; position: relative; min-height: 30px; padding: 0 10px;
  border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 8px; font-size: 12px; box-sizing: border-box;
  flex-wrap: wrap; max-width: 100%;
}
.pr-insight-filter.pr-insight-set { border-color: currentColor; }
.pr-insight-filter.pr-insight-nowhere { opacity: 0.55; }
.pr-insight-filter summary { cursor: pointer; padding: 5px 0; white-space: nowrap; }
.pr-insight-filter summary span { display: inline-block; max-width: 220px; overflow: hidden; text-overflow: ellipsis; vertical-align: bottom; }
.pr-insight-filter > label { display: inline-flex; align-items: center; gap: 4px; }
.pr-insight-filter input[data-end] {
  font: inherit; width: 124px; padding: 2px 4px; border-radius: 5px; border: 1px solid rgba(110, 118, 129, 0.45);
  background: transparent; color: inherit;
}
.pr-insight-filter button {
  font: inherit; border: 0; border-radius: 999px; width: 20px; height: 20px; cursor: pointer; background: transparent; color: inherit;
}
.pr-insight-offer {
  position: absolute; z-index: 20; top: calc(100% + 4px); left: 0; min-width: 180px; max-width: 320px; max-height: 300px;
  overflow: auto; padding: 8px 10px; border-radius: 8px; background: #1f2328; color: #f6f8fa; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
}
.pr-insight-offer label { display: flex; align-items: center; gap: 8px; padding: 3px 0; cursor: pointer; }
.pr-insight-offer p { margin: 4px 0; color: #b1bac4; }

.pr-insight-filters { display: flex; gap: 6px; flex-wrap: wrap; min-height: 0; margin-bottom: 8px; }
.pr-insight-filters:empty { display: none; }
.pr-insight-chip {
  display: inline-flex; align-items: center; gap: 6px; padding: 2px 4px 2px 10px; border-radius: 999px;
  background: #1f2328; color: #f6f8fa; font-size: 12px;
}
.pr-insight-chip button {
  font: inherit; border: 0; border-radius: 999px; width: 20px; height: 20px; cursor: pointer;
  background: transparent; color: inherit;
}
.pr-insight-chip button:focus-visible { outline: 2px solid #f6f8fa; }

.pr-insight-notice { padding: 8px 12px; border-radius: 6px; background: #fff8c5; color: #1f2328; }

.pr-insight-page {
  display: grid;
  grid-template-columns: repeat(var(--pr-insight-columns, 12), minmax(0, 1fr));
  grid-auto-rows: 64px;
  gap: 12px;
  padding: 4px;
  border-radius: 10px;
  position: relative;
  flex: 1 0 auto;
  align-content: start;
}

.pr-insight-card {
  --pr-iv-card: #131b2e; --pr-iv-ink: #f6f8fa; --pr-iv-muted: #858a94; --pr-iv-rule: #404757;
  background: var(--pr-iv-card);
  color: var(--pr-iv-ink);
  border-radius: 12px;
  border: 1px solid rgba(148, 170, 210, 0.15);
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.22);
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  position: relative;
  z-index: 1;
  box-sizing: border-box;
}
/* Off the grid (spec 125): placed by the host. */
.pr-insight-card.pr-free { position: absolute; }
.pr-insight-card > .pr-insight-title, .pr-insight-card > .pr-insight-trail, .pr-insight-card > .pr-insight-body { z-index: 1; }
.pr-insight-title { position: relative; }
.pr-insight-title { font-size: 13px; font-weight: 600; margin: 0; padding: 10px 12px 0; }
/* The levels of a visual to drill down in: those above are buttons, the one shown is bold, those below are to come. */
.pr-insight-trail { position: relative; display: flex; align-items: center; gap: 5px; padding: 3px 12px 0; font-size: 11px; line-height: 18px; white-space: nowrap; overflow-x: auto; scrollbar-width: none; }
.pr-insight-trail > :is(span, i) { opacity: 0.72; font-style: normal; }
.pr-insight-trail > b { font-weight: 600; }
.pr-insight-trail button { font: inherit; color: inherit; background: none; border: 0; border-radius: 4px; padding: 0 3px; margin: 0 -3px; cursor: pointer; text-decoration: underline; text-underline-offset: 2px; }
.pr-insight-trail button:hover { background: color-mix(in srgb, currentColor 14%, transparent); }
.pr-insight-trail button:focus-visible { outline: 2px solid currentColor; }
#pr-insight[data-mode="readonly"] .pr-insight-trail button { cursor: default; text-decoration: none; }
.pr-insight-body { flex: 1; min-height: 0; padding: 6px 8px 8px; position: relative; overflow: auto; }
/* A chart is a picture: a drag over it brushes or does nothing, never selects its text (a table's
   text stays selectable, to copy). */
.pr-insight-body > svg { display: block; -webkit-user-select: none; user-select: none; }
.pr-insight-message { color: var(--pr-iv-muted); font-size: 12px; padding: 8px 4px; margin: 0; }
.pr-insight-busy::after {
  content: ""; position: absolute; inset: 0; background: var(--pr-iv-card); opacity: 0.4; pointer-events: none;
}
/* While its data is on the way, a ring turns over the card (operator, 2026-12-26). An answer that comes at once shows none. */
.pr-insight-card:has(> .pr-insight-busy)::after {
  content: ""; position: absolute; z-index: 3; top: 50%; left: 50%; width: 28px; height: 28px; margin: -14px 0 0 -14px;
  box-sizing: border-box; border-radius: 50%; border: 3px solid var(--pr-iv-rule); border-top-color: var(--pr-iv-ink);
  background: var(--pr-iv-card); box-shadow: 0 0 0 6px var(--pr-iv-card); pointer-events: none;
  animation: pr-spin 0.9s linear infinite, pr-in-fade 0.15s 0.15s backwards;
}
.pr-insight-card.pr-insight-sheets:has(> .pr-insight-busy)::after { top: 48px; } /* as tall as its sheets: at the first one's head */
/* One number has no room for both, and an old one would be read as the new. */
[data-kind="kpi"] > .pr-insight-busy > * { opacity: 0; transition: opacity 0.1s 0.15s; }
@keyframes pr-spin { to { transform: rotate(1turn); } }
@keyframes pr-wait { 50% { opacity: 0.35; } }

/* Marks: a pointer on what can be selected; dimmed marks fade (their text keeps its tone, T23). */
.pr-insight-body [data-key] { cursor: pointer; }
/* A 3D chart is turned by dragging it; what it can do is said until it is done once. A finger that starts sideways turns
   it, and one that starts up or down scrolls the page, which a chart as wide as a phone would else hold still. */
[data-kind="bar3d"] .pr-insight-body { overflow: hidden; touch-action: pan-y; }
[data-kind="bar3d"] .pr-insight-body svg.pr-iv-bar3d, [data-kind="bar3d"] .pr-insight-body svg.pr-iv-bar3d [data-key] { cursor: grab; }
[data-kind="bar3d"] .pr-insight-body.pr-turning, [data-kind="bar3d"] .pr-insight-body.pr-turning * { cursor: grabbing !important; }
[data-kind="bar3d"] .pr-insight-body::before {
  content: attr(data-hint); position: absolute; right: 10px; bottom: 4px; z-index: 2; font-size: 11px; color: var(--pr-iv-muted);
  background: var(--pr-iv-card); border-radius: 6px; padding: 1px 6px; opacity: 0; transition: opacity 0.2s 0.25s ease-out; pointer-events: none;
}
[data-kind="bar3d"] .pr-insight-body:has(> svg.pr-iv-bar3d):not(.pr-turned):is(:hover, :focus-visible)::before { opacity: 0.92; transition-delay: 0s; }
/* InsightMode ReadOnly: the marks and a chip's × do nothing. */
#pr-insight[data-mode="readonly"] .pr-insight-body [data-key] { cursor: default; }
#pr-insight[data-mode="readonly"] [data-kind="bar3d"] .pr-insight-body [data-key] { cursor: grab; }
.pr-insight-chip button:disabled { cursor: default; opacity: 0.4; }
/* Text on a chart lets the pointer through to the mark under it: a slice's share, a bar's value. */
.pr-insight-body svg text { pointer-events: none; }
.pr-iv-mark { transition: opacity 0.2s ease-out, transform 0.18s ease-out, filter 0.18s ease-out; transform-box: fill-box; transform-origin: 50% 50%; }

/* Under the pointer (spec 125 R5): the card, then the mark. */
.pr-insight-card { transition: transform 0.25s cubic-bezier(.22,.8,.3,1); }
.pr-insight-card[data-hover="lift"].pr-over { transform: translateY(-6px); }
.pr-insight-card[data-hover="grow"].pr-over { transform: scale(1.03); }
.pr-insight-card[data-hover="tilt"].pr-over { transform: perspective(900px) rotateX(var(--pr-rx, 0deg)) rotateY(var(--pr-ry, 0deg)); transition-duration: 0.1s; }
[data-kind="column"] .pr-iv-mark, [data-kind="bar3d"] .pr-iv-mark { transform-origin: 50% 100%; }
[data-kind="bar"] .pr-iv-mark { transform-origin: 0 50%; }
[data-mark-hover="lift"] svg .pr-iv-mark.pr-over { transform: translateY(-4px); }
[data-mark-hover="grow"] svg .pr-iv-mark.pr-over { transform: scale(1.06); }
[data-mark-hover="grow"] svg circle.pr-iv-mark.pr-over { transform: scale(1.6); }
[data-mark-hover="grow"] svg.pr-iv-scatter circle.pr-iv-mark.pr-over { transform: scale(1.15); }
[data-mark-hover="bright"] svg .pr-iv-mark.pr-over { filter: brightness(1.25); }
.pr-insight-tip {
  position: fixed; z-index: 200; pointer-events: none; max-width: 320px; padding: 6px 10px; border-radius: 8px;
  background: rgba(15, 20, 34, 0.96); color: #f6f8fa; font-size: 12px; line-height: 1.35;
  border: 1px solid rgba(255, 255, 255, 0.16); box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
}
.pr-insight-tip[hidden] { display: none; }

/* How a card comes in, and what it does while it is there (R6). `translate` and `scale` leave `transform` to the pointer. */
.pr-insight-card.pr-entering { animation: var(--pr-ms, 600ms) var(--pr-ease, ease-out) var(--pr-delay, 0ms) backwards; }
.pr-insight-card[data-enter="fade"].pr-entering { animation-name: pr-in-fade; }
.pr-insight-card[data-enter="rise"].pr-entering { animation-name: pr-in-rise; }
.pr-insight-card[data-enter="slide"].pr-entering { animation-name: pr-in-slide; }
.pr-insight-card[data-enter="zoom"].pr-entering { animation-name: pr-in-zoom; }
@keyframes pr-in-fade { from { opacity: 0; } }
@keyframes pr-in-rise { from { opacity: 0; translate: 0 28px; } }
@keyframes pr-in-slide { from { opacity: 0; translate: -36px 0; } }
@keyframes pr-in-zoom { from { opacity: 0; scale: 0.86; } }
.pr-insight-card[data-idle="float"]:not(.pr-entering) { animation: pr-float 6s ease-in-out infinite; }
.pr-insight-card[data-idle="pulse"]:not(.pr-entering) { animation: pr-pulse 3.2s ease-in-out infinite; }
@keyframes pr-float { 50% { translate: 0 -5px; } }
@keyframes pr-pulse { 50% { scale: 1.012; filter: brightness(1.1); } }

/* What moves behind the page, or behind a card (R7): transforms and opacity only, which cost no drawing. */
.pr-iv-backdrop { position: absolute; inset: 0; overflow: hidden; border-radius: inherit; pointer-events: none; z-index: 0; }
.pr-iv-backdrop svg { position: absolute; inset: 0; width: 100%; height: 100%; }
/* A light is wider than its picture: shown whole, or its edge would show as it moves. */
.pr-bd-aurora svg, .pr-bd-drift svg { inset: -15%; width: 130%; height: 130%; overflow: visible; will-change: transform; }
.pr-bd-aurora .pr-bd-1 { animation: pr-aurora-a var(--pr-turn) ease-in-out infinite; }
.pr-bd-aurora .pr-bd-2 { animation: pr-aurora-b var(--pr-turn) ease-in-out infinite; }
.pr-bd-aurora .pr-bd-3 { animation: pr-aurora-a var(--pr-turn) ease-in-out infinite reverse; }
.pr-bd-aurora .pr-bd-4 { animation: pr-aurora-b var(--pr-turn) ease-in-out infinite reverse; }
@keyframes pr-aurora-a { 33% { transform: translate(14%, 10%) scale(1.15); } 66% { transform: translate(-8%, 14%) scale(0.92); } }
@keyframes pr-aurora-b { 33% { transform: translate(-12%, 12%) scale(0.9); } 66% { transform: translate(9%, -10%) scale(1.18); } }
.pr-bd-drift .pr-bd-1 { animation: pr-drift var(--pr-turn) ease-in-out infinite alternate; }
.pr-bd-drift .pr-bd-2 { animation: pr-drift var(--pr-turn) ease-in-out infinite alternate-reverse; }
@keyframes pr-drift { from { transform: translateX(-12%); } to { transform: translateX(12%); } }
.pr-bd-waves svg { width: 200%; right: auto; animation: pr-wave var(--pr-turn) linear infinite; will-change: transform; }
.pr-bd-waves .pr-bd-2 { animation-duration: calc(var(--pr-turn) * 0.7); }
.pr-bd-waves .pr-bd-3 { animation-duration: calc(var(--pr-turn) * 0.5); }
@keyframes pr-wave { to { transform: translateX(-50%); } }
.pr-bd-constellation svg { animation: pr-drift-slow var(--pr-turn) ease-in-out infinite alternate; will-change: transform; }
@keyframes pr-drift-slow { from { transform: scale(1.08) translate(-1.5%, -1%); } to { transform: scale(1.08) translate(1.5%, 1%); } }
.pr-bd-constellation svg:not(.pr-bd-1) { animation: pr-drift-slow var(--pr-turn) ease-in-out infinite alternate, pr-twinkle 5s ease-in-out infinite; will-change: transform, opacity; }
.pr-bd-constellation svg.pr-bd-3 { animation-delay: 0s, -1.7s; }
.pr-bd-constellation svg.pr-bd-4 { animation-delay: 0s, -3.4s; }
@keyframes pr-twinkle { 50% { opacity: 0.3; } }
/* Each star is on a line as wide as its place, which moves by its own width; a comet's line leans. */
.pr-bd-stars i, .pr-bd-stars b { position: absolute; left: 0; width: 100%; height: 0; --pr-one: calc(var(--pr-turn) * var(--pr-turns)); animation: pr-fly var(--pr-one) linear calc(var(--pr-one) * var(--pr-from) * -1) infinite; will-change: transform; }
.pr-bd-stars i { transform: translateX(calc(var(--pr-from) * 100%)); }
.pr-bd-stars i::before { content: ""; position: absolute; width: calc(var(--pr-size) * 1.25px); height: calc(var(--pr-size) * 1.25px); border-radius: 50%; background: currentColor; }
.pr-bd-stars .pr-bd-glow::before { box-shadow: 0 0 calc(4px + var(--pr-size) * 2px) calc(var(--pr-size) * 0.8px) currentColor; }
.pr-bd-stars b { --pr-tilt: 8deg; opacity: 0; transform-origin: 0 0; animation-name: pr-comet; }
.pr-bd-stars .pr-bd-up { --pr-tilt: -6deg; }
.pr-bd-stars b::before { content: ""; position: absolute; right: 100%; top: -1px; width: 170px; height: 2px; border-radius: 2px; background: linear-gradient(to right, transparent, currentColor); }
.pr-bd-stars b::after { content: ""; position: absolute; left: -3px; top: -2.5px; width: 5px; height: 5px; border-radius: 50%; background: currentColor; box-shadow: 0 0 12px 3px currentColor; }
@keyframes pr-fly { from { transform: translateX(-2%); } to { transform: translateX(102%); } }
@keyframes pr-comet { 0% { opacity: 1; transform: rotate(var(--pr-tilt)) translateX(-2%); } 9% { opacity: 1; transform: rotate(var(--pr-tilt)) translateX(130%); } 9.1%, 100% { opacity: 0; transform: rotate(var(--pr-tilt)) translateX(130%); } }

/* The table visual. */
.pr-iv-text { font-size: 14px; line-height: 1.55; color: var(--pr-iv-ink); overflow-wrap: anywhere; }
.pr-iv-text > * { margin: 0 0 8px; }
.pr-iv-text > :last-child { margin-bottom: 0; }
.pr-iv-text h4 { font-size: 17px; line-height: 1.3; font-weight: 600; }
.pr-iv-text ul { padding-left: 18px; }
.pr-iv-text li { margin: 0 0 4px; }
.pr-iv-table { width: 100%; border-collapse: collapse; font-size: 12px; color: var(--pr-iv-ink); }
.pr-iv-table th { color: var(--pr-iv-muted); font-weight: 600; text-align: left; }
.pr-iv-table th, .pr-iv-table td { padding: 4px 8px; border-bottom: 1px solid var(--pr-iv-rule); }
.pr-iv-table .pr-iv-num { text-align: right; font-variant-numeric: tabular-nums; }
.pr-iv-table tr.pr-iv-dim { color: var(--pr-iv-muted); }
/* A pivot table: what heads its columns and its rows stays while the rest scrolls, over what passes under it. */
.pr-iv-pivot { border-collapse: separate; border-spacing: 0; }
.pr-iv-pivot th, .pr-iv-pivot td { white-space: nowrap; }
.pr-iv-pivot thead { position: sticky; top: -6px; z-index: 2; }
.pr-iv-pivot thead th { background: var(--pr-iv-card); vertical-align: bottom; }
.pr-iv-pivot tr > th:first-child[scope="row"], .pr-iv-pivot thead tr:first-child > th:first-child { position: sticky; left: -8px; z-index: 1; background: var(--pr-iv-card); }
.pr-iv-pivot th[scope="row"] { color: inherit; font-weight: 400; }
.pr-iv-pivot th.pr-iv-num { text-align: right; }
.pr-iv-pivot :is(tr.pr-iv-group, tr.pr-iv-total) > *, .pr-iv-pivot td.pr-iv-total { font-weight: 600; }
.pr-iv-pivot :is(th, td).pr-iv-total { border-left: 1px solid var(--pr-iv-rule); }
.pr-iv-pivot tr.pr-iv-total > * { border-top: 1px solid var(--pr-iv-muted); border-bottom: 0; }
.pr-iv-pivot .pr-iv-in1 > th { padding-left: 24px; }
.pr-iv-pivot .pr-iv-in2 > th { padding-left: 40px; }
.pr-iv-pivot .pr-iv-in3 > th { padding-left: 56px; }
.pr-iv-pivot .pr-iv-in4 > th { padding-left: 72px; }
.pr-iv-pivot .pr-iv-in5 > th { padding-left: 88px; }
/* A row with none under it has no arrow: its name starts where one after an arrow does. */
.pr-iv-pivot .pr-iv-in1:not(.pr-iv-group) > th { padding-left: 40px; }
.pr-iv-pivot .pr-iv-in2:not(.pr-iv-group) > th { padding-left: 56px; }
.pr-iv-pivot .pr-iv-in3:not(.pr-iv-group) > th { padding-left: 72px; }
.pr-iv-pivot .pr-iv-in4:not(.pr-iv-group) > th { padding-left: 88px; }
.pr-iv-pivot .pr-iv-in5:not(.pr-iv-group) > th { padding-left: 104px; }
.pr-iv-fold { width: 18px; height: 18px; margin: -2px 2px -2px -4px; padding: 0; border: 0; border-radius: 4px; background: none; color: var(--pr-iv-muted); cursor: pointer; vertical-align: middle; }
.pr-iv-fold::before { content: ""; display: block; width: 6px; height: 6px; margin: 0 auto; border: solid currentColor; border-width: 0 1.5px 1.5px 0; transform: translateY(-1.5px) rotate(45deg); transition: transform 0.15s ease-out; }
.pr-iv-fold[aria-expanded="false"]::before { transform: translateX(-1.5px) rotate(-45deg); }
.pr-iv-fold:hover { background: color-mix(in srgb, currentColor 16%, transparent); }
.pr-iv-fold:focus-visible { outline: 2px solid var(--pr-iv-ink); }

/* A page as its sheets, always white, one under the other. */
.pr-insight-page.pr-insight-paper { display: block; }
.pr-insight-card.pr-insight-sheets { background: none; border: 0; box-shadow: none; color: inherit; overflow: visible; }
.pr-insight-sheets > .pr-insight-body { overflow: visible; min-height: 96px; }
.pr-insight-paperbar { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; margin: 0 0 12px; font-size: 12px; }
.pr-insight-paperbar button {
  font: inherit; color: inherit; background: transparent; border: 1px solid currentColor; border-radius: 6px; padding: 4px 12px; cursor: pointer;
}
.pr-insight-sheets details { font-size: 12px; margin: 0 0 12px; }
.pr-insight-sheet { width: 100%; margin: 0 auto 16px; background: #ffffff; box-shadow: 0 2px 12px rgba(0, 0, 0, 0.28); }
/* A dashboard's marks are a picture on a sheet: nothing to select. */
.pr-insight-sheet svg { display: block; width: 100%; height: 100%; }
.pr-insight-sheet [data-key] { pointer-events: none; }
.pr-insight-print { display: none; }
@media print {
  .pr-insight-printing, .pr-insight-printing body { margin: 0 !important; padding: 0 !important; height: auto !important; overflow: visible !important; background: #ffffff !important; }
  .pr-insight-printing body > * { display: none !important; }
  .pr-insight-printing body > .pr-insight-print { display: block !important; }
  .pr-insight-print > div { overflow: hidden; break-inside: avoid; print-color-adjust: exact; -webkit-print-color-adjust: exact; }
  .pr-insight-print > div:not(:last-child) { break-after: page; }
  .pr-insight-print svg { display: block; }
}

.pr-insight-toast {
  position: fixed; bottom: 16px; left: 50%; transform: translateX(-50%);
  background: #1f2328; color: #f6f8fa; border-radius: 6px; padding: 6px 14px; font-size: 12px;
  opacity: 0; transition: opacity 0.2s ease-out; pointer-events: none;
}
.pr-insight-toast.pr-shown { opacity: 1; }

@media (prefers-reduced-motion: reduce) {
  .pr-iv-mark, .pr-insight-toast, .pr-insight-card { transition: none; }
  .pr-insight-card, .pr-iv-backdrop svg, .pr-iv-backdrop svg *, .pr-bd-stars i, .pr-bd-stars b { animation: none !important; }
  .pr-insight-card.pr-over, .pr-iv-mark.pr-over { transform: none !important; }
  .pr-insight-card:has(> .pr-insight-busy)::after { animation: pr-wait 2s ease-in-out infinite; }
}
"###,
    );
    s.push_str(FILTERS_CSS);
    s.push_str(NOTES_CSS);
    s.push_str(EXPORT_CSS);
    s.push_str(THEME_CSS);
    s.push_str(EXPLAIN_CSS);
    s.push_str(ASK_CSS);
    s
}

/// How the page and its cards look and move (spec 125), as a module for the Studio's canvas (`part/look.js`). `setColors` is the page's own in [`index_js`].
pub fn look_js() -> String {
    format!(
        "{BANNER_JS}// SPDX-License-Identifier: Apache-2.0\n\
         function setColors(el, c) {{\n  if (!c) return;\n  for (const k of ['card', 'ink', 'muted', 'rule']) el.style.setProperty(`--pr-iv-${{k}}`, c[k]);\n}}\n\n\
         {LOOK_JS}\n{BEHIND_JS}\n{SHEETS_JS}\n{FILTERS_JS}\nexport {{ setColors, prCompiled, prBehind, prPictures, prSoon, prDressPage, prDressCard, prPlace, prEnter, prGrow, prTrails, prPointer, prTurns, prSheets, prBoard, prClock, prShowSheets, prPrintsAs, prFilters }};\n"
    )
}

/// `index.js`: the page's script.
pub fn index_js() -> String {
    let mut s = String::from(BANNER_JS);
    s.push_str(
        r###"// SPDX-License-Identifier: Apache-2.0
// A Visual Insights bundle's page (spec 117 §5.1, T25).
//
// It runs the insight part (`insight.js` + `insight.wasm`) over the frozen document (`insight.json`):
// it lays out the page for the window's width, asks each visual's data, draws it, and turns clicks,
// Shift-clicks, drags and chip buttons into the part's gestures (§7.5).
//
// The page never opens a connection and never holds a token. Data is asked through the application
// that shows the insight, which sets, before this script runs:
//
//   globalThis.prInsightHost = { call(frame) }  // frame: a remote-call frame's JSON text;
//                                                // answers a Promise of the RETURNING group's JSON text
//
// A host may also offer `note(o)`, which the page tells when it is ready, which page it shows, which
// value of which visual was clicked, and what is selected (a desktop form's InsightSelection, the
// Clicked… properties and their events), and may call
// `globalThis.prInsightSetSlicers(json)` with the application's slicers (a form's InsightFilters:
// field names and values, never SQL), and `globalThis.prInsightSetView(json)` with how the page is
// laid out and used (a form's InsightFormFactor and InsightMode): `{formFactor, mode, kioskSeconds,
// notes, ask, export}`, where `formFactor` is `desktop`, `tablet`, `phone`, `paper` (the page as the sheets it prints on) or empty (the page's
// own width chooses), and
// `mode` is `interactive`, `readonly` (a click or a drag selects nothing) or `kiosk` (the next page
// every `kioskSeconds`, the wait starting again at each gesture). A host may set
// `globalThis.prInsightView` to the same object before this script runs, for the first layout; there, `params` is what the
// insight's address gives its parameters, `{name: [value, …]}`, read once as the page starts. It may ask the insight in
// words with `globalThis.prInsightAsk(question)` (a form's InsightAsk), and hears how each question ended, the reader's
// too, in a note: `{note: 'asked', question, answer, error}`.
//
// A host that can save a file offers `save(files)`, `files` being `[{name, text}]`: the page then has an Export button with
// the formats of the view's `export` (`Insight` there: the ones the insight lists). An injected host may offer `print()`,
// for the page's Print button where there is no browser to print, and `language`, how it writes numbers and dates.
//
// The desktop web view injects it. A deployed application's player shows the page in a sandboxed
// frame instead (plan §10.6), where nothing can be injected: with no host and a parent, the page posts
// `{t: 'pr-insight-hello'}` to its parent and takes one MessagePort, from its parent only, in a
// `{t: 'pr-insight-host', view}` answer. Over that port it sends `{t: 'call', id, frame}` and
// `{t: 'note', note}` and `{t: 'save', files}`, and it hears `{t: 'answer', id, ok, returning | error}`, `{t: 'slicers', json}`,
// `{t: 'page', id}`, `{t: 'view', json}` and `{t: 'ask', question}`. The frame's origin is opaque, so the page can reach
// neither the player's document nor its storage. Without a host the page is laid out and says where
// to open it.
//
// Every file the page runs is pinned by `index.html` (spec 117 plan P13), whose own hash is in the
// version's manifest: `index.js` and the stylesheet by their integrity, `insight.js` by a
// `modulepreload` with its integrity (the module map then holds that copy, and the import below takes
// it), and `insight.wasm` by the hash in `<meta name="pr-insight-wasm">`, fetched with it. A copy that
// differs from the one the host checked is not run.

import init, * as loaded from './insight.js';
let part = loaded; // with its copy behind the page, once started (prBehind)

const root = document.getElementById('pr-insight');
const pages = root.querySelector('.pr-insight-pages');
const tabs = root.querySelector('.pr-insight-tabs');
const filters = root.querySelector('.pr-insight-filters');
const notice = root.querySelector('.pr-insight-notice');
const toastEl = root.querySelector('.pr-insight-toast');
let host = globalThis.prInsightHost;

const state = {
  page: '',
  report: false, // the page is a paper report page
  started: false, // the pages' tabs are built: before then a page asked for is kept in `wanted`
  wanted: '', // the page the application asked for before the page had started
  appSlicers: [], // the application's slicers (prInsightSetSlicers), on every page
  selection: 'null', // the last selection told to the host, as JSON
  version: 'draft',
  answers: new Map(), // visual id → its last answer
  messages: new Map(), // visual id → what it says instead of data, kept across a relayout
  running: new Map(), // visual id → its animation's token
  asked: new Map(), // visual id → its last question's token: a late answer to an older one is not shown
  brushing: null,
  suppressClick: false,
  view: { formFactor: '', mode: 'interactive', kioskSeconds: 30, notes: false, ask: false, export: [] }, // prInsightSetView
};

const call = (fn, arg) => JSON.parse(part[fn](JSON.stringify(arg)));

function cardOf(visual) {
  return pages.querySelector(`.pr-insight-card[data-visual="${CSS.escape(visual)}"]`);
}

function message(visual, text) {
  state.messages.set(visual, text);
  const card = cardOf(visual);
  if (!card) return;
  pictures.drop(visual);
  const body = card.querySelector('.pr-insight-body');
  body.classList.remove('pr-insight-busy');
  body.replaceChildren();
  const p = document.createElement('p');
  p.className = 'pr-insight-message';
  p.textContent = text;
  body.append(p);
  explainShown(visual);
}

function setColors(el, c) {
  if (!c) return;
  el.style.setProperty('--pr-iv-card', c.card);
  el.style.setProperty('--pr-iv-ink', c.ink);
  el.style.setProperty('--pr-iv-muted', c.muted);
  el.style.setProperty('--pr-iv-rule', c.rule);
}

"###,
    );
    s.push_str(LOOK_JS);
    s.push_str(BEHIND_JS);
    s.push_str(SHEETS_JS);
    s.push_str(FILTERS_JS);
    s.push_str(
        r###"
prPointer(root, () => true);
// Turning a chart is looking at it: a page that is only read allows it too.
const turnable = prTurns(root, {
  part: () => part,
  draw: (visual) => {
    const answer = state.answers.get(visual);
    state.running.delete(visual);
    const arg = answer && picture(visual, answer, 1, null);
    if (arg) pictures.now(visual, arg);
  },
  may: () => {
    kioskWait();
    return true;
  },
  done: () => {},
  words: { turn: 'Drag to turn', keys: '3D chart: the arrow keys turn it, and Home puts it back' },
});

// ── layout ────────────────────────────────────────────────────────────────────

// `entering`: the page comes in, and its cards with it; else it is only laid out again.
function layout(entering) {
  const sk = call('skeleton', state.view.formFactor
    ? { page: state.page, formFactor: state.view.formFactor }
    : { page: state.page, width: Math.round(innerWidth - own.width()) });
  // Laid out again, a visual shows the picture it has until the one for its new size is there.
  const was = entering ? [] : [...pages.querySelectorAll('.pr-insight-card[data-visual]')].map((c) => [c.dataset.visual, [...c.querySelector('.pr-insight-body').childNodes]]);
  pages.innerHTML = sk.html; // the part's markup: every text in it is escaped
  prDressPage(pages.firstElementChild, sk);
  // Whatever the form shows behind the page: the tabs, the filters and the chips are read on the page's own color.
  root.style.backgroundColor = sk.ground;
  root.style.color = sk.ink;
  root.style.setProperty('--pr-insight-ground', sk.ground);
  root.style.colorScheme = sk.dark ? 'dark' : 'light'; // a date box's own button
  state.report = sk.report;
  sk.cards.forEach((c, i) => {
    const card = cardOf(c.visual);
    if (!card) return;
    prDressCard(card, c);
    if (entering) prEnter(card, i);
  });
  for (const [visual, nodes] of was) cardOf(visual)?.querySelector('.pr-insight-body').replaceChildren(...nodes);
  for (const visual of state.asked.keys()) busy(visual);
  turnable();
  for (const [visual, answer] of state.answers) draw(visual, answer, 1, null);
  for (const [visual, text] of state.messages) message(visual, text);
  showBoard();
  themeShown();
  notesDrawn();
  explainShown();
  askedDrawn();
}

// What a dashboard page prints: its visuals as they are now.
const printed = () => ({ part, page: state.page, answers: state.answers, messages: state.messages });
prPrintsAs(() => (state.started && !state.report && state.answers.size + state.messages.size > 0 ? printed() : null));

// A dashboard page shown as its sheets (InsightFormFactor Paper), once its visuals have what they show.
function showBoard() {
  const body = state.report ? null : pages.querySelector('.pr-insight-sheets > .pr-insight-body');
  if (!body) return;
  if (state.answers.size + state.messages.size === 0) return body.classList.add('pr-insight-busy');
  prShowSheets(body, prBoard(printed()), { part, words: SHEET_WORDS });
}

const SHEET_WORDS = { sheet: '{} sheet', sheets: '{} sheets', print: 'Print or save as PDF' };

// The window has another width: sheets follow it by themselves.
function relayout() {
  if (!pages.querySelector('.pr-insight-sheets')) layout(false);
}

// ── drawing ───────────────────────────────────────────────────────────────────

// What the part draws `visual` from, for its card as it is now; none without a card.
function picture(visual, answer, t, previous) {
  const body = cardOf(visual)?.querySelector('.pr-insight-body');
  // The laid-out size: a card coming in, or under the pointer, is drawn bigger or smaller than it is.
  return body && {
    page: state.page, visual, answer,
    width: Math.max(40, body.clientWidth - 16), height: Math.max(40, body.clientHeight - 14),
    t, previous, reduceMotion: prReduced.matches, now: prClock(), language: prLanguage(),
  };
}

const pictures = prPictures({
  part: () => part,
  place(visual, out) {
    const card = cardOf(visual);
    if (!card) return;
    const body = card.querySelector('.pr-insight-body');
    body.innerHTML = out.markup; // the part's markup: every text in it is escaped
    if (!state.asked.has(visual)) body.classList.remove('pr-insight-busy');
    setColors(card, out.colors);
  },
  failed: (visual, e) => message(visual, String((e && e.message) || e)),
});

// Worked out behind the page, and placed when it is there.
function draw(visual, answer, t, previous) {
  const arg = picture(visual, answer, t, previous);
  if (arg) pictures.ask(visual, arg);
}

function animate(visual, answer, previous) {
  const token = {};
  state.running.set(visual, token);
  const card = cardOf(visual);
  // Until a newer answer takes over.
  if (card) prGrow(card, (t) => draw(visual, answer, t, previous), () => state.running.get(visual) === token);
}

// ── asking ────────────────────────────────────────────────────────────────────

// A paper report page: its rows are read part by part, then its sheets are shown.
let reading = 0;
async function askSheets({ visual }) {
  const body = cardOf(visual)?.querySelector('.pr-insight-body');
  if (!body) return;
  body.classList.add('pr-insight-busy');
  const turn = ++reading;
  const live = () => turn === reading && body.isConnected;
  try {
    await prSheets(body, {
      part, page: state.page, version: state.version, live, ask: (frame) => host.call(frame),
      words: SHEET_WORDS,
    });
  } catch (e) {
    if (live()) message(visual, String((e && e.message) || e));
  }
}

const busy = (visual) => cardOf(visual)?.querySelector('.pr-insight-body').classList.add('pr-insight-busy');

async function ask(request) {
  if (request.paper) return askSheets(request);
  const { visual } = request;
  const page = state.page;
  const mine = {};
  state.asked.set(visual, mine);
  // Answered; false when the reader is on another page, or has asked something newer of this visual.
  const settled = () => page === state.page && state.asked.get(visual) === mine && state.asked.delete(visual);
  if (request.error) {
    settled();
    message(visual, request.error);
    return;
  }
  busy(visual);
  try {
    const returning = await host.call(request.frame);
    if (!settled()) return;
    const answer = JSON.parse(part.answer(returning));
    if (answer.status === '90') {
      message(visual, answer.message || 'The data could not be read.');
      return;
    }
    if (answer.status === '20') {
      state.answers.delete(visual);
      message(visual, 'No data for these filters.');
      return;
    }
    const previous = state.answers.get(visual) || null;
    state.messages.delete(visual);
    state.answers.set(visual, answer);
    explainShown(visual);
    animate(visual, answer, previous);
  } catch (e) {
    if (settled()) message(visual, String((e && e.message) || e));
  }
}

const note = (o) => {
  if (host && typeof host.note === 'function') host.note(o);
};

async function show(page) {
  state.page = page;
  call('visit', { page });
  const number = [...tabs.querySelectorAll('button')].findIndex((b) => b.dataset.page === page) + 1;
  note({ note: 'page', page, number: Math.max(1, number) });
  if (state.selection !== 'null') {
    state.selection = 'null';
    note({ note: 'selection', selection: null });
  }
  state.answers.clear();
  state.messages.clear();
  state.running.clear();
  state.asked.clear();
  pictures.drop();
  questions.drop();
  renderChips([]);
  own.render();
  for (const b of tabs.querySelectorAll('button')) b.setAttribute('aria-current', b.dataset.page === page ? 'page' : 'false');
  layout(true);
  // The application's slicers hold on every page: set before the page asks, so its first requests carry them.
  for (const s of state.appSlicers) {
    try {
      renderChips(call('slice', { page, version: state.version, ...s }).chips);
    } catch {
      // A field no query of this page has: the slicer waits for a page that has it.
    }
  }
  if (state.appSlicers.length > 0) own.render();
  if (!host || typeof host.call !== 'function') {
    notice.textContent = 'This insight reaches its data through the application that shows it: open it there.';
    notice.hidden = false;
    return;
  }
  askedAgain();
  await Promise.all(call('requests', { page, version: state.version }).map(ask));
  if (page === state.page) showBoard();
}

// ── gestures (§7.5) ───────────────────────────────────────────────────────────

let currentChips = [];
function renderChips(chips) {
  currentChips = chips;
  filters.replaceChildren();
  for (const chip of chips) {
    const el = document.createElement('span');
    el.className = 'pr-insight-chip';
    el.title = chip.tip || '';
    el.append(chip.text);
    const clear = document.createElement('button');
    clear.type = 'button';
    clear.textContent = '×';
    clear.setAttribute('aria-label', `Clear ${chip.text}`);
    clear.disabled = state.view.mode === 'readonly';
    clear.addEventListener('click', () => {
      if (!readerMay()) return;
      if (chip.kind === 'drill') gesture('rise', { visual: chip.visual, to: 0 });
      else gesture('clear', { what: chip.kind === 'selection' ? 'selection' : chip.field });
    });
    el.append(clear);
    filters.append(el);
  }
}

// The insight's own filters (spec 124 R16), in the bar or the panel.
const own = prFilters({
  root,
  side: root.querySelector('.pr-insight-side'),
  bar: root.querySelector('.pr-insight-bar'),
  opener: root.querySelector('.pr-insight-filters-open'),
  keep: {},
  call,
  page: () => state.page,
  version: () => state.version,
  send: (frame) => (host && typeof host.call === 'function' ? Promise.resolve(host.call(frame)).then((text) => JSON.parse(part.answer(text))) : null),
  gesture: (kind, arg) => gesture(kind, arg),
  may: () => readerMay(),
  relayout: () => relayout(),
});

const questions = prSoon((requests) => {
  askedAgain();
  Promise.all(requests.map(ask)).then(showBoard);
});

let toastTimer = 0;
function toast(text) {
  if (!text) return;
  toastEl.textContent = text;
  toastEl.classList.add('pr-shown');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastEl.classList.remove('pr-shown'), 2500);
}

function gesture(kind, arg) {
  let out;
  try {
    out = call(kind, { page: state.page, version: state.version, ...arg });
  } catch (e) {
    toast(String((e && e.message) || e));
    return;
  }
  renderChips(out.chips);
  own.render();
  prTrails(pages, out.trails);
  for (const visual of out.moved || []) state.answers.delete(visual); // of another level
  toast(out.toast);
  // A click on a value is told first (a desktop form's onInsightVisualClick), then the selection it made.
  if (out.clicked) notes.clicked = { page: state.page, ...out.clicked, value: String(out.clicked.value) };
  if (out.clicked) note({ note: 'click', visual: out.clicked.visual, field: out.clicked.field, value: out.clicked.value });
  const selection = JSON.stringify(out.selection ?? null);
  if (selection !== state.selection) {
    state.selection = selection;
    note({ note: 'selection', selection: out.selection ?? null });
  }
  const asked = new Set(out.requests.map((r) => r.visual));
  // The others keep their data; their highlight may have changed (the selecting visual, the one before).
  for (const [visual, answer] of state.answers) if (!asked.has(visual)) draw(visual, answer, 1, null);
  if (!host || typeof host.call !== 'function') return;
  for (const r of out.requests) {
    if (r.paper) continue;
    state.asked.set(r.visual, {}); // what is on its way answers an older question
    busy(r.visual);
  }
  // A reader ticks several values one after the other: they are one question.
  questions.add(out.requests, kind === 'slice' ? 200 : 0);
}

// A reader's gesture: refused in ReadOnly, and in Kiosk it starts the page's wait again.
function readerMay() {
  if (state.view.mode === 'readonly') return false;
  kioskWait();
  return true;
}

pages.addEventListener('click', (e) => {
  if (state.suppressClick) {
    state.suppressClick = false;
    return;
  }
  if (!readerMay()) return;
  const mark = e.target.closest('.pr-insight-body [data-key]');
  const card = e.target.closest('.pr-insight-card');
  const up = e.target.closest('.pr-insight-trail [data-rise]');
  if (up && card) return void gesture('rise', { visual: card.dataset.visual, to: Number(up.dataset.rise) });
  if (!mark || !card) return;
  gesture('select', { visual: card.dataset.visual, value: mark.dataset.key, level: Number(mark.dataset.level || 0), add: e.shiftKey });
});

// Every press is a click of its own: a drag let go outside the pages has no click there, and the next one is not its.
addEventListener('pointerdown', () => { state.suppressClick = false; }, true);

// Brushing: a drag across a line or area chart selects the period between the points nearest its ends.
pages.addEventListener('pointerdown', (e) => {
  const card = e.target.closest('.pr-insight-card[data-kind="line"], .pr-insight-card[data-kind="area"]');
  if (!card || e.button !== 0 || state.view.mode === 'readonly') return;
  state.brushing = { visual: card.dataset.visual, x: e.clientX };
});

addEventListener('pointerup', (e) => {
  const b = state.brushing;
  state.brushing = null;
  if (!b || Math.abs(e.clientX - b.x) < 8) return;
  const card = cardOf(b.visual);
  const answer = state.answers.get(b.visual);
  if (!card || !answer) return;
  const marks = [...card.querySelectorAll('.pr-insight-body circle[data-key]')].map((m) => {
    const r = m.getBoundingClientRect();
    return { key: m.dataset.key, x: r.left + r.width / 2 };
  });
  if (marks.length === 0) return;
  const nearest = (x) => marks.reduce((best, m) => (Math.abs(m.x - x) < Math.abs(best.x - x) ? m : best)).key;
  state.suppressClick = true;
  if (!readerMay()) return;
  gesture('brush', { visual: b.visual, from: nearest(b.x), to: nearest(e.clientX), answer });
});

// The application's slicers (a form's InsightFilters), applied as the filter bar's: each field set
// to its values, and the fields it set before and no longer names cleared.
globalThis.prInsightSetSlicers = (json) => {
  let wanted = [];
  try {
    wanted = json ? JSON.parse(json).slicers || [] : [];
  } catch {
    return;
  }
  const end = (v) => (v == null ? undefined : String(v));
  wanted = wanted.map((s) => ({ field: String(s.field), values: (s.values || []).map(String), from: end(s.from), to: end(s.to) }));
  const fields = new Set(wanted.map((s) => s.field));
  for (const s of state.appSlicers) if (!fields.has(s.field)) gesture('clear', { what: s.field });
  state.appSlicers = wanted;
  if (state.page) for (const s of wanted) gesture('slice', s);
};

// The application moved the page (a desktop form's InsightGoToPage or Page).
globalThis.prInsightShowPage = (id) => {
  // Asked before the tabs exist (the host answers the hello at once): shown first, once started.
  if (!state.started) {
    state.wanted = id ? String(id) : '';
    return;
  }
  if (id && id !== state.page && [...tabs.querySelectorAll('button')].some((b) => b.dataset.page === id)) show(id);
};

// How the application lays the page out and lets it be used (a form's InsightFormFactor and
// InsightMode). An unknown word is the default, as the form's lists offer only the known ones.
function setView(v) {
  const ff = ['desktop', 'tablet', 'phone', 'paper'].includes(String(v?.formFactor || '').toLowerCase()) ? String(v.formFactor).toLowerCase() : '';
  const mode = ['readonly', 'kiosk'].includes(String(v?.mode || '').toLowerCase()) ? String(v.mode).toLowerCase() : 'interactive';
  const seconds = Number(v?.kioskSeconds) > 0 ? Number(v.kioskSeconds) : 30;
  const changed = ff !== state.view.formFactor;
  const was = state.view.mode;
  state.view = { formFactor: ff, mode, kioskSeconds: seconds, notes: v?.notes === true, ask: v?.ask === true, export: Array.isArray(v?.export) ? v.export.map(String) : [] };
  root.dataset.mode = mode;
  if (mode !== was) renderChips(currentChips); // a chip's × is off in ReadOnly, and so is the bar
  own.readOnly(mode === 'readonly');
  if (changed && state.page && !state.report) layout(false);
  notesShown();
  exportShown();
  themeShown();
  explainShown();
  askShown();
  kioskWait();
}

globalThis.prInsightSetView = (json) => {
  try {
    setView(json ? JSON.parse(json) : {});
  } catch {
    // Not JSON: the view stays as it was.
  }
};

// Kiosk: the next page (after the last, the first) every kioskSeconds while nobody touches the page.
let kioskTimer = 0;
function kioskWait() {
  clearTimeout(kioskTimer);
  if (state.view.mode !== 'kiosk') return;
  kioskTimer = setTimeout(() => {
    const ids = [...tabs.querySelectorAll('button')].map((b) => b.dataset.page);
    if (ids.length > 1) show(ids[(ids.indexOf(state.page) + 1) % ids.length]);
    kioskWait();
  }, state.view.kioskSeconds * 1000);
}

"###,
    );
    s.push_str(NOTES_JS);
    s.push_str(EXPORT_JS);
    s.push_str(THEME_JS);
    s.push_str(EXPLAIN_JS);
    s.push_str(ASK_JS);
    s.push_str(
        r###"
// ── start ─────────────────────────────────────────────────────────────────────

let resizeTimer = 0;
addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(relayout, 150);
});

// The host a player gives the page shown in its frame, or null when no parent answers in time.
function frameHost() {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      removeEventListener('message', hello);
      resolve(null);
    }, 5000);
    function hello(e) {
      if (e.source !== parent || !e.data || e.data.t !== 'pr-insight-host' || !e.ports || e.ports.length !== 1) return;
      clearTimeout(timer);
      removeEventListener('message', hello);
      const port = e.ports[0];
      const waiting = new Map();
      let next = 1;
      port.onmessage = (m) => {
        const d = m.data || {};
        if (d.t === 'answer' && waiting.has(d.id)) {
          const w = waiting.get(d.id);
          waiting.delete(d.id);
          if (d.ok) w.resolve(String(d.returning));
          else w.reject(new Error(String(d.error || 'the application refused the call')));
        } else if (d.t === 'slicers') globalThis.prInsightSetSlicers(d.json);
        else if (d.t === 'page') globalThis.prInsightShowPage(d.id);
        else if (d.t === 'view') globalThis.prInsightSetView(d.json);
        else if (d.t === 'ask') globalThis.prInsightAsk(d.question);
      };
      if (e.data.view) globalThis.prInsightView = e.data.view;
      resolve({
        call: (frame) => new Promise((ok, fail) => {
          const id = next++;
          waiting.set(id, { resolve: ok, reject: fail });
          port.postMessage({ t: 'call', id, frame });
        }),
        note: (o) => port.postMessage({ t: 'note', note: o }),
        save: (files) => port.postMessage({ t: 'save', files }),
      });
    }
    addEventListener('message', hello);
    parent.postMessage({ t: 'pr-insight-hello' }, '*');
  });
}

async function start() {
  if (!host && parent !== window) host = await frameHost();
  const [manifest, doc] = await Promise.all([
    fetch('manifest.json').then((r) => r.json()),
    fetch('insight.json').then((r) => r.text()),
  ]);
  const wasmIntegrity = document.querySelector('meta[name="pr-insight-wasm"]')?.content || '';
  if (!wasmIntegrity) throw new Error('the page names no hash for insight.wasm');
  // A copy other than the pinned one fails the fetch as a network error does; both are said the same way.
  const wasm = fetch(new URL('insight.wasm', import.meta.url), { integrity: wasmIntegrity }).catch(() => {
    throw new Error('insight.wasm could not be read as it was published (the network failed, or the server sent another copy)');
  });
  // The copy behind the page is the same two files; without the script's text the page draws by itself.
  const pinned = document.querySelector('link[rel="modulepreload"]')?.integrity;
  const script = pinned && fetch(new URL('insight.js', import.meta.url), { integrity: pinned }).then((r) => (r.ok ? r.text() : ''), () => '');
  const module = await prCompiled(await wasm);
  await init({ module_or_path: module });
  part = prBehind(loaded, await script, module);
  const summary = JSON.parse(part.open(doc, prClock(), JSON.stringify(globalThis.prInsightView?.params || {})));
  if (summary.problems?.length) {
    notice.textContent = summary.problems.join(' ');
    notice.hidden = false;
  }
  if (globalThis.prInsightView) setView(globalThis.prInsightView);
  state.version = String(manifest.version);
  document.title = summary.name;
  if (summary.pages.length > 1) {
    for (const p of summary.pages) {
      const b = document.createElement('button');
      b.type = 'button';
      b.dataset.page = p.id;
      b.textContent = p.name;
      b.addEventListener('click', () => {
        kioskWait();
        show(p.id);
      });
      tabs.append(b);
    }
    tabs.hidden = false;
  }
  state.started = true;
  notes.takes = summary.notes === true;
  notes.pages = summary.pages;
  asking.takes = summary.ask === true;
  exportable = summary.export || [];
  themes = summary.themes || [];
  note({ note: 'ready' });
  // The page the application asked for before the page started (a desktop host names it beforehand, a browser host
  // as soon as it hears the hello), when the insight has it; else the first.
  const wanted = state.wanted || String(globalThis.prInsightStartPage || '');
  const shown = show(summary.pages.some((p) => p.id === wanted) ? wanted : summary.pages[0].id);
  notesShown();
  exportShown();
  askShown();
  await shown;
}

start().catch((e) => {
  notice.textContent = `This insight could not start: ${String((e && e.message) || e)}`;
  notice.hidden = false;
});
"###,
    );
    s
}
