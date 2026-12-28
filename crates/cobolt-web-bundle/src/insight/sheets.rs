// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! An insight's sheets in the browser (spec 117 §12): a paper report page's (T78), and a dashboard page's as it prints. The
//! script the published page and the Studio's canvas share. It is written here because this crate keeps no JavaScript files.

pub(super) const SHEETS_JS: &str = r###"
// ── a page's sheets, and printing them (spec 117 §12) ─────────────────────────
// The part lays the sheets out and draws each one; this shows them and prints them at their true size.

let prShown = null; // the sheets on the page: { body, width, height, count, sheet }

// Shows the page `o.page` in `body`. `o`: `part` (the insight part), `version`, `ask(frame)`, which answers a promise of
// the RETURNING group's text, `live()`, false once the reader asked something newer, and `words`.
async function prSheets(body, o) {
  const step = (returning) => JSON.parse(o.part.paper(JSON.stringify({
    page: o.page, version: o.version, returning, language: prLanguage(), printed: prClock(),
  })));
  let said = step();
  while (said.frame) {
    const returning = await o.ask(said.frame);
    if (!o.live()) return;
    said = step(returning);
  }
  prShowSheets(body, said, o);
}

// How numbers and dates are written: as the application writes them, when a desktop form says (the PDF it makes is written
// so), else as the reader's browser does.
const prLanguage = () => globalThis.prInsightHost?.language || navigator.language;

// The reader's clock, as a sheet's date and a narrative's parameters read it: 2026-12-25T07:30:00.
const prClock = () => { const d = new Date(); return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 19); };

// A dashboard page as it prints, from the answers its visuals have: how many sheets, and their size. `o`: `part`, `page`,
// and `answers` and `messages`, each a Map by visual.
function prBoard(o) {
  return JSON.parse(o.part.board(JSON.stringify({
    page: o.page, answers: Object.fromEntries(o.answers), messages: Object.fromEntries(o.messages),
    printed: prClock(), now: prClock(), language: prLanguage(),
  })));
}

// Shows the sheets the part laid out last, as `said`.
function prShowSheets(body, said, o) {
  const w = o.words;
  const bar = document.createElement('div');
  bar.className = 'pr-insight-paperbar';
  const count = document.createElement('span');
  count.textContent = (said.sheets === 1 ? w.sheet : w.sheets).replace('{}', said.sheets.toLocaleString(prLanguage()));
  const print = document.createElement('button');
  print.type = 'button';
  print.textContent = w.print;
  // A web view inside an application has no print dialog: its host makes the PDF and opens it.
  const own = globalThis.prInsightHost;
  print.addEventListener('click', () => (own ? own.print() : window.print()));
  bar.append(count);
  if (!own || typeof own.print === 'function') bar.append(print);
  if (said.credits.length > 0) {
    const credits = document.createElement('small');
    credits.textContent = said.credits.join(' · ');
    bar.append(credits);
  }
  const all = [bar];
  if (w.problems && said.problems.length > 0) {
    const box = document.createElement('details');
    const head = document.createElement('summary');
    head.textContent = w.problems.replace('{}', said.problems.length);
    const list = document.createElement('ul');
    for (const p of said.problems.slice(0, 200)) {
      const li = document.createElement('li');
      li.textContent = p.row == null ? p.message : `${w.row.replace('{}', p.row)}: ${p.message}`;
      list.append(li);
    }
    box.append(head, list);
    all.push(box);
  }
  prShown = { body, width: said.width, height: said.height, count: said.sheets, sheet: (at) => o.part.sheet(at) };
  // A sheet is drawn when it comes near the window: a long report opens as fast as a short one.
  const near = new IntersectionObserver((seen) => {
    for (const s of seen) {
      if (!s.isIntersecting) continue;
      near.unobserve(s.target);
      if (s.target.isConnected) s.target.innerHTML = o.part.sheet(Number(s.target.dataset.sheet)); // every text in it is escaped
    }
  }, { rootMargin: '1200px' });
  for (let at = 0; at < said.sheets; at++) {
    const el = document.createElement('div');
    el.className = 'pr-insight-sheet';
    el.dataset.sheet = at;
    el.style.maxWidth = `${said.width}px`;
    el.style.aspectRatio = `${said.width} / ${said.height}`;
    all.push(el);
  }
  body.classList.remove('pr-insight-busy');
  body.replaceChildren(...all);
  for (const el of body.querySelectorAll('.pr-insight-sheet')) near.observe(el);
}

// What a dashboard page on the screen prints as: a function that answers what prBoard is given, or null for a page that
// prints as it is.
let prDashboard = () => null;
const prPrintsAs = (what) => { prDashboard = what; };

function prToPrint() {
  if (prShown && prShown.body.isConnected) return prShown;
  const o = prDashboard();
  if (!o) return null;
  const said = prBoard(o);
  return { width: said.width, height: said.height, count: said.sheets, sheet: (at) => o.part.sheet(at) };
}

// Printing, from the button or the browser's own command: only the sheets, one to a printed page, at their true size.
let prPrinting = null;
addEventListener('beforeprint', () => {
  const shown = prPrinting ? null : prToPrint();
  if (!shown) return;
  const { width, height, count, sheet } = shown;
  const box = document.createElement('div');
  box.className = 'pr-insight-print';
  let html = '';
  for (let at = 0; at < count; at++) html += `<div>${sheet(at)}</div>`;
  box.innerHTML = html;
  const css = new CSSStyleSheet();
  css.replaceSync(`@page { size: ${width / 96}in ${height / 96}in; margin: 0; }
    @media print { .pr-insight-print > div { width: ${width}px; height: ${height}px; } }`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, css];
  document.documentElement.classList.add('pr-insight-printing');
  document.body.append(box);
  prPrinting = { box, css };
});
addEventListener('afterprint', () => {
  if (!prPrinting) return;
  prPrinting.box.remove();
  document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== prPrinting.css);
  document.documentElement.classList.remove('pr-insight-printing');
  prPrinting = null;
});
"###;
