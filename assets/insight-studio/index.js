// SPDX-License-Identifier: Apache-2.0
// Visual Insight Studio (spec 117 T32–T36, T45): load the Studio, ask the IDE for the session, the insight and its
// catalog, and draw the shell (the title bar, the left rail, the stage and the inspector), the Data, Visuals,
// Format and Query panes and the canvas. Every URL is relative
// to the page, which the IDE serves on loopback; writes go to the draft API (T33) as JSON from this page only.
//
// The canvas is the player's own insight part (T21–T24), served under part/: it lays the page out, builds
// each visual's call and draws the answer, exactly as a published insight does. Its calls go through the
// Studio's server (api/call) to the IDE's development backend.
import init, { shell, lang, data_pane, query_tab, diagnose, query_patch, visuals_pane, drop_visual, canvas_doc, format_pane, format_change } from './studio.js';

const ready = init();
const state = {
  lang: 'en', id: '', opened: null, catalog: null, query: '', text: null, undo: 0, redo: 0,
  page: '', ff: 'desktop', canvas: null, drawing: 0, selected: '', left: 'visuals', right: 'format', preview: false, unanswered: false,
};
const app = () => document.getElementById('app');
let part = null; // the insight part's module, once loaded

function errorText(text) {
  try { return JSON.parse(text).error || text; } catch (e) { return text; }
}

async function call(path, body) {
  const options = body === undefined
    ? { cache: 'no-store' }
    : { method: 'POST', cache: 'no-store', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
  const res = await fetch(path, options);
  const text = await res.text();
  if (!res.ok) throw new Error(errorText(text));
  return JSON.parse(text);
}

function request(extra) {
  return JSON.stringify(Object.assign({ lang: state.lang, opened: state.opened, catalog: state.catalog }, extra || {}));
}

function status(text, bad) {
  const s = app().querySelector('.status');
  if (s) { s.textContent = text || ''; s.classList.toggle('bad', !!bad); }
}

// ── the canvas ────────────────────────────────────────────────────────────────

const partCall = (fn, arg) => JSON.parse(part[fn](JSON.stringify(arg)));

function cardOf(root, visual) {
  return root.querySelector(`.pr-insight-card[data-visual="${CSS.escape(visual)}"]`);
}

function setColors(el, c) {
  if (!c) return;
  el.style.setProperty('--pr-iv-card', c.card);
  el.style.setProperty('--pr-iv-ink', c.ink);
  el.style.setProperty('--pr-iv-muted', c.muted);
  el.style.setProperty('--pr-iv-rule', c.rule);
}

function message(root, visual, text) {
  const body = cardOf(root, visual)?.querySelector('.pr-insight-body');
  if (!body) return;
  body.classList.remove('pr-insight-busy');
  const p = document.createElement('p');
  p.className = 'pr-insight-message';
  p.textContent = text;
  body.replaceChildren(p);
}

function drawCard(root, visual, answer) {
  const card = cardOf(root, visual);
  if (!card) return;
  const body = card.querySelector('.pr-insight-body');
  const r = body.getBoundingClientRect();
  try {
    const out = partCall('draw', {
      page: state.page, visual, answer, t: 1,
      width: Math.max(40, Math.floor(r.width - 16)), height: Math.max(40, Math.floor(r.height - 14)),
    });
    body.innerHTML = out.markup; // the part's markup: every text in it is escaped
    body.classList.remove('pr-insight-busy');
    setColors(card, out.colors);
  } catch (e) {
    message(root, visual, String((e && e.message) || e));
  }
}

async function ask(root, generation, r) {
  if (state.canvas.broken[r.visual]) return message(root, r.visual, state.canvas.broken[r.visual]);
  if (r.error) return message(root, r.visual, r.error);
  cardOf(root, r.visual)?.querySelector('.pr-insight-body')?.classList.add('pr-insight-busy');
  try {
    const out = await call('api/call', { id: state.id, frame: r.frame });
    if (generation !== state.drawing) return; // the canvas was drawn again meanwhile
    const answer = JSON.parse(part.answer(out.returning));
    if (answer.status === '90') return message(root, r.visual, answer.message || 'The data could not be read.');
    if (answer.status === '20') return message(root, r.visual, answer.message || '—');
    drawCard(root, r.visual, answer);
  } catch (e) {
    // No answer (the Backend is not up, or failed to start): the canvas asks again when the window is back in front.
    if (generation === state.drawing) { state.unanswered = true; message(root, r.visual, String((e && e.message) || e)); }
  }
}

async function drawCanvas() {
  const host = app().querySelector('.canvas');
  if (!host || !state.opened) return;
  const generation = ++state.drawing;
  state.unanswered = false;
  try {
    state.canvas = JSON.parse(canvas_doc(request()));
    if (!part) {
      const mod = await import('./part/insight.js');
      await mod.default({ module_or_path: new URL('part/insight_bg.wasm', location.href) });
      part = mod;
    }
    part.open(state.canvas.doc);
  } catch (e) {
    host.textContent = String((e && e.message) || e);
    return;
  }
  if (generation !== state.drawing) return;
  const pages = state.canvas.pages;
  if (!pages.some((p) => p.id === state.page)) state.page = pages.length ? pages[0].id : '';
  paintPages(pages);
  paintFormFactor(null);
  const root = document.createElement('div');
  root.className = 'pr-insight';
  root.dataset.ff = state.ff;
  const holder = document.createElement('div');
  root.append(holder);
  host.replaceChildren(root);
  if (state.canvas.empty.includes(state.page)) {
    const p = document.createElement('p');
    p.className = 'muted empty-page';
    p.textContent = state.canvas.emptyText;
    holder.append(p);
    return;
  }
  // Laid out for the form factor chosen (§4.2: each has its own layout; one without flows from Desktop, T21).
  const sk = partCall('skeleton', { page: state.page, formFactor: state.ff });
  holder.innerHTML = sk.html; // the part's markup: every text in it is escaped
  const pageEl = holder.firstElementChild;
  pageEl.style.setProperty('--pr-insight-columns', String(sk.columns));
  paintFormFactor(sk.columns);
  if (sk.canvas) pageEl.style.background = sk.canvas;
  for (const c of sk.cards) {
    const card = cardOf(holder, c.visual);
    if (!card) continue;
    card.style.gridColumn = `${c.x + 1} / span ${c.w}`;
    card.style.gridRow = `${c.y + 1} / span ${c.h}`;
    card.tabIndex = 0;
    card.classList.toggle('selected', c.visual === state.selected);
    setColors(card, c.colors);
  }
  await Promise.all(partCall('requests', { page: state.page, version: 'draft' }).map((r) => ask(holder, generation, r)));
}

// The page tabs of the stage's context bar (T45); the + after them is not in this version yet.
function paintPages(pages) {
  const nav = app().querySelector('.ctx .pgs');
  if (!nav) return;
  nav.replaceChildren(...pages.map((p) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'pg' + (p.id === state.page ? ' on' : '');
    b.dataset.page = p.id;
    b.textContent = p.name;
    b.setAttribute('aria-current', p.id === state.page ? 'page' : 'false');
    return b;
  }));
}

// The form factor chosen: the title bar's buttons, the device frame and its caption (`Desktop · 12-column grid`).
function paintFormFactor(columns) {
  for (const b of app().querySelectorAll('.ffs .ff[data-ff]')) {
    b.classList.toggle('on', b.dataset.ff === state.ff);
    b.setAttribute('aria-pressed', String(b.dataset.ff === state.ff));
  }
  const device = app().querySelector('.device');
  if (device) device.dataset.ff = state.ff;
  const cap = app().querySelector('.dev-cap .cap-grid');
  if (cap && state.canvas && state.canvas.gridCaption) {
    cap.textContent = columns ? state.canvas.gridCaption[state.ff].replace('{}', String(columns)) : '';
  }
}

async function addVisual(kind) {
  let dropped;
  try {
    dropped = JSON.parse(drop_visual(request({ page: state.page, kind })));
  } catch (e) {
    status(String(e), true);
    return;
  }
  try {
    const answer = await call('api/patch', { id: state.id, patch: dropped.patch });
    state.selected = dropped.visual; // before the canvas is drawn again, so the new card comes up selected
    changed(answer);
    status(dropped.needs || dropped.added, !!dropped.needs);
  } catch (e) {
    status(e.message, true);
  }
}

// ── the panes ─────────────────────────────────────────────────────────────────

// The Format pane: the selected visual's, or the theme's with nothing selected (T36).
function paintFormat() {
  const pane = app().querySelector('.pane.format');
  if (!pane || !state.opened) return;
  let body = pane.querySelector('.fmt-body');
  if (!body) {
    body = document.createElement('div');
    body.className = 'fmt-body';
    pane.append(body);
  }
  body.innerHTML = format_pane(request({ visual: state.selected }));
}

function select(visual) {
  state.selected = visual;
  for (const c of app().querySelectorAll('.canvas .pr-insight-card')) c.classList.toggle('selected', c.dataset.visual === visual);
  paintFormat();
  if (state.right === 'query') { state.text = null; paint(); }
}

async function formatChange(el) {
  const fmt = el.closest('.fmt');
  const value = el.type === 'checkbox' ? String(el.checked) : (el.dataset.value !== undefined ? el.dataset.value : el.value);
  let changedBy;
  try {
    changedBy = JSON.parse(format_change(request({ visual: fmt?.dataset.visual || '', what: el.dataset.change, value, slot: el.dataset.slot || '' })));
  } catch (e) {
    status(String(e), true);
    paintFormat(); // the picker shows what the draft still holds
    return;
  }
  try {
    changed(await call('api/patch', { id: state.id, patch: changedBy.patch }));
    status(changedBy.message);
  } catch (e) {
    status(e.message, true);
    paintFormat();
  }
}

function paint() {
  const pane = app().querySelector('.pane.data');
  if (pane && state.opened) pane.innerHTML = data_pane(request());
  const vis = app().querySelector('.pane.visuals');
  if (vis && state.opened) vis.innerHTML = visuals_pane(request());
  const drawer = app().querySelector('.drawer');
  if (drawer && state.right === 'query' && state.opened) {
    drawer.innerHTML = query_tab(request({ query: shownQuery(), text: state.text, visual: state.selected }));
    const ta = drawer.querySelector('textarea.sql');
    if (ta && state.text !== null) { ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); }
  }
  paintFormat();
  paintTabs();
  const u = app().querySelector('[data-action="undo"]');
  const r = app().querySelector('[data-action="redo"]');
  if (u) u.disabled = state.undo === 0;
  if (r) r.disabled = state.redo === 0;
}

// The query the Query pane shows: the selected visual's, else the one chosen in Data, else the first.
function shownQuery() {
  if (state.selected && state.opened) {
    for (const p of state.opened.insight.pages || []) {
      const v = (p.visuals || []).find((x) => x.id === state.selected);
      if (v) return v.query;
    }
  }
  return state.query;
}

// The two rails' tabs: which is on, which pane shows.
function paintTabs() {
  for (const [kind, on] of [['ltab', state.left], ['rtab', state.right]]) {
    for (const b of app().querySelectorAll(`[data-${kind}]`)) {
      const me = b.dataset[kind] === on;
      b.classList.toggle('on', me);
      b.setAttribute('aria-selected', String(me));
    }
  }
  for (const p of app().querySelectorAll('.left .pane')) p.hidden = p.dataset.pane !== state.left;
  for (const p of app().querySelectorAll('.right .pane')) p.hidden = p.dataset.pane !== state.right;
  app().classList.toggle('is-preview', state.preview);
  for (const b of app().querySelectorAll('[data-mode]')) {
    const me = (b.dataset.mode === 'preview') === state.preview;
    b.classList.toggle('on', me);
    b.setAttribute('aria-pressed', String(me));
  }
}

function changed(answer) {
  state.opened = answer;
  state.undo = answer.undo || 0;
  state.redo = answer.redo || 0;
  state.text = null;
  paint();
  drawCanvas();
  status((answer.errors || []).join(' · '), (answer.errors || []).length > 0);
}

async function draw() {
  await ready;
  state.id = new URLSearchParams(location.hash.slice(1)).get('insight') || '';
  let session;
  try {
    const res = await fetch('api/session' + (state.id ? '?insight=' + encodeURIComponent(state.id) : ''), { cache: 'no-store' });
    session = await res.text();
    if (!res.ok) { app().textContent = session; return; }
  } catch (e) {
    // The IDE that launched the Studio is gone (A3).
    app().textContent = 'Start Visual Insight Studio from the PowerRustCOBOL IDE.';
    return;
  }
  state.lang = lang(session);
  document.documentElement.lang = state.lang;
  try { app().innerHTML = shell(session); } catch (e) { app().textContent = String(e); return; }
  if (!JSON.parse(session).insight) return;
  try {
    const id = encodeURIComponent(state.id);
    [state.opened, state.catalog] = await Promise.all([call('api/insight?id=' + id), call('api/catalog?id=' + id)]);
    state.undo = state.opened.undo || 0;
    state.redo = state.opened.redo || 0;
    paint();
    drawCanvas();
  } catch (e) {
    status(e.message, true);
  }
}

async function act(path, body) {
  try { changed(await call(path, body)); } catch (e) { status(e.message, true); }
}

document.addEventListener('click', (ev) => {
  const card = ev.target.closest('.canvas .pr-insight-card');
  if (card && state.preview) return; // Preview: the page as its users see it, nothing to select
  if (card) {
    // Selecting a visual: the Format pane edits it (T36).
    select(card.dataset.visual);
    return;
  }
  const t = ev.target.closest('button');
  if (!t && ev.target.closest('.canvas') && state.selected && !state.preview) {
    // A click on the page around the cards: nothing selected, so the Format pane shows the theme.
    select('');
    return;
  }
  if (!t || !app().contains(t)) return;
  if (t.classList.contains('reset') && t.dataset.change) {
    formatChange(t);
  } else if (t.dataset.ltab) {
    state.left = t.dataset.ltab;
    paintTabs();
  } else if (t.dataset.rtab) {
    state.right = t.dataset.rtab; state.text = null;
    paint();
  } else if (t.dataset.mode) {
    state.preview = t.dataset.mode === 'preview';
    if (state.preview) select('');
    paintTabs();
    drawCanvas(); // the canvas is wider without the rails
  } else if (t.classList.contains('query') && t.dataset.query) {
    state.right = 'query'; state.query = t.dataset.query; state.text = null;
    if (state.selected) select('');
    paint();
  } else if (t.classList.contains('kind')) {
    addVisual(t.dataset.kind);
  } else if (t.classList.contains('pg') && t.dataset.page) {
    state.page = t.dataset.page;
    drawCanvas();
  } else if (t.classList.contains('ff') && t.dataset.ff) {
    state.ff = t.dataset.ff;
    drawCanvas();
  } else if (t.dataset.action === 'apply') {
    const ta = app().querySelector('textarea.sql');
    const patch = JSON.parse(query_patch(request({ query: ta.dataset.query, text: ta.value })));
    act('api/patch', { id: state.id, patch });
  } else if (t.dataset.action === 'undo' || t.dataset.action === 'redo') {
    act('api/' + t.dataset.action, { id: state.id });
  }
});

// Dragging a visual from the pane onto the canvas adds it, as a click does.
document.addEventListener('dragstart', (ev) => {
  const k = ev.target.closest && ev.target.closest('.kind');
  if (k) { ev.dataTransfer.setData('application/x-prc-visual', k.dataset.kind); ev.dataTransfer.effectAllowed = 'copy'; }
});
document.addEventListener('dragover', (ev) => {
  if (ev.target.closest && ev.target.closest('.canvas') && ev.dataTransfer.types.includes('application/x-prc-visual')) {
    ev.preventDefault();
    app().querySelector('.canvas').classList.add('dropping');
  }
});
document.addEventListener('dragleave', (ev) => {
  if (ev.target.classList && ev.target.classList.contains('canvas')) ev.target.classList.remove('dropping');
});
document.addEventListener('drop', (ev) => {
  const canvas = ev.target.closest && ev.target.closest('.canvas');
  const kind = ev.dataTransfer.getData('application/x-prc-visual');
  if (!canvas || !kind) return;
  ev.preventDefault();
  canvas.classList.remove('dropping');
  addVisual(kind);
});

document.addEventListener('change', (ev) => {
  if (ev.target.closest('.pane.format') && ev.target.dataset.change) {
    formatChange(ev.target);
  } else if (ev.target.matches('select[data-role="query"]')) {
    state.query = ev.target.value; state.text = null;
    paint();
  }
});

// Checked as it is typed (T9's messages); the tab is not redrawn, so the caret stays where it is.
document.addEventListener('input', (ev) => {
  const ta = ev.target;
  if (!ta.matches('textarea.sql')) return;
  state.text = ta.value;
  const d = JSON.parse(diagnose(request({ query: ta.dataset.query, text: ta.value })));
  const p = app().querySelector('.drawer .diag');
  if (p) { p.textContent = d.text; p.className = 'diag ' + (d.ok ? 'ok' : 'bad'); }
  const query = (state.opened.insight.queries || []).find((q) => q.id === ta.dataset.query);
  const apply = app().querySelector('[data-action="apply"]');
  if (apply) apply.disabled = !d.ok || !query || query.text === ta.value;
  const same = !!query && query.text === ta.value;
  const results = app().querySelector('.drawer .results');
  const pending = app().querySelector('.drawer .pending');
  if (results) results.hidden = !same;
  if (pending) pending.hidden = same;
});

let resizeTimer = 0;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(drawCanvas, 200);
});
window.addEventListener('hashchange', draw);
// A canvas whose calls had no answer asks again when the developer comes back to it, e.g. after starting or fixing the
// Backend in the IDE; never on a timer, which would start a failing Backend over and over.
window.addEventListener('focus', () => { if (state.unanswered) drawCanvas(); });
document.addEventListener('visibilitychange', () => { if (!document.hidden && state.unanswered) drawCanvas(); });
draw();
