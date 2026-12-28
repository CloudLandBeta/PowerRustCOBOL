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
/* A value's rows at the end of its line; the button that keeps it alone shows where the pointer or the keyboard is. */
.pr-insight-offer label > small { min-width: 1.5em; font-size: 12px; opacity: 0.75; text-align: right; font-variant-numeric: tabular-nums; }
.pr-insight-offer label.pr-none { opacity: 0.6; }
.pr-insight-offer label > button {
  margin-left: auto; flex: none; font: inherit; font-size: 12px; line-height: 1; color: inherit; background: transparent; cursor: pointer;
  width: auto; height: auto; padding: 2px 6px; border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 5px; opacity: 0;
}
.pr-insight-offer label:hover > button, .pr-insight-offer label:focus-within > button { opacity: 1; }
@media (hover: none) { .pr-insight-offer label > button { opacity: 1; } }
.pr-insight-side .pr-insight-offer p { color: inherit; opacity: 0.8; }
.pr-insight-side .pr-insight-offer label > span { width: 44px; flex: none; }
.pr-insight-side .pr-insight-filter input[data-end], .pr-insight-side input[type="search"] {
  flex: 1; min-width: 0; width: 100%; box-sizing: border-box; font: inherit; color: inherit; background: transparent; padding: 4px 7px;
  border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 6px;
}
.pr-insight-side input[type="search"] { margin-bottom: 6px; }
/* The list opens in the browser's own colors, whatever the page's. */
.pr-insight-filter select {
  font: inherit; color: inherit; background: transparent; padding: 4px 6px; border: 1px solid rgba(110, 118, 129, 0.45); border-radius: 6px;
}
.pr-insight-filter select option { color: #111827; background: #ffffff; }
.pr-insight-side .pr-insight-filter select { display: block; width: 100%; box-sizing: border-box; margin: 2px 0 6px; }
.pr-insight-side :focus-visible, .pr-insight-filters-open:focus-visible { outline: 2px solid #2f81f7; outline-offset: -2px; }
.pr-insight-side.pr-sheet {
  position: fixed; inset: 0 auto 0 0; z-index: 60; width: min(320px, 88%); max-height: none; border-radius: 0; border-width: 0 1px 0 0;
  background: var(--pr-insight-ground, #0f1524); transform: translateX(-102%); visibility: hidden;
}
.pr-insight-side.pr-sheet.pr-moved { transition: transform 0.2s, visibility 0.2s; }
.pr-insight-side.pr-sheet.pr-moved.pr-shown { transition: transform 0.2s; }
.pr-insight-side.pr-sheet.pr-shown { transform: none; visibility: visible; box-shadow: 0 0 0 100vmax rgba(0, 0, 0, 0.5); }
/* A range's track, with a knob for each end: two sliders in one place, of which only the knobs take the pointer. */
.pr-insight-track { position: relative; flex: none; width: 150px; height: 22px; }
.pr-insight-side .pr-insight-track { width: auto; margin: 4px 0; }
.pr-insight-track::before, .pr-insight-track > i {
  content: ""; position: absolute; top: 9px; left: 8px; right: 8px; height: 4px; border-radius: 2px; background: rgba(127, 137, 155, 0.45);
}
.pr-insight-track > i {
  left: calc(8px + (100% - 16px) * var(--pr-from, 0)); right: calc(8px + (100% - 16px) * (1 - var(--pr-to, 1))); background: #2f81f7;
}
.pr-insight-track input {
  -webkit-appearance: none; appearance: none; position: absolute; inset: 0; z-index: 2; width: 100%; height: 100%; margin: 0;
  background: transparent; pointer-events: none;
}
.pr-insight-track input::-webkit-slider-runnable-track { background: transparent; }
.pr-insight-track input::-moz-range-track { background: transparent; }
.pr-insight-track input::-webkit-slider-thumb {
  -webkit-appearance: none; width: 16px; height: 16px; border-radius: 50%; border: 2px solid #2f81f7; background: #ffffff; box-sizing: border-box;
  pointer-events: auto; cursor: grab;
}
.pr-insight-track input::-moz-range-thumb {
  width: 16px; height: 16px; border-radius: 50%; border: 2px solid #2f81f7; background: #ffffff; box-sizing: border-box; pointer-events: auto; cursor: grab;
}
/* How many rows a range has along its track: gray, and blue between the knobs. */
.pr-insight-bars { position: relative; height: 36px; margin: 4px 8px 0; }
.pr-insight-side .pr-insight-bars svg { position: absolute; inset: 0; width: 100%; height: 100%; fill: rgba(127, 137, 155, 0.5); stroke: none; }
.pr-insight-side .pr-insight-bars svg + svg { fill: #2f81f7; clip-path: inset(0 calc(100% * (1 - var(--pr-to, 1))) 0 calc(100% * var(--pr-from, 0))); }
.pr-insight-side .pr-insight-bars + .pr-insight-track { margin-top: -7px; }
.pr-insight-track input:active::-webkit-slider-thumb { cursor: grabbing; }
.pr-insight-track input:focus-visible { outline: none; }
.pr-insight-track input:focus-visible::-webkit-slider-thumb { box-shadow: 0 0 0 3px rgba(47, 129, 247, 0.55); }
.pr-insight-track input:focus-visible::-moz-range-thumb { box-shadow: 0 0 0 3px rgba(47, 129, 247, 0.55); }
@media (prefers-reduced-motion: reduce) { .pr-insight-side.pr-sheet.pr-moved, .pr-insight-side.pr-sheet.pr-moved.pr-shown { transition: none; } }
"###;

pub(super) const FILTERS_JS: &str = r###"
// ── the insight's own filters (spec 124 R16) ──────────────────────────────────
// Shared by a published insight's page and by the Studio's Preview. The part writes the filters as controls; this turns
// their events into `slice` and `clear`. A list's values are asked of the Backend when it is opened, as a visual's data
// is: the part names the filter, never a query's text. So are the lowest and the highest number of a range, once it shows.
// The page asks nothing while a knob is dragged: it does once, when the knob is let go. An end being typed is asked when
// the keys have rested, or on Enter, or when the reader leaves it.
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
  let held = false; // a knob is under the pointer
  let setting = null; // the box whose ends are about to be asked with
  let timer = 0;
  let key = ''; // the last key pressed in a control; '' once the pointer is used
  let recount = new Set(); // the lists whose rows another filter changed
  const turns = new Map(); // how many times each filter's offer was asked
  let late = false; // the controls are to be written again once the reader lets go
  const panel = () => !side.hidden;
  const sheet = () => side.classList.contains('pr-sheet');
  const seen = () => !panel() || (sheet() ? side.classList.contains('pr-shown') : !keep.folded);

  function find(box) {
    const text = box.value.trim().toLocaleLowerCase();
    let any = false;
    for (const label of box.parentElement.querySelectorAll('label')) {
      label.hidden = !!text && !label.querySelector('input').value.toLocaleLowerCase().includes(text);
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

  const endOf = (box, end) => box.querySelector(`[data-end="${end}"]`);

  // Asks with the ends of `box`, `ms` after the last change.
  function soon(box, ms) {
    if (setting && setting !== box) apply();
    setting = box;
    clearTimeout(timer);
    if (ms) timer = setTimeout(apply, ms);
    else apply();
  }
  function apply() {
    clearTimeout(timer);
    const box = setting;
    setting = null;
    if (box?.isConnected && o.may()) o.gesture('slice', { field: box.dataset.field, from: endOf(box, 'from').value, to: endOf(box, 'to').value });
    if (late) render();
  }

  // The part of the track between the knobs, and which knob is on top where they meet.
  function fill(track) {
    const [from, to] = track.querySelectorAll('[data-knob]');
    const at = (k) => (k.value - k.min) / (k.max - k.min || 1);
    for (const e of [track, track.previousElementSibling]) { // and the bars over it
      e?.style.setProperty('--pr-from', at(from));
      e?.style.setProperty('--pr-to', at(to));
    }
    from.style.zIndex = at(from) > 0.5 ? 3 : 1;
  }

  // A knob moves: its box says where it is, empty at the end of the track, which keeps everything beyond it.
  function moved(knob) {
    const [from, to] = knob.parentElement.querySelectorAll('[data-knob]');
    if (Number(from.value) > Number(to.value)) knob.value = (knob === from ? to : from).value;
    const open = knob === from ? knob.min : knob.max;
    endOf(knob.closest('[data-filter]'), knob.dataset.knob).value = Number(knob.value) === Number(open) ? '' : knob.value;
    fill(knob.parentElement);
  }

  // What is open stays open, and the control that had the keyboard has it again.
  function render() {
    late = held || !!setting;
    if (late) return;
    const active = document.activeElement;
    const kept = bar.contains(active) || side.contains(active) ? active.dataset.at || '' : '';
    const caret = kept && active.matches('[data-find]') ? [active.selectionStart, active.selectionEnd] : null;
    const shown = o.call('filters', { page: o.page(), words: o.words, now: prClock() });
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
    for (const t of bar.querySelectorAll('.pr-insight-track')) fill(t);
    for (const n of bar.querySelectorAll('[data-n]')) n.textContent = Number(n.textContent).toLocaleString();
    const again = kept && bar.querySelector(`[data-at="${CSS.escape(kept)}"]`);
    if (again) again.focus({ preventScroll: true });
    if (again && caret) again.setSelectionRange(...caret);
    recount = new Set(shown.again);
    askOpen();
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
    for (const b of bar.querySelectorAll('[data-kind="values"], [data-kind="range"]')) {
      const d = b.querySelector('details');
      if (d && !d.open) continue;
      if (keep.asked.has(b.dataset.filter)) {
        if (recount.delete(b.dataset.filter)) ask(b.dataset.filter, true);
      } else if (!d || panel()) ask(b.dataset.filter);
    }
  }

  // Asks what a list or a range offers; with `counts`, only the rows of each value, which another filter changed. An
  // answer that comes after a newer question of the same filter is not the reader's any more.
  async function ask(filter, counts = false) {
    const frames = o.call('offer', { filter, version: o.version(), counts });
    const sent = frames.map((f) => o.send(f));
    if (!sent.length || sent.some((s) => s === null)) return;
    if (!counts) keep.asked.add(filter);
    const turn = (turns.get(filter) || 0) + 1;
    turns.set(filter, turn);
    const answers = await Promise.all(sent.map((s) => s.catch((e) => ({ status: '90', truncated: false, message: String((e && e.message) || e), columns: [], rows: [] }))));
    if (!bar.isConnected || turns.get(filter) !== turn) return;
    o.call('offered', { filter, answers, counts });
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

  // What was being set is not asked: the reader cleared it.
  function forget() {
    clearTimeout(timer);
    setting = null;
  }

  function clicked(e) {
    const b = e.target.closest('button');
    const box = e.target.closest('[data-filter]');
    if (b && b.dataset.clear) {
      forget();
      return o.may() && o.gesture('clear', { what: b.dataset.clear });
    }
    if (b && b.dataset.only !== undefined) {
      e.preventDefault(); // the label it is in would tick the value too
      return o.may() && o.gesture('slice', { field: box.dataset.field, values: [b.dataset.only] });
    }
    const d = box && e.target.closest('summary')?.parentElement;
    if (!d) return;
    const filter = box.dataset.filter;
    // The click opens or closes it once this returns.
    if (d.open) return keep.open.delete(filter);
    if (!panel()) for (const other of bar.querySelectorAll('details[open]')) close(other);
    keep.open.add(filter);
    if (box.dataset.kind === 'values' || (box.dataset.kind === 'range' && !keep.asked.has(filter))) ask(filter);
    else if (recount.delete(filter)) ask(filter, true);
  }

  bar.addEventListener('click', clicked);
  bar.addEventListener('change', (e) => {
    const box = e.target.closest('[data-filter]');
    if (!box || e.target.matches('[data-find]') || !o.may()) return;
    const field = box.dataset.field;
    if (box.dataset.kind === 'values') return o.gesture('slice', { field, values: [...box.querySelectorAll('input:checked')].map((i) => i.value) });
    held = false;
    if (e.target.matches('[data-during]')) {
      const days = e.target.selectedOptions[0].dataset;
      if (days.from === undefined) return; // the days already there
      for (const end of ['from', 'to']) endOf(box, end).value = days[end];
    }
    const done = !key || key === 'Enter' || key === 'Tab';
    soon(box, done ? 0 : e.target.matches('[data-knob]') ? 400 : 700);
  });
  bar.addEventListener('keydown', (e) => {
    key = e.key;
    if (key === 'Enter' && setting) apply();
  });
  bar.addEventListener('focusout', (e) => {
    if (setting && setting === e.target.closest('[data-filter]') && !setting.contains(e.relatedTarget)) soon(setting, 150);
  });
  bar.addEventListener('pointerdown', (e) => {
    key = '';
    if (!e.target.matches('[data-knob]')) return;
    held = true;
    const release = () => setTimeout(() => { // the slider's own `change` comes first
      removeEventListener('pointerup', release);
      removeEventListener('pointercancel', release);
      held = false;
      if (late) render();
    });
    addEventListener('pointerup', release);
    addEventListener('pointercancel', release);
  });
  bar.addEventListener('input', (e) => {
    if (e.target.matches('[data-knob]')) return moved(e.target);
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
      forget();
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
