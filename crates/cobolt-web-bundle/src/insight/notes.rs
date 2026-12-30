// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The notes of an insight's page (spec 117 M10): the button that opens them, the panel beside the page and the mark on
//! each card. The page is told whether to show them (`InsightAllowNotes`), the version whether it takes any, and the
//! Backend decides who may write; every text a person wrote is set as text, never as markup.

/// Written after the page's gestures, before its start.
pub const NOTES_JS: &str = r###"
// ── notes (M10) ───────────────────────────────────────────────────────────────

const notesButton = root.querySelector('.pr-insight-notes-open');
const notesPanel = root.querySelector('.pr-insight-notes');
const notes = {
  on: false, // they are shown: the version takes them, the application allows it and a Backend keeps them
  takes: false, // the version takes notes
  all: [], cut: false, resolved: false, message: '',
  about: '', // what the next note is on, as JSON: {page?, visual?, point?}
  answering: 0, deleting: 0,
  pages: [], // the insight's pages, as the part summed them up
  clicked: null, // the last value clicked on the page: {page, visual, field, value}
};

const made = (tag, name, text) => {
  const el = document.createElement(tag);
  if (name) el.className = name;
  if (text !== undefined) el.textContent = text;
  return el;
};
const pressed = (name, text, act) => {
  const b = made('button', name, text);
  b.type = 'button';
  b.addEventListener('click', act);
  return b;
};
const mayWrite = () => state.view.mode === 'interactive';

// The page's own start, and each change of the view, say whether the notes are shown.
function notesShown() {
  const on = !!(state.started && notes.takes && state.view.notes && state.view.mode !== 'kiosk' && host && typeof host.call === 'function');
  if (on === notes.on) return on ? notesDrawn() : undefined;
  notes.on = on;
  notesButton.hidden = !on;
  if (on) return void askNotes({ do: 'list' });
  notesPanel.hidden = true;
  notes.all = [];
  marks();
}

async function askNotes(ask) {
  try {
    const frame = call('notes', { version: state.version, ask });
    const answer = JSON.parse(part.answer(await host.call(frame)));
    if (answer.status === '90') throw new Error(answer.message || 'The notes could not be read.');
    notes.all = answer.rows.map((r) => Object.fromEntries(answer.columns.map((c, i) => [c, r[i] ?? ''])));
    notes.cut = answer.truncated || answer.status === '10';
    notes.message = '';
    return true;
  } catch (e) {
    notes.message = String((e && e.message) || e);
    return false;
  } finally {
    notesDrawn();
  }
}

const roots = () => notes.all.filter((n) => !n.reply_to);
const open = (n) => !n.resolved_by && !n.deleted;

function notesDrawn() {
  if (!notes.on) return;
  const count = roots().filter(open).length;
  notesButton.textContent = count ? `Notes (${count})` : 'Notes';
  notesButton.classList.toggle('pr-insight-named', notes.all.some((n) => n.me && !n.mine && open(roots().find((r) => r.id === (n.reply_to || n.id)) || n)));
  notesButton.setAttribute('aria-expanded', String(!notesPanel.hidden));
  marks();
  if (!notesPanel.hidden) panel();
}

// Each card says how many open notes are on it, and opens them; a card without any offers one under the pointer.
function marks() {
  for (const old of pages.querySelectorAll('.pr-insight-mark')) old.remove();
  if (!notes.on) return;
  for (const card of pages.querySelectorAll('.pr-insight-card[data-visual]')) {
    const visual = card.dataset.visual;
    const n = roots().filter((x) => open(x) && x.page === state.page && x.visual === visual).length;
    if (!n && !mayWrite()) continue;
    const title = card.querySelector('.pr-insight-title')?.textContent || visual;
    const mark = pressed('pr-insight-mark', n ? `✎ ${n}` : '✎', () => openNotes({ page: state.page, visual }));
    mark.classList.toggle('pr-insight-some', n > 0);
    mark.setAttribute('aria-label', n ? `${title}: ${n} ${n === 1 ? 'note' : 'notes'}` : `${title}: write a note`);
    mark.title = mark.getAttribute('aria-label');
    card.append(mark);
  }
}

function openNotes(about) {
  if (explaining) closeExplain();
  notes.about = about ? JSON.stringify(about) : '';
  notes.answering = notes.deleting = 0;
  notesPanel.hidden = false;
  notesDrawn();
  (notesPanel.querySelector('textarea') || notesPanel.querySelector('button'))?.focus();
  askNotes({ do: 'list' });
}

function closeNotes() {
  notesPanel.hidden = true;
  notesDrawn();
  notesButton.focus();
}

notesButton.addEventListener('click', () => {
  kioskWait();
  if (notesPanel.hidden) openNotes(null);
  else closeNotes();
});
notesPanel.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  if (notes.answering) {
    notes.answering = 0;
    panel();
  } else closeNotes();
});

// The visuals of the page shown, by what a reader calls them.
const cards = () => [...pages.querySelectorAll('.pr-insight-card[data-visual]')].map((c) => ({ id: c.dataset.visual, title: c.querySelector('.pr-insight-title')?.textContent || c.dataset.visual }));
const pageName = (id) => notes.pages.find((p) => p.id === id)?.name;

// What the next note can be on: a value clicked, a visual, the page, the insight.
function subjects() {
  const out = [{ about: {}, text: 'The whole insight' }];
  if (pageName(state.page)) out.push({ about: { page: state.page }, text: `This page: ${pageName(state.page)}` });
  for (const c of cards()) out.push({ about: { page: state.page, visual: c.id }, text: c.title });
  const k = notes.clicked;
  if (k && k.page === state.page) {
    const title = cards().find((c) => c.id === k.visual)?.title || k.visual;
    out.push({ about: { page: k.page, visual: k.visual, point: { field: k.field, value: k.value } }, text: `${title}: ${k.value}` });
  }
  return out;
}

// `again` finds the box to put the text back in, when it could not be sent.
function writing(label, done, send, again) {
  const box = made('div', 'pr-insight-writing');
  const area = made('textarea');
  area.rows = 3;
  area.maxLength = 2000;
  area.placeholder = '@name mentions a person';
  area.setAttribute('aria-label', label);
  const put = pressed('pr-insight-put', send, async () => {
    if (!area.value.trim()) return area.focus();
    put.disabled = true;
    const text = area.value;
    if (await askNotes(done(text))) return;
    const box = again();
    if (box) box.value = text;
  });
  area.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) put.click();
  });
  box.append(area, put);
  return box;
}

function said(n) {
  const p = made('p', 'pr-insight-said');
  if (n.deleted) {
    p.textContent = 'This note was deleted.';
    p.classList.add('pr-insight-quiet');
    return p;
  }
  // A mention stands out; everything is text.
  for (const piece of n.text.split(/((?<![\w@.+-])@[\p{L}\p{N}._@+-]+)/u)) {
    if (piece.startsWith('@')) p.append(made('b', '', piece));
    else if (piece) p.append(piece);
  }
  return p;
}

function when(at) {
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? at : d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

function one(n) {
  const el = made('div', 'pr-insight-said-by');
  el.dataset.note = n.id;
  el.classList.toggle('pr-insight-named', !!n.me);
  if (!n.deleted) {
    const by = made('div', 'pr-insight-by');
    by.append(made('b', '', n.by), ` · ${when(n.at)}`);
    if (n.version !== state.version) by.append(n.version === 'draft' ? ' · on the draft' : ` · on version ${n.version}`);
    el.append(by);
  }
  el.append(said(n));
  if (n.mine && mayWrite()) {
    const sure = notes.deleting === n.id;
    el.append(pressed('pr-insight-do', sure ? 'Delete this note?' : 'Delete', () => {
      notes.deleting = sure ? 0 : n.id;
      if (sure) askNotes({ do: 'delete', id: Number(n.id) });
      else panel();
      notesPanel.querySelector(`[data-note="${CSS.escape(String(n.id))}"] .pr-insight-do`)?.focus();
    }));
  }
  return el;
}

function thread(n) {
  const el = made('section', 'pr-insight-thread');
  const name = n.page && pageName(n.page);
  const parts = [name || (n.page ? 'A page this version does not have' : 'The whole insight')];
  if (n.visual) parts.push((n.page === state.page && cards().find((c) => c.id === n.visual)?.title) || n.visual);
  if (n.value) parts.push(n.value);
  const where = name
    ? pressed('pr-insight-where', parts.join(' · '), async () => {
      if (n.page !== state.page) await show(n.page);
      cardOf(n.visual)?.scrollIntoView({ block: 'center', behavior: prReduced.matches ? 'auto' : 'smooth' });
    })
    : made('span', 'pr-insight-where', parts.join(' · '));
  el.append(where, one(n));
  for (const r of notes.all.filter((x) => x.reply_to === n.id).reverse()) el.append(one(r));
  if (n.resolved_by) el.append(made('p', 'pr-insight-quiet', `Resolved by ${n.resolved_by} · ${when(n.resolved_at)}`));
  if (!mayWrite()) return el;
  if (notes.answering === n.id) {
    el.append(writing('Answer', (text) => {
      notes.answering = 0; // sent: opened again if it fails
      return { do: 'add', reply_to: Number(n.id), text };
    }, 'Answer', () => {
      notes.answering = n.id;
      panel();
      return notesPanel.querySelector('.pr-insight-thread textarea');
    }));
    return el;
  }
  const row = made('div', 'pr-insight-dos');
  row.append(pressed('pr-insight-do', 'Answer', () => {
    notes.answering = n.id;
    panel();
    notesPanel.querySelector('.pr-insight-thread textarea')?.focus();
  }));
  if (!n.deleted) row.append(pressed('pr-insight-do', n.resolved_by ? 'Open again' : 'Resolve', () => askNotes({ do: n.resolved_by ? 'reopen' : 'resolve', id: Number(n.id) })));
  el.append(row);
  return el;
}

function panel() {
  // What is being written stays through a new drawing, and so does the place in the list.
  const kept = notesPanel.querySelector('.pr-insight-new textarea')?.value || '';
  const typing = notesPanel.querySelector('.pr-insight-new textarea') === document.activeElement;
  const down = notesPanel.querySelector('.pr-insight-threads')?.scrollTop || 0;
  const head = made('header', '');
  const close = pressed('pr-insight-close', '×', closeNotes);
  close.setAttribute('aria-label', 'Close the notes');
  head.append(made('h2', '', 'Notes'), close);
  const out = [head];
  if (notes.message) {
    const p = made('p', 'pr-insight-problem', notes.message);
    p.setAttribute('role', 'alert');
    out.push(p);
  }
  if (mayWrite()) {
    const box = made('div', 'pr-insight-new');
    const list = made('select');
    list.setAttribute('aria-label', 'What the note is about');
    const all = subjects();
    const wanted = notes.about || JSON.stringify(all[Math.min(1, all.length - 1)].about);
    for (const s of all) {
      const o = made('option', '', s.text);
      o.value = JSON.stringify(s.about);
      o.selected = o.value === wanted;
      list.append(o);
    }
    list.addEventListener('change', () => { notes.about = list.value; });
    box.append(list, writing('Your note', (text) => {
      const ask = { do: 'add', ...JSON.parse(list.value), text };
      box.querySelector('textarea').value = ''; // sent: put back if it fails
      return ask;
    }, 'Add the note', () => notesPanel.querySelector('.pr-insight-new textarea')), made('p', 'pr-insight-quiet', 'Everyone who can open this insight can read its notes.'));
    out.push(box);
  }
  const done = roots().filter((n) => n.resolved_by).length;
  if (done) {
    const l = made('label', 'pr-insight-quiet');
    const c = made('input');
    c.type = 'checkbox';
    c.checked = notes.resolved;
    c.addEventListener('change', () => {
      notes.resolved = c.checked;
      panel();
    });
    l.append(c, ` Show resolved (${done})`);
    out.push(l);
  }
  const threads = made('div', 'pr-insight-threads');
  const shown = roots().filter((n) => notes.resolved || !n.resolved_by);
  for (const n of shown) threads.append(thread(n));
  if (!shown.length) threads.append(made('p', 'pr-insight-quiet', done ? 'No open notes.' : 'No notes yet.'));
  if (notes.cut) threads.append(made('p', 'pr-insight-quiet', 'Older notes are not shown.'));
  out.push(threads);
  notesPanel.replaceChildren(...out);
  threads.scrollTop = down;
  const area = notesPanel.querySelector('.pr-insight-new textarea');
  if (area && kept) area.value = kept;
  if (area && typing) area.focus();
}
"###;

/// The styles of the same.
pub const NOTES_CSS: &str = r###"
/* Notes (M10): a panel beside the page, and a mark on each card. */
.pr-insight-head { display: flex; gap: 8px; align-items: flex-start; }
.pr-insight-head .pr-insight-tabs { flex: 1; }
.pr-insight-notes-open {
  font: inherit; margin: 0 0 8px auto; padding: 4px 12px; border-radius: 6px; border: 1px solid rgba(110, 118, 129, 0.45);
  background: transparent; color: inherit; cursor: pointer; white-space: nowrap;
}
.pr-insight-notes-open[hidden], .pr-insight-notes[hidden] { display: none; }
.pr-insight-notes-open.pr-insight-named { border-color: currentColor; font-weight: 600; }
.pr-insight-mark {
  position: absolute; top: 6px; right: 8px; z-index: 3; font: inherit; font-size: 12px; min-width: 26px; height: 24px; padding: 0 6px;
  border: 0; border-radius: 999px; background: var(--pr-iv-card); color: var(--pr-iv-ink); cursor: pointer; opacity: 0; transition: opacity 0.15s 0.25s;
}
.pr-insight-mark.pr-insight-some, .pr-insight-card:hover .pr-insight-mark, .pr-insight-mark:focus-visible { opacity: 1; transition-delay: 0s; }
@media (hover: none) { .pr-insight-mark { opacity: 0.6; } }
.pr-insight-notes {
  position: fixed; inset: 0 0 0 auto; z-index: 150; width: min(380px, 100vw); box-sizing: border-box; padding: 12px 14px;
  display: flex; flex-direction: column; gap: 10px; background: #1f2328; color: #f6f8fa; color-scheme: dark; font-size: 13px;
  box-shadow: -8px 0 28px rgba(0, 0, 0, 0.35);
}
.pr-insight-notes header { display: flex; align-items: center; justify-content: space-between; }
.pr-insight-notes h2 { font-size: 15px; margin: 0; }
.pr-insight-notes p { margin: 0; }
.pr-insight-notes button { font: inherit; color: inherit; cursor: pointer; background: transparent; border: 0; padding: 2px 0; }
.pr-insight-notes button:focus-visible, .pr-insight-mark:focus-visible, .pr-insight-notes-open:focus-visible { outline: 2px solid currentColor; outline-offset: 1px; }
.pr-insight-notes .pr-insight-close { font-size: 18px; width: 28px; height: 28px; }
.pr-insight-new, .pr-insight-writing { display: flex; flex-direction: column; gap: 6px; }
.pr-insight-notes select, .pr-insight-notes textarea {
  font: inherit; color: inherit; width: 100%; box-sizing: border-box; background: #0d1117; border: 1px solid #57606a; border-radius: 6px; padding: 6px 8px;
}
.pr-insight-notes select option { background: #0d1117; color: #f6f8fa; }
.pr-insight-notes textarea { resize: vertical; }
.pr-insight-notes .pr-insight-put { align-self: flex-end; border: 1px solid currentColor; border-radius: 6px; padding: 4px 12px; }
.pr-insight-notes .pr-insight-put:disabled { opacity: 0.5; }
.pr-insight-quiet { color: #b1bac4; font-size: 12px; }
.pr-insight-problem { padding: 6px 8px; border-radius: 6px; background: #fff8c5; color: #1f2328; }
.pr-insight-threads { flex: 1; min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 12px; }
.pr-insight-thread { border-top: 1px solid #424a53; padding-top: 8px; display: flex; flex-direction: column; gap: 6px; }
.pr-insight-where { font-size: 12px; color: #9ecbff; text-align: left; }
.pr-insight-notes button.pr-insight-where { color: #9ecbff; }
.pr-insight-said-by ~ .pr-insight-said-by { margin-left: 14px; }
.pr-insight-said-by.pr-insight-named { border-left: 3px solid #d4a72c; padding-left: 8px; }
.pr-insight-by { font-size: 12px; color: #b1bac4; }
.pr-insight-said { white-space: pre-wrap; overflow-wrap: anywhere; }
.pr-insight-dos { display: flex; gap: 14px; }
.pr-insight-notes .pr-insight-do { font-size: 12px; text-decoration: underline; }
@media (prefers-reduced-motion: reduce) { .pr-insight-mark { transition: none; } }
"###;
