// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The insight's own filters in the browser (spec 124 R16): the script and the style the published page and the Studio's
//! Preview share. The part writes the controls (`parts/insight/src/bar.rs`); this puts them in the bar above the page or
//! in the panel at its left, folds the panel to a strip, opens it as a sheet where the page is narrow, and turns what the
//! reader does into the part's `slice` and `clear`. It is written here because this crate keeps no JavaScript files.

pub(super) const FILTERS_CSS: &str = r###"
/* The filters in a panel at the page's left (FiltersAt): each a section that opens under its name. Folded, it is a strip
   with a button for each; where the page is narrow it is a sheet over it. */
.pr-insight-work { flex: 1; display: flex; gap: 12px; align-items: flex-start; min-width: 0; }
.pr-insight-main { flex: 1; min-width: 0; align-self: stretch; display: flex; flex-direction: column; }
.pr-insight-side {
  flex: none; box-sizing: border-box; width: 272px; max-height: calc(100vh - 24px); position: sticky; top: 12px;
  display: flex; flex-direction: column; font-size: 13px; border-radius: 10px;
  border: 1px solid rgba(110, 118, 129, 0.45); background: rgba(127, 137, 155, 0.08);
}
.pr-insight-side[hidden], .pr-insight-filters-open[hidden] { display: none; }
.pr-insight-side.pr-folded { width: 44px; }
.pr-insight-side.pr-folded .pr-insight-side-open, .pr-insight-side:not(.pr-folded) .pr-insight-rail { display: none; }
.pr-insight-side-open { display: flex; flex-direction: column; min-height: 0; }
.pr-insight-side-head { display: flex; align-items: center; gap: 8px; padding: 6px 6px 6px 14px; }
.pr-insight-side-head h2 { margin: 0; flex: 1; font-size: 14px; font-weight: 600; }
.pr-insight-side svg, .pr-insight-filters-open svg {
  width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round;
}
.pr-insight-side-head button, .pr-insight-rail button {
  font: inherit; color: inherit; width: 32px; height: 32px; padding: 0; display: grid; place-items: center; position: relative;
  border: 0; border-radius: 7px; background: transparent; cursor: pointer; flex: none;
}
.pr-insight-side-head button:hover, .pr-insight-rail button:hover { background: rgba(127, 137, 155, 0.22); }
.pr-insight-side-list { overflow: auto; min-height: 0; border-top: 1px solid rgba(110, 118, 129, 0.35); scrollbar-width: thin; }
.pr-insight-side-foot { padding: 8px 14px; }
.pr-insight-side-foot button, .pr-insight-filters-open {
  font: inherit; color: inherit; background: transparent; border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 7px;
  padding: 4px 10px; cursor: pointer;
}
.pr-insight-side-foot button:disabled { opacity: 0.5; cursor: default; }
.pr-insight-filters-open { display: inline-flex; align-items: center; gap: 6px; }
.pr-insight-rail, .pr-insight-rail-list { display: flex; flex-direction: column; align-items: center; gap: 4px; }
.pr-insight-rail { padding: 6px 0; overflow: auto; }
.pr-insight-rail-list { padding-top: 6px; border-top: 1px solid rgba(110, 118, 129, 0.35); }
.pr-insight-rail .pr-insight-set { background: rgba(47, 129, 247, 0.28); }
.pr-insight-rail-count {
  position: absolute; top: 0; right: 0; min-width: 15px; height: 15px; border-radius: 8px; padding: 0 3px; box-sizing: border-box;
  background: #1f6feb; color: #ffffff; font-size: 10px; font-weight: 700; line-height: 15px; text-align: center;
}
.pr-insight-side .pr-insight-bar { display: block; margin: 0; }
.pr-insight-side .pr-insight-filter {
  display: flex; align-items: flex-start; flex-wrap: nowrap; gap: 0; padding: 0; border: 0; border-radius: 0; font-size: 13px;
  border-bottom: 1px solid rgba(110, 118, 129, 0.35);
}
.pr-insight-side .pr-insight-filter details { flex: 1; min-width: 0; }
.pr-insight-side .pr-insight-filter summary {
  display: flex; align-items: center; gap: 8px; padding: 9px 8px 9px 12px; list-style: none;
}
.pr-insight-side .pr-insight-filter summary::-webkit-details-marker { display: none; }
.pr-insight-side .pr-insight-filter summary::before {
  content: ""; flex: none; width: 6px; height: 6px; border: solid currentColor; border-width: 0 1.6px 1.6px 0; opacity: 0.7;
  transform: rotate(-45deg);
}
.pr-insight-side .pr-insight-filter details[open] > summary::before { transform: rotate(45deg); }
.pr-insight-side .pr-insight-filter summary b { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
.pr-insight-side .pr-insight-filter summary span { margin-left: auto; flex: 0 1 auto; min-width: 34px; max-width: 60%; opacity: 0.8; text-align: right; }
.pr-insight-side .pr-insight-filter.pr-insight-set summary span { opacity: 1; font-weight: 600; }
.pr-insight-side .pr-insight-filter > button { width: 26px; height: 26px; margin: 6px 6px 0 0; flex: none; }
.pr-insight-side .pr-insight-offer {
  position: static; min-width: 0; max-width: none; max-height: 250px; padding: 0 12px 12px 26px; background: transparent; color: inherit;
  box-shadow: none; border-radius: 0; scrollbar-width: thin;
}
.pr-insight-side .pr-insight-offer label { overflow-wrap: anywhere; }
.pr-insight-side .pr-insight-offer label[hidden] { display: none; }
.pr-insight-side .pr-insight-offer p { color: inherit; opacity: 0.8; }
.pr-insight-side .pr-insight-offer label > span { width: 44px; flex: none; }
.pr-insight-side .pr-insight-filter input[data-end], .pr-insight-side input[type="search"] {
  flex: 1; min-width: 0; width: 100%; box-sizing: border-box; font: inherit; color: inherit; background: transparent; padding: 4px 7px;
  border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 6px;
}
.pr-insight-side input[type="search"] { margin-bottom: 6px; }
.pr-insight-side :focus-visible, .pr-insight-filters-open:focus-visible { outline: 2px solid #2f81f7; outline-offset: -2px; }
.pr-insight-side.pr-sheet {
  position: fixed; inset: 0 auto 0 0; z-index: 60; width: min(320px, 88%); max-height: none; border-radius: 0; border-width: 0 1px 0 0;
  background: var(--pr-insight-ground, #0f1524); transform: translateX(-102%); visibility: hidden;
}
.pr-insight-side.pr-sheet.pr-moved { transition: transform 0.2s, visibility 0.2s; }
.pr-insight-side.pr-sheet.pr-moved.pr-shown { transition: transform 0.2s; }
.pr-insight-side.pr-sheet.pr-shown { transform: none; visibility: visible; box-shadow: 0 0 0 100vmax rgba(0, 0, 0, 0.5); }
@media (prefers-reduced-motion: reduce) { .pr-insight-side.pr-sheet.pr-moved, .pr-insight-side.pr-sheet.pr-moved.pr-shown { transition: none; } }
"###;

pub(super) const FILTERS_JS: &str = r###"
// ── the insight's own filters (spec 124 R16) ──────────────────────────────────
// Shared by a published insight's page and by the Studio's Preview. The part writes the filters as controls; this turns
// their events into `slice` and `clear`. A list's values are asked of the Backend when it is opened, as a visual's data
// is: the part names the filter, never a query's text.
//
// `o`: `root` the page, `side` the empty panel, `bar` where the controls go, `opener` the button that opens the panel where
// the page is narrow; `call(fn, arg)` the part; `page()`; `version`; `words` for the part, or none for English;
// `send(frame)` a call to the Backend, answered as the part reads it, or null with no Backend to ask; `gesture(kind, arg)`;
// `may()` whether the reader may set a filter now; `relayout()` the page has another width. `keep` is what outlives the
// elements: `open` the filters that show, `folded`, `found` the text of each box, `asked` the lists asked already, `shown` the sheet.
const PR_NARROW = 700;
const prIcon = (path) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${path}"/></svg>`;
const PR_FUNNEL = prIcon('M4 5h16l-6.2 7.4V19l-3.6-2v-4.6z');
const PR_FOLD = prIcon('M11 6l-6 6 6 6M19 6l-6 6 6 6');

function prFilters(o) {
  const { root, side, bar, opener, keep } = o;
  keep.found ||= new Map();
  keep.asked ||= new Set();
  side.innerHTML = `<div class="pr-insight-side-open"><div class="pr-insight-side-head"><h2></h2><button type="button" data-fold>${PR_FOLD}</button></div>`
    + '<div class="pr-insight-side-list"></div><div class="pr-insight-side-foot"><button type="button" data-all></button></div></div>'
    + `<div class="pr-insight-rail"><button type="button" data-unfold>${PR_FUNNEL}<span class="pr-insight-rail-count"></span></button><div class="pr-insight-rail-list"></div></div>`;
  const at = (s) => side.querySelector(s);
  const [title, foldB, list, all, unfoldB, count, rail] = ['h2', '[data-fold]', '.pr-insight-side-list', '[data-all]', '[data-unfold]', '.pr-insight-rail-count', '.pr-insight-rail-list'].map(at);
  let set = 0;
  let readOnly = false;
  const panel = () => !side.hidden;
  const sheet = () => side.classList.contains('pr-sheet');
  const seen = () => !panel() || (sheet() ? side.classList.contains('pr-shown') : !keep.folded);

  function find(box) {
    const text = box.value.trim().toLocaleLowerCase();
    let any = false;
    for (const label of box.parentElement.querySelectorAll('label')) {
      label.hidden = !!text && !label.textContent.toLocaleLowerCase().includes(text);
      any ||= !label.hidden;
    }
    box.parentElement.querySelector('.pr-insight-none')?.remove();
    if (any) return;
    const p = document.createElement('p');
    p.className = 'pr-insight-none';
    p.textContent = noneLike;
    box.parentElement.append(p);
  }
  let noneLike = '';

  // What is open stays open, and the control that had the keyboard has it again.
  function render() {
    const active = document.activeElement;
    const held = bar.contains(active) || side.contains(active) ? active.dataset.at || '' : '';
    const caret = held && active.matches('[data-find]') ? [active.selectionStart, active.selectionEnd] : null;
    const shown = o.call('filters', { page: o.page(), words: o.words });
    const scrolls = new Map([...bar.querySelectorAll('.pr-insight-offer')].map((e) => [e.closest('[data-filter]').dataset.filter, e.scrollTop]));
    bar.innerHTML = shown.html; // the part's markup: every text in it is escaped
    const boxes = [...bar.querySelectorAll('[data-filter]')];
    side.hidden = shown.at === 'bar' || !boxes.length;
    set = shown.set;
    if (!keep.open) {
      keep.open = new Set(panel() ? boxes.slice(0, 3).map((b) => b.dataset.filter) : []);
      keep.folded = shown.at === 'folded';
    }
    for (const b of boxes) {
      const d = b.querySelector('details');
      if (d) d.open = keep.open.has(b.dataset.filter);
    }
    if (panel()) {
      if (bar.parentElement !== list) list.append(bar);
      const w = shown.words;
      title.textContent = w.title;
      side.setAttribute('aria-label', w.title);
      for (const [b, word] of [[foldB, w.fold], [unfoldB, w.unfold]]) {
        b.title = word;
        b.setAttribute('aria-label', word);
      }
      all.textContent = w.clearAll;
      all.disabled = set === 0 || readOnly;
      noneLike = w.noneLike;
      count.textContent = String(set);
      count.hidden = set === 0;
      rail.innerHTML = shown.rail; // as the controls
      opener.innerHTML = PR_FUNNEL;
      opener.append(set ? `${w.title} (${set})` : w.title);
    }
    for (const box of bar.querySelectorAll('[data-find]')) {
      box.value = keep.found.get(box.closest('[data-filter]').dataset.filter) || '';
      if (box.value) find(box);
    }
    for (const e of bar.querySelectorAll('.pr-insight-offer')) e.scrollTop = scrolls.get(e.closest('[data-filter]').dataset.filter) || 0;
    place();
    const again = held && bar.querySelector(`[data-at="${CSS.escape(held)}"]`);
    if (again) again.focus({ preventScroll: true });
    if (again && caret) again.setSelectionRange(...caret);
    if (panel()) askOpen();
  }

  function place() {
    const narrow = panel() && root.clientWidth < PR_NARROW;
    side.classList.toggle('pr-sheet', narrow);
    side.classList.toggle('pr-folded', !narrow && !!keep.folded);
    if (!narrow) keep.shown = false;
    side.classList.toggle('pr-shown', !!keep.shown);
    opener.hidden = !narrow;
    opener.setAttribute('aria-expanded', String(side.classList.contains('pr-shown')));
  }

  function askOpen() {
    if (!seen()) return;
    for (const b of bar.querySelectorAll('[data-kind="values"]')) {
      if (b.querySelector('details').open && !keep.asked.has(b.dataset.filter)) ask(b.dataset.filter);
    }
  }

  async function ask(filter) {
    const frames = o.call('offer', { filter, version: o.version() });
    const sent = frames.map((f) => o.send(f));
    if (sent.some((s) => s === null)) return;
    keep.asked.add(filter);
    const answers = await Promise.all(sent.map((s) => s.catch((e) => ({ status: '90', truncated: false, message: String((e && e.message) || e), columns: [], rows: [] }))));
    if (!bar.isConnected) return;
    o.call('offered', { filter, answers });
    render();
  }

  function fold(folded) {
    if (sheet()) {
      side.classList.add('pr-moved');
      side.classList.toggle('pr-shown', !folded);
      keep.shown = !folded;
      place();
      (folded ? opener : foldB).focus();
    } else {
      keep.folded = folded;
      place();
      (folded ? unfoldB : foldB).focus();
      o.relayout();
    }
    askOpen();
  }

  function close(d) {
    d.open = false;
    keep.open.delete(d.parentElement.dataset.filter);
  }

  function clicked(e) {
    const b = e.target.closest('button');
    const box = e.target.closest('[data-filter]');
    if (b && b.dataset.clear) return o.may() && o.gesture('clear', { what: b.dataset.clear });
    const d = box && e.target.closest('summary')?.parentElement;
    if (!d) return;
    const filter = box.dataset.filter;
    // The click opens or closes it once this returns.
    if (d.open) return keep.open.delete(filter);
    if (!panel()) for (const other of bar.querySelectorAll('details[open]')) close(other);
    keep.open.add(filter);
    if (box.dataset.kind === 'values') ask(filter);
  }

  bar.addEventListener('click', clicked);
  bar.addEventListener('change', (e) => {
    const box = e.target.closest('[data-filter]');
    if (!box || e.target.matches('[data-find]') || !o.may()) return;
    const field = box.dataset.field;
    if (box.dataset.kind === 'values') o.gesture('slice', { field, values: [...box.querySelectorAll('input:checked')].map((i) => i.value) });
    else o.gesture('slice', { field, from: box.querySelector('[data-end="from"]').value, to: box.querySelector('[data-end="to"]').value });
  });
  bar.addEventListener('input', (e) => {
    if (!e.target.matches('[data-find]')) return;
    keep.found.set(e.target.closest('[data-filter]').dataset.filter, e.target.value);
    find(e.target);
  });
  side.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b === foldB) fold(true);
    else if (b === unfoldB) fold(false);
    else if (b === all) {
      if (o.may()) o.gesture('clear', { what: 'all' });
    } else if (b.dataset.go) {
      keep.open.add(b.dataset.go);
      fold(false);
      render();
      const box = bar.querySelector(`[data-filter="${CSS.escape(b.dataset.go)}"]`);
      box?.querySelector('summary').focus();
      box?.scrollIntoView({ block: 'nearest' });
    }
  });
  opener.addEventListener('click', () => fold(false));

  // In the bar a list closes on Escape, and on a press anywhere else; the sheet does too.
  function pressed(e) {
    if (!bar.isConnected) return document.removeEventListener('pointerdown', pressed);
    if (!panel()) {
      for (const d of bar.querySelectorAll('details[open]')) if (!d.contains(e.target)) close(d);
    } else if (sheet() && side.classList.contains('pr-shown') && !side.contains(e.target)) fold(true);
  }
  document.addEventListener('pointerdown', pressed);
  // Another width may leave no room for the panel beside the page, or give it back.
  new ResizeObserver(() => { if (bar.isConnected) place(); }).observe(root);
  root.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !(bar.contains(e.target) || side.contains(e.target))) return;
    const d = !panel() && e.target.closest('details[open]');
    if (d) {
      close(d);
      d.querySelector('summary').focus();
    } else if (sheet()) fold(true);
  });

  return {
    render,
    place,
    // How much of the page's width the panel takes.
    width: () => (panel() && !sheet() ? side.offsetWidth + 12 : 0),
    readOnly(v) {
      readOnly = v;
      bar.inert = v;
      all.disabled = v || set === 0;
    },
  };
}
"###;
