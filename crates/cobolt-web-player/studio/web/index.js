// SPDX-License-Identifier: Apache-2.0
// Visual Insight Studio (spec 117 T32–T34): load the Studio, ask the IDE for the session, the insight and its
// catalog, and draw the shell, the Data pane and the Query tab. Every URL is relative to the page, which the
// IDE serves on loopback; writes go to the draft API (T33) as JSON from this page only.
import init, { shell, lang, data_pane, query_tab, diagnose, query_patch } from './studio.js';

const ready = init();
const state = { lang: 'en', id: '', opened: null, catalog: null, tab: '', query: '', text: null, undo: 0, redo: 0 };
const app = () => document.getElementById('app');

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

function paint() {
  const pane = app().querySelector('.pane.data');
  if (pane && state.opened) pane.innerHTML = data_pane(request());
  const drawer = app().querySelector('.drawer');
  if (drawer) {
    drawer.hidden = state.tab !== 'query';
    if (state.tab === 'query' && state.opened) {
      drawer.innerHTML = query_tab(request({ query: state.query, text: state.text }));
      const ta = drawer.querySelector('textarea.sql');
      if (ta && state.text !== null) { ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); }
    }
  }
  for (const b of app().querySelectorAll('.tab')) b.setAttribute('aria-pressed', String(b.dataset.tab === state.tab));
  const u = app().querySelector('[data-action="undo"]');
  const r = app().querySelector('[data-action="redo"]');
  if (u) u.disabled = state.undo === 0;
  if (r) r.disabled = state.redo === 0;
}

function changed(answer) {
  state.opened = answer;
  state.undo = answer.undo || 0;
  state.redo = answer.redo || 0;
  state.text = null;
  paint();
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
    paint();
  } catch (e) {
    status(e.message, true);
  }
}

async function act(path, body) {
  try { changed(await call(path, body)); } catch (e) { status(e.message, true); }
}

document.addEventListener('click', (ev) => {
  const t = ev.target.closest('button');
  if (!t || !app().contains(t)) return;
  if (t.classList.contains('tab')) {
    state.tab = state.tab === t.dataset.tab ? '' : t.dataset.tab;
    paint();
  } else if (t.classList.contains('query')) {
    state.tab = 'query'; state.query = t.dataset.query; state.text = null;
    paint();
  } else if (t.dataset.action === 'apply') {
    const ta = app().querySelector('textarea.sql');
    const patch = JSON.parse(query_patch(request({ query: ta.dataset.query, text: ta.value })));
    act('api/patch', { id: state.id, patch });
  } else if (t.dataset.action === 'undo' || t.dataset.action === 'redo') {
    act('api/' + t.dataset.action, { id: state.id });
  }
});

document.addEventListener('change', (ev) => {
  if (ev.target.matches('select[data-role="query"]')) {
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

window.addEventListener('hashchange', draw);
draw();
