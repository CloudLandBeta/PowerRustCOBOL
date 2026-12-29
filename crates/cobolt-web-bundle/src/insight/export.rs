// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The **Export** button of an insight's page (spec 117 §12.7, §13): what the page shows, as files. The application says
//! which formats it allows (`InsightAllowExport`), or leaves it to the insight's own list; the part makes the files from
//! the answers the page has, and the host saves them, as a sandboxed frame may not.

/// Written after the notes, whose `pressed` it uses, before the page's start.
pub const EXPORT_JS: &str = r###"
// ── export (§13) ────────────────────────────────────────────────────────────

const exporting = root.querySelector('.pr-insight-export');
let exportable = []; // the formats the insight lists for its readers

// Shown once the page has started, for a host that can save a file; a page that is only read still exports.
function exportShown() {
  const allowed = state.view.export;
  const formats = allowed.filter((f) => f !== 'Insight');
  if (allowed.includes('Insight')) formats.push(...exportable.filter((f) => !formats.includes(f)));
  exporting.hidden = !(state.started && formats.length && state.view.mode !== 'kiosk' && host && typeof host.save === 'function');
  if (exporting.hidden) exporting.open = false;
  exporting.querySelector('div').replaceChildren(...formats.map((f) => pressed('', f, () => exportAs(f))));
}

function exportAs(format) {
  exporting.open = false;
  exporting.querySelector('summary').focus();
  kioskWait();
  try {
    const out = call('files', {
      page: state.page, version: state.version, format,
      answers: Object.fromEntries(state.answers), messages: Object.fromEntries(state.messages),
    });
    host.save(out.files);
    if (out.problems.length) toast(out.problems.length > 1 ? `${out.problems[0]} (and ${out.problems.length - 1} more)` : out.problems[0]);
  } catch (e) {
    toast(String((e && e.message) || e));
  }
}

// A list under a button of the page's head closes with a press elsewhere and with Escape.
function prDrop(list) {
  addEventListener('pointerdown', (e) => {
    if (!list.contains(e.target)) list.open = false;
  });
  list.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !list.open) return;
    list.open = false;
    list.querySelector('summary').focus();
  });
}
prDrop(exporting);
"###;

/// The styles of the same.
pub const EXPORT_CSS: &str = r###"
/* A button of the head that opens a list: the formats of Export (§13), the themes. */
.pr-insight-drop { position: relative; margin: 0 0 8px auto; }
.pr-insight-drop[hidden] { display: none; }
.pr-insight-drop:not([hidden]) ~ .pr-insight-drop, .pr-insight-drop:not([hidden]) ~ .pr-insight-notes-open { margin-left: 0; }
.pr-insight-drop summary {
  list-style: none; padding: 4px 12px; border-radius: 6px; border: 1px solid rgba(110, 118, 129, 0.45); cursor: pointer; white-space: nowrap;
}
.pr-insight-drop summary::-webkit-details-marker { display: none; }
.pr-insight-drop div {
  position: absolute; z-index: 30; top: calc(100% + 4px); right: 0; min-width: 120px; max-height: 70vh; overflow: auto; padding: 4px; border-radius: 8px;
  display: flex; flex-direction: column; background: #1f2328; color: #f6f8fa; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
}
.pr-insight-drop button { font: inherit; color: inherit; text-align: left; padding: 6px 12px; border: 0; border-radius: 5px; background: transparent; cursor: pointer; }
.pr-insight-drop button:hover { background: #424a53; }
.pr-insight-drop button:focus-visible, .pr-insight-drop summary:focus-visible { outline: 2px solid currentColor; outline-offset: 1px; }
"###;
