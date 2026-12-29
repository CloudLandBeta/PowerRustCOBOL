// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The **Theme** button of an insight's page (spec 125): its reader looks at the insight in another theme, when its
//! developer allows it (`change_theme`). The part dresses the document it has open; nothing is asked of the Backend, and
//! nobody else sees it.

/// Written after the export, whose `prDrop` it uses, before the page's start.
pub const THEME_JS: &str = r###"
// ── theme ───────────────────────────────────────────────────────────────────

const theming = root.querySelector('.pr-insight-theme');
let themes = []; // the ones the insight lets its readers choose, each with three of its colors
let wearing = null; // the one it is seen in; none is as it was designed

// Shown on a page a theme changes: sheets are printed in their own colors. A page that is only read still changes.
function themeShown() {
  theming.hidden = !(state.started && themes.length && state.view.mode !== 'kiosk' && !pages.querySelector('.pr-insight-sheets'));
  if (theming.hidden) theming.open = false;
  if (theming.hidden || theming.querySelector('button')) return;
  const choice = (name, text, colors) => {
    const b = pressed('', '', () => wear(name));
    const dots = made('span', 'pr-insight-dots', '');
    for (const c of colors) dots.append(made('i', '', ''));
    [...dots.children].forEach((dot, i) => (dot.style.background = colors[i]));
    b.append(dots, text);
    b.setAttribute('aria-pressed', String(name === wearing));
    b.dataset.theme = name ?? '';
    return b;
  };
  theming.querySelector('div').replaceChildren(
    choice(null, 'As designed', []),
    ...themes.map((t) => choice(t.name, t.name[0].toUpperCase() + t.name.slice(1), t.colors)),
  );
}

function wear(name) {
  theming.open = false;
  theming.querySelector('summary').focus();
  kioskWait();
  try {
    call('wear', { theme: name });
  } catch (e) {
    return toast(String((e && e.message) || e));
  }
  wearing = name;
  for (const b of theming.querySelectorAll('button')) b.setAttribute('aria-pressed', String(b.dataset.theme === (name ?? '')));
  layout(false);
}
prDrop(theming);
"###;

/// The styles of the same.
pub const THEME_CSS: &str = r###"
.pr-insight-theme button { display: flex; align-items: center; gap: 10px; white-space: nowrap; }
.pr-insight-theme button[aria-pressed="true"] { font-weight: 600; }
.pr-insight-theme button[aria-pressed="true"]::after { content: "✓"; margin-left: auto; }
.pr-insight-dots { display: inline-flex; width: 42px; }
.pr-insight-dots i { width: 14px; height: 14px; box-sizing: border-box; border: 1px solid rgba(246, 248, 250, 0.45); }
.pr-insight-dots i:first-child { border-radius: 4px 0 0 4px; }
.pr-insight-dots i:last-child { border-radius: 0 4px 4px 0; }
"###;
