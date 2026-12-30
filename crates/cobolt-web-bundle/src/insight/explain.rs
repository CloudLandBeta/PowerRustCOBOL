// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Explain** on an insight's page (spec 117 §13): a button on each card, and a panel that says what the visual shows in
//! sentences, each with the rows it was worked out from. The part works it out from the answer the page has, so nothing
//! is asked of anybody; the sentences follow the filters and the selections while the panel is open.

/// Written after the notes, whose `made` and `pressed` it uses, before the page's start.
pub const EXPLAIN_JS: &str = r###"
// ── Explain (§13) ───────────────────────────────────────────────────────────

const explained = root.querySelector('.pr-insight-explained');
let explaining = ''; // the visual the panel is about

// A card with an answer offers it, except in a kiosk, where nobody sits down to read.
function explainShown(changed) {
  for (const card of pages.querySelectorAll('.pr-insight-card[data-visual]')) {
    const visual = card.dataset.visual;
    const has = state.view.mode !== 'kiosk' && state.answers.has(visual) && !state.messages.has(visual);
    const old = card.querySelector('.pr-insight-why');
    if (!has) old?.remove();
    if (!has || old) continue;
    const b = pressed('pr-insight-why', 'Explain', () => openExplain(visual));
    b.setAttribute('aria-label', `Explain ${card.querySelector('.pr-insight-title')?.textContent || visual}`);
    card.append(b);
  }
  if (!explaining || (changed && changed !== explaining)) return;
  if (state.view.mode === 'kiosk' || !cardOf(explaining)) closeExplain();
  else explainNow();
}

function openExplain(visual) {
  if (!notesPanel.hidden) closeNotes();
  explaining = visual;
  explained.hidden = false;
  explainNow();
  explained.querySelector('button').focus();
}

function closeExplain() {
  const card = cardOf(explaining);
  explaining = '';
  explained.hidden = true;
  card?.querySelector('.pr-insight-why')?.focus();
}

function explainNow() {
  const opened = [...explained.querySelectorAll('details')].map((d) => d.open);
  const closing = document.activeElement?.classList.contains('pr-insight-close');
  const head = made('header');
  const close = pressed('pr-insight-close', '×', closeExplain);
  close.setAttribute('aria-label', 'Close');
  head.append(made('h2', '', cardOf(explaining)?.querySelector('.pr-insight-title')?.textContent || explaining), close);
  const body = [];
  const [answer, instead] = [state.answers.get(explaining), state.messages.get(explaining)];
  if (instead || !answer) body.push(made('p', 'pr-insight-quiet', instead || 'The data is being read.'));
  else {
    try {
      const out = call('explain', { page: state.page, visual: explaining, answer });
      const list = made('ol');
      out.facts.forEach((fact, i) => {
        const item = made('li');
        item.append(made('p', '', fact.text), rowsUsed(out, fact.rows, opened[i]));
        list.append(item);
      });
      body.push(list, made('p', 'pr-insight-quiet', 'Worked out from what this visual shows now, with its filters.'));
    } catch (e) {
      body.push(made('p', 'pr-insight-quiet', String((e && e.message) || e)));
    }
  }
  explained.replaceChildren(head, ...body);
  if (closing) close.focus();
}

const MOST_ROWS = 100;
function rowsUsed(out, rows, open) {
  const box = made('details');
  box.open = open === true;
  box.append(made('summary', '', rows.length === 1 ? 'The row used' : `The ${rows.length} rows used`));
  const table = made('table');
  const line = (cells, tag) => {
    const tr = made('tr');
    for (const c of cells) tr.append(made(tag, '', c));
    return tr;
  };
  table.append(line(out.columns, 'th'), ...rows.slice(0, MOST_ROWS).map((r) => line(out.rows[r], 'td')));
  box.append(table);
  if (rows.length > MOST_ROWS) box.append(made('p', 'pr-insight-quiet', `The first ${MOST_ROWS} are shown.`));
  return box;
}

explained.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') closeExplain();
});
"###;

/// The styles of the same.
pub const EXPLAIN_CSS: &str = r###"
/* Explain (§13): a button on each card, and a panel beside the page. */
.pr-insight-why {
  position: absolute; top: 6px; right: 8px; z-index: 3; font: inherit; font-size: 12px; height: 24px; padding: 0 9px;
  border: 0; border-radius: 999px; background: var(--pr-iv-card); color: var(--pr-iv-ink); cursor: pointer; opacity: 0; transition: opacity 0.15s 0.25s;
}
.pr-insight-card:has(.pr-insight-mark) .pr-insight-why { right: 56px; }
.pr-insight-card:hover .pr-insight-why, .pr-insight-why:focus-visible { opacity: 1; transition-delay: 0s; } /* it goes late: a pointer trembling on the border does not make it blink */
@media (hover: none) { .pr-insight-why { opacity: 0.6; } }
@media (prefers-reduced-motion: reduce) { .pr-insight-why { transition: none; } }
.pr-insight-explained {
  position: fixed; inset: 0 0 0 auto; z-index: 150; width: min(380px, 100vw); box-sizing: border-box; padding: 12px 14px; overflow: auto;
  background: #1f2328; color: #f6f8fa; color-scheme: dark; font-size: 13px; box-shadow: -8px 0 28px rgba(0, 0, 0, 0.35);
}
.pr-insight-explained[hidden] { display: none; }
.pr-insight-explained header { display: flex; align-items: center; justify-content: space-between; }
.pr-insight-explained h2 { font-size: 15px; margin: 0; }
.pr-insight-explained ol { margin: 10px 0; padding: 0; list-style: none; display: flex; flex-direction: column; gap: 10px; }
.pr-insight-explained li { border-top: 1px solid #424a53; padding-top: 8px; }
.pr-insight-explained p { margin: 0 0 4px; overflow-wrap: anywhere; }
.pr-insight-explained summary { font-size: 12px; color: #9ecbff; cursor: pointer; }
.pr-insight-explained details { overflow-x: auto; }
.pr-insight-explained table { border-collapse: collapse; margin-top: 4px; font-size: 12px; }
.pr-insight-explained th, .pr-insight-explained td { text-align: left; padding: 2px 10px 2px 0; border-bottom: 1px solid #424a53; white-space: nowrap; }
.pr-insight-explained .pr-insight-close { font: inherit; font-size: 18px; width: 28px; height: 28px; color: inherit; cursor: pointer; background: transparent; border: 0; padding: 0; }
.pr-insight-explained button:focus-visible, .pr-insight-explained summary:focus-visible, .pr-insight-why:focus-visible { outline: 2px solid currentColor; outline-offset: 1px; }
"###;
