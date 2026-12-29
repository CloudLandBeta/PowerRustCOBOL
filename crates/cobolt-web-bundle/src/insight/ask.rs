// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The ask bar of an insight's page (spec 117 M10): the reader asks in words, the Backend's model chooses a visual, and
//! the page shows it above its own, with what it shows in words. An asked visual is this reader's, while the page is open.
//! The page is told whether to offer the bar (`InsightAskBar`), and the version whether it takes questions; the
//! application may ask too (`InsightAsk`). What the reader and the model wrote is set as text, never as markup.

/// Written after the notes, whose `made` and `pressed` it uses, before the page's start.
pub const ASK_JS: &str = r###"
// ── asking in words (M10) ───────────────────────────────────────────────────

const askBar = root.querySelector('.pr-insight-ask');
const askBox = askBar.querySelector('input');
const askPut = askBar.querySelector('button');
const askSays = askBar.querySelector('p');
const askedBox = root.querySelector('.pr-insight-asked');
const MOST_ASKED = 6;
const asking = {
  takes: false, // the version takes questions
  last: Promise.resolve(), // one question at a time, in their order
  waiting: 0,
  next: 1,
  list: [], // the visuals shown, the newest first: {id, plan, card, filters, answer, running}
  wanted: [], // what the application asked before the page had started
};

const mayAsk = () => !!(state.started && asking.takes && state.view.ask && state.view.mode !== 'kiosk' && host && typeof host.call === 'function');

function askShown() {
  // In ReadOnly the application may still ask; the reader may not.
  askBar.hidden = !(mayAsk() && state.view.mode === 'interactive');
  if (!state.view.ask) asking.list = [];
  askedPlaced();
  if (state.started) for (const q of asking.wanted.splice(0)) askInWords(q);
}

function askSaid(text, problem) {
  askSays.textContent = text;
  askSays.hidden = !text;
  askSays.classList.toggle('pr-insight-problem', !!problem);
}

// Asked by the reader, or by the application, which hears how each question ended.
function askInWords(question) {
  asking.waiting += 1;
  asking.last = asking.last.then(async () => {
    const told = { note: 'asked', question, answer: '', error: '' };
    try {
      if (!mayAsk()) throw new Error('This insight takes no questions here.');
      askSaid('Looking for the visual that answers it…');
      askBar.setAttribute('aria-busy', 'true');
      const page = state.page;
      const reply = JSON.parse(part.planned(await host.call(call('ask', { page, version: state.version, question }))));
      if (reply.plan) {
        told.answer = reply.plan.title;
        askSaid('');
        if (askBox.value.trim() === question) askBox.value = '';
        showAsked(reply.plan);
      } else {
        told.answer = reply.cannot;
        askSaid(reply.cannot);
      }
    } catch (e) {
      told.error = String((e && e.message) || e);
      askSaid(told.error, true);
    } finally {
      asking.waiting -= 1;
      askBar.removeAttribute('aria-busy');
      askPut.disabled = asking.waiting > 0;
      note(told);
    }
  });
}

function put() {
  const question = askBox.value.trim();
  if (!question) return askBox.focus();
  if (asking.waiting) return;
  kioskWait();
  askPut.disabled = true;
  askInWords(question);
}
askPut.addEventListener('click', put);
askBox.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && !e.isComposing) put();
});

function showAsked(plan) {
  const id = `asked-${asking.next++}`;
  const card = made('section', 'pr-insight-card');
  card.dataset.asked = id;
  card.dataset.kind = plan.type;
  const head = made('div', 'pr-insight-asked-head');
  const drop = pressed('pr-insight-asked-drop', '×', () => {
    asking.list = asking.list.filter((a) => a.id !== id);
    askedPlaced();
    (askedBox.querySelector('.pr-insight-asked-drop') || askBox).focus();
  });
  drop.setAttribute('aria-label', `Remove ${plan.title}`);
  head.append(made('h3', 'pr-insight-title', plan.title), drop);
  card.append(head, made('p', 'pr-insight-shows'), made('div', 'pr-insight-body'));
  const item = { id, plan, card, filters: null, answer: null, running: null };
  asking.list = [item, ...asking.list].slice(0, MOST_ASKED);
  askedPlaced();
  readAsked(item);
}

function askedPlaced() {
  askedBox.replaceChildren(...asking.list.map((a) => a.card));
  askedBox.hidden = !asking.list.length || state.view.mode === 'kiosk';
}

function askedSays(item, text) {
  item.answer = null;
  const body = item.card.querySelector('.pr-insight-body');
  body.classList.remove('pr-insight-busy');
  body.replaceChildren(made('p', 'pr-insight-message', text));
}

// Its rows, with the page's filters: read again only when the ones that reach it changed.
async function readAsked(item) {
  let mine;
  const live = () => item.filters === mine && asking.list.includes(item);
  try {
    const out = call('asked', { page: state.page, version: state.version, visual: item.id, plan: item.plan });
    if (out.filters === item.filters) return;
    mine = item.filters = out.filters;
    setColors(item.card, out.colors);
    for (const [p, v] of Object.entries(out.look.css)) item.card.style.setProperty(p, v);
    item.card.querySelector('.pr-insight-shows').textContent = [out.shows, ...out.notes].join(' · ');
    item.card.querySelector('.pr-insight-body').classList.add('pr-insight-busy');
    const answer = JSON.parse(part.answer(await host.call(out.frame)));
    if (!live()) return;
    if (answer.status === '90') return askedSays(item, answer.message || 'The data could not be read.');
    if (answer.status === '20') return askedSays(item, 'No data for these filters.');
    const previous = item.answer;
    item.answer = answer;
    const token = (item.running = {});
    prGrow(item.card, (t) => drawAsked(item, t, previous), () => item.running === token && item.answer === answer);
  } catch (e) {
    if (mine === undefined || live()) askedSays(item, String((e && e.message) || e));
  }
}

const askedNamed = (id) => asking.list.find((a) => a.id === id);
const askedPictures = prPictures({
  part: () => part,
  place(id, out) {
    const item = askedNamed(id);
    if (!item?.answer) return;
    const body = item.card.querySelector('.pr-insight-body');
    body.innerHTML = out.markup; // the part's markup: every text in it is escaped
    body.classList.remove('pr-insight-busy');
    setColors(item.card, out.colors);
  },
  failed(id, e) {
    const item = askedNamed(id);
    if (item) askedSays(item, String((e && e.message) || e));
  },
});

function drawAsked(item, t, previous) {
  const body = item.card.querySelector('.pr-insight-body');
  if (!item.answer || !body.clientWidth) return;
  askedPictures.ask(item.id, {
    page: state.page, visual: item.id, plan: item.plan, answer: item.answer,
    width: Math.max(40, body.clientWidth - 16), height: Math.max(40, body.clientHeight - 14),
    t, previous, reduceMotion: prReduced.matches,
  });
}

// The page's filters or its width changed.
const askedAgain = () => asking.list.forEach(readAsked);
function askedDrawn() {
  for (const item of asking.list) {
    item.running = null;
    drawAsked(item, 1, null);
  }
}

// The application asks (a form's InsightAsk).
globalThis.prInsightAsk = (question) => {
  const q = String(question || '').trim();
  if (!q) return;
  if (state.started) askInWords(q);
  else asking.wanted.push(q);
};
"###;

/// The styles of the same.
pub const ASK_CSS: &str = r###"
/* Asking in words (M10): the bar above the filters, and the visuals it answered with above the page's own. */
.pr-insight-ask { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 8px; }
.pr-insight-ask[hidden], .pr-insight-asked[hidden], .pr-insight-ask p[hidden] { display: none; }
.pr-insight-ask input {
  font: inherit; flex: 1 1 260px; min-width: 0; padding: 6px 12px; border-radius: 8px; border: 1px solid rgba(110, 118, 129, 0.45);
  background: transparent; color: inherit;
}
.pr-insight-ask input::placeholder { color: inherit; opacity: 0.65; }
.pr-insight-ask button {
  font: inherit; padding: 6px 16px; border-radius: 8px; border: 1px solid currentColor; background: transparent; color: inherit; cursor: pointer;
}
.pr-insight-ask button:disabled { opacity: 0.5; cursor: default; }
.pr-insight-ask input:focus-visible, .pr-insight-ask button:focus-visible, .pr-insight-asked-drop:focus-visible { outline: 2px solid currentColor; outline-offset: 1px; }
.pr-insight-ask p { flex: 1 0 100%; margin: 0; font-size: 12px; }
.pr-insight-asked { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(360px, 100%), 1fr)); gap: 12px; padding: 4px; margin-bottom: 8px; }
.pr-insight-asked .pr-insight-card { height: 340px; }
.pr-insight-asked-head { display: flex; align-items: flex-start; }
.pr-insight-asked-head .pr-insight-title { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.pr-insight-asked-drop {
  font: inherit; font-size: 16px; width: 26px; height: 26px; margin: 6px 6px 0 0; border: 0; border-radius: 999px; background: transparent; color: inherit; cursor: pointer;
}
.pr-insight-shows { margin: 0; padding: 2px 12px 0; font-size: 11px; color: var(--pr-iv-muted); overflow-wrap: anywhere; }
.pr-insight-asked .pr-insight-body [data-key], .pr-insight-asked .pr-insight-body svg.pr-iv-bar3d { cursor: default; }
.pr-insight-asked .pr-iv-fold { visibility: hidden; }
"###;
