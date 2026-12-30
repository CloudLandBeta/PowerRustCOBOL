// SPDX-License-Identifier: Apache-2.0
// Visual Insight Studio (spec 117 T32–T36, T45): load the Studio, ask the IDE for the session, the insight and its
// catalog, and draw the shell (the title bar, the Design step's cards and the insight on the right), the cards (Data, Field
// wells, Visuals) and the canvas. The cards can be folded and resized (T47); the page remembers how. Every URL is relative
// to the page, which the IDE serves on loopback; writes go to the draft API (T33) as JSON from this page only.
//
// The canvas is the player's own insight part (T21–T24), served under part/: it lays the page out, builds
// each visual's call and draws the answer, exactly as a published insight does. Its calls go through the
// Studio's server (api/call) to the IDE's development backend.
import init, { shell, lang, queries_pane, wells_pane, visuals_pane, page_pane, drop_visual, asked_visual, copy_visual, remove_visual, paste_visual, canvas_doc, map_for, format_change,
  flow_stage, flow_preview, flow_add, flow_connect, flow_move, flow_remove, flow_unlink, flow_set, flow_formula,
  sources_stage, opening_step, step_hint, filter_panel, filter_add, filter_set, filter_move, filter_place, filter_remove, param_add, param_set, param_link, versions_panel, versions_first, publish_panel,
  look_pane, look_change, look_place, theme_open, theme_check, theme_save, theme_delete,
  paper_view, paper_change, paper_copy, page_add } from './studio.js';
// How a page and its cards look and move (spec 125): the published page's own code, so the canvas shows what is published.
import { setColors, prCompiled, prBehind, prPictures, prSoon, prDressPage, prDressCard, prPlace, prEnter, prGrow, prTrails, prPointer, prTurns, prSheets, prBoard, prClock, prShowSheets, prPrintsAs, prFilters } from './part/look.js';

const ready = init();
// The Design step's cards, in their order (T47): declared before `state`, whose panes are read from the page's storage.
const CARDS = ['data', 'wells', 'visuals'];
const PANES_KEY = 'prc-insight-studio.cards';
// The narrowest an open card may be (T48): a field with its aggregation, a chip with its buttons, two tiles. Narrower than
// that, it folds to a strip with its number and its title.
const MIN_OPEN = { data: 150, wells: 160, visuals: 184 };
const MIN_STAGE = 360;

const state = {
  lang: 'en', id: '', opened: null, catalog: null, query: '', samples: {}, undo: 0, redo: 0, clip: '',
  page: '', ff: 'desktop', messages: new Map(), canvas: null, drawing: 0, tab: 'visual', preview: false, unanswered: false,
  // Preview's reader (T55): each visual's last answer (to redraw its highlight, to brush it), the chips, the
  // document and page the part's session belongs to, and a brush being dragged.
  answers: new Map(), asked: new Map(), chips: [], openedDoc: '', openedPage: '', holder: null, brushing: null, suppressClick: false,
  panes: loadPanes(),
  // The new visual being put together while none is selected: its query and fields, as format.rs answered it. And the Page
  // panel, open or not.
  draft: null, pageOpen: false,
  // The visuals selected, the last one picked at the end: one the cards edit, several only their Styles tab (spec 125).
  picked: [],
  get selected() { return this.picked[this.picked.length - 1] || ''; },
  set selected(v) { this.picked = v ? [v] : []; },
  // A theme being written ({ name, css, was }, and `page` when it is the Page panel's), the skeleton the canvas shows, and a card being dragged or resized.
  theme: null, sk: null, moving: null,
  // The Data mode (spec 118 T15): the project's flows, the flow open, its selected step or connection, a gesture.
  data: false, flows: null, flow: null, fsel: '', fedge: '', fgesture: null, fpreview: 0, freveal: '',
  // The Sources step (spec 124 T5): on or not, and the data source whose columns show (by its table).
  sources: false, stable: '',
  // Add data source (T6), while it is open: what `steps.rs` `add_panel` draws. Names only, never a credential.
  adding: null, addwork: 0,
  // What was changed last in the Queries step, the open query ('flow') or the insight ('insight'), which Undo and Redo
  // act on first.
  edited: 'flow',
  // The filters' panel in Design (spec 124 T7): the sections open, whether the fields to add show, folded or not (null: as
  // the insight has filters or none), and what the Backend offered for each list. In Preview, the readers' own: its
  // handle, and what it keeps while the document stays.
  fpanel: { open: [], adding: false, folded: null, offers: {} }, own: null, ownKeep: {},
  // The preview's page and sort (T17), for the step it was set on.
  fview: { node: '', offset: 0, sort: null, desc: false },
  // The Versions panel (M15) while it is open: `versions.rs` `Panel`.
  versions: null,
  // The Publish panel while it is open: `publish.rs` `Panel`.
  publish: null,
  // The band designer (T79): the elements and the band selected on a paper report page, and a drag on it.
  paper: { picked: [], band: null }, pdrag: null,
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

// Each change is worked out from the draft the one before it left. One made while another is still being written waits
// for it: worked out from the older draft, it would put back what the other changed.
let changing = null;
function inTurn(change) {
  const mine = changing ? changing.then(change) : change();
  const done = mine.catch(() => {}).then(() => { if (changing === done) changing = null; });
  changing = done;
  return mine;
}

function request(extra) {
  return JSON.stringify(Object.assign({ lang: state.lang, opened: state.opened, catalog: state.catalog }, extra || {}));
}

// What the cards work on: the visuals selected, else the new one on the query chosen.
const worked = (extra) => request(Object.assign({ page: state.page, visuals: state.picked, query: shownQuery() || '', draft: state.draft || undefined }, extra || {}));

function status(text, bad) {
  const s = app().querySelector('.status');
  if (s) { s.textContent = text || ''; s.title = text || ''; s.classList.toggle('bad', !!bad); }
}

// ── the canvas ────────────────────────────────────────────────────────────────

const partCall = (fn, arg) => JSON.parse(part[fn](JSON.stringify(arg)));

function cardOf(root, visual) {
  return root.querySelector(`.pr-insight-card[data-visual="${CSS.escape(visual)}"]`);
}

function message(root, visual, text) {
  state.messages.set(visual, text);
  pictures.drop(visual);
  const body = cardOf(root, visual)?.querySelector('.pr-insight-body');
  if (!body) return;
  body.classList.remove('pr-insight-busy');
  const p = document.createElement('p');
  p.className = 'pr-insight-message';
  p.textContent = text;
  body.replaceChildren(p);
}

// What the part draws a visual from, for its card as it is now; none without a card.
function picture(root, visual, answer, t = 1) {
  const body = cardOf(root, visual)?.querySelector('.pr-insight-body');
  return body && {
    page: state.page, visual, answer, t, reduceMotion: false, now: prClock(), language: navigator.language,
    width: Math.max(40, body.clientWidth - 16), height: Math.max(40, body.clientHeight - 14),
  };
}

// The pictures are worked out behind the page, as in the published one.
const pictures = prPictures({
  part: () => part,
  place(visual, out) {
    const card = state.holder && cardOf(state.holder, visual);
    if (!card) return;
    const body = card.querySelector('.pr-insight-body');
    body.innerHTML = out.markup; // the part's markup: every text in it is escaped
    if (!state.asked.has(visual)) body.classList.remove('pr-insight-busy');
    setColors(card, out.colors);
  },
  failed: (visual, e) => { if (state.holder) message(state.holder, visual, String((e && e.message) || e)); },
});

function drawCard(root, visual, answer, t = 1) {
  const arg = picture(root, visual, answer, t);
  if (arg) pictures.ask(visual, arg);
}

// A paper report page (spec 117 §12): its rows are read part by part, then its sheets are shown, as the published page
// shows them. What did not print as asked is listed above them.
let reading = 0;
async function askSheets(root, generation, r) {
  const turn = ++reading;
  const live = () => turn === reading && generation === state.drawing;
  const broken = state.canvas.broken[`${r.visual}/${state.page}`];
  if (broken) return message(root, r.visual, broken);
  const body = cardOf(root, r.visual)?.querySelector('.pr-insight-body');
  if (!body) return;
  body.classList.add('pr-insight-busy');
  try {
    await prSheets(body, {
      part, page: state.page, version: 'draft', live, words: state.canvas.paperWords,
      ask: async (frame) => (await call('api/call', { id: state.id, frame })).returning,
    });
  } catch (e) {
    if (live()) { state.unanswered = true; message(root, r.visual, String((e && e.message) || e)); }
  }
}

// A dashboard page as it prints (§12): its visuals as they are now, on the sheets the Desktop layout makes. The Paper
// button shows them, and the browser's own Print prints them from any layout, in Design and in Preview.
const dashboard = () => ({ part, page: state.page, answers: state.answers, messages: state.messages });
const onPaper = () => state.ff === 'paper' && !paperPage();
const gridFf = () => (state.ff === 'paper' ? 'desktop' : state.ff); // the layout an edit changes
prPrintsAs(() => (part && state.canvas && !paperPage() && state.answers.size + state.messages.size > 0 ? dashboard() : null));

function showBoard() {
  const body = onPaper() && state.holder && state.holder.querySelector('.pr-insight-sheets > .pr-insight-body');
  if (body) prShowSheets(body, prBoard(dashboard()), { part, words: state.canvas.paperWords });
}

async function ask(root, generation, r) {
  if (r.paper) return askSheets(root, generation, r);
  if (state.canvas.broken[r.visual]) return message(root, r.visual, state.canvas.broken[r.visual]);
  if (r.error) return message(root, r.visual, r.error);
  // Answered; false when the canvas was drawn again meanwhile, or something newer was asked of this visual.
  const mine = {};
  state.asked.set(r.visual, mine);
  const settled = () => generation === state.drawing && state.asked.get(r.visual) === mine && state.asked.delete(r.visual);
  cardOf(root, r.visual)?.querySelector('.pr-insight-body')?.classList.add('pr-insight-busy');
  try {
    const out = await call('api/call', { id: state.id, frame: r.frame });
    if (!settled()) return;
    const answer = JSON.parse(part.answer(out.returning));
    if (answer.status === '90' || answer.status === '20') {
      state.answers.delete(r.visual);
      return message(root, r.visual, answer.message || (answer.status === '90' ? 'The data could not be read.' : '—'));
    }
    state.answers.set(r.visual, answer);
    state.messages.delete(r.visual);
    // In Preview a visual comes in as it does published; while designing it is simply there.
    if (state.preview && state.entering) grow(root, r.visual, answer);
    else drawCard(root, r.visual, answer);
    if (!state.preview) findMap(r.visual, answer);
  } catch (e) {
    // No answer (the Backend is not up, or failed to start): the canvas asks again when the window is back in front.
    if (settled()) { state.unanswered = true; message(root, r.visual, String((e && e.message) || e)); }
  }
}

// A map on which nobody chose the area takes the one that knows the places it was answered: once for each field, so that
// undoing it holds.
const mapped = new Set();
function findMap(visual, answer) {
  const v = state.opened?.insight?.pages?.flatMap((p) => p.visuals || []).find((x) => x.id === visual);
  const key = v && v.type === 'map' && !v.map && `${visual} ${v.query} ${v.dim}`;
  if (!key || mapped.has(key)) return;
  mapped.add(key);
  const value = map_for(request({ visual, answer }));
  if (value) formatSend({ visual, what: 'map', value, slot: '', from: '' });
}

// The page and its cards wear what the skeleton says.
function dress(holder, sk) {
  state.sk = sk;
  prDressPage(holder.firstElementChild, sk);
  for (const c of sk.cards) {
    const card = cardOf(holder, c.visual);
    if (!card) continue;
    prDressCard(card, c);
    card.tabIndex = 0;
  }
  paintPicked();
}

// A visual's values grow to where they are, or its picture is drawn whole when its card comes in another way.
function grow(root, visual, answer) {
  const card = cardOf(root, visual);
  if (!card) return;
  if (card.dataset.enter !== 'grow') drawCard(root, visual, answer);
  else prGrow(card, (t) => drawCard(root, visual, answer, t), () => card.isConnected);
}

// The canvas in a new look, with the answers it already has: a style or a place changed, no data did. False when the
// cards are not the same ones; the canvas is then drawn from the start. `text` is the document to show, else the draft's.
function relook(text) {
  if (!part || !state.holder || !state.sk || !state.canvas) return false;
  try {
    if (!text) {
      state.canvas = JSON.parse(canvas_doc(request()));
      text = state.canvas.doc;
    }
    part.open(text, prClock());
    partCall('visit', { page: state.page });
    const sk = partCall('skeleton', { page: state.page, formFactor: state.ff });
    const ids = (s) => s.cards.map((c) => c.visual).sort().join(' ');
    if (sk.paper && !sk.report && state.sk.paper && state.holder.firstElementChild) {
      showBoard();
      return true;
    }
    if (sk.paper || ids(sk) !== ids(state.sk) || !state.holder.firstElementChild) return false;
    dress(state.holder, sk);
    for (const [visual, answer] of state.answers) drawCard(state.holder, visual, answer);
    return true;
  } catch (e) {
    return false;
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
      const module = await prCompiled(await fetch('part/insight_bg.wasm'));
      await mod.default({ module_or_path: module });
      part = prBehind(mod, await fetch('part/insight.js').then((r) => (r.ok ? r.text() : ''), () => ''), module);
    }
    const pages = state.canvas.pages;
    if (!pages.some((p) => p.id === state.page)) state.page = pages.length ? pages[0].id : '';
    // The part's session holds what a reader selected (T55). Preview keeps it while the document and the page stay, so a
    // form factor or a rail changed does not lose it; Design or another document starts with none.
    // The insight's own filters come along to another page, as in the published page (`visit`).
    if (!state.preview || state.canvas.doc !== state.openedDoc) { part.open(state.canvas.doc, prClock()); state.ownKeep = {}; }
    if (!state.preview || state.canvas.doc !== state.openedDoc || state.page !== state.openedPage) state.chips = [];
    partCall('visit', { page: state.page });
    state.openedDoc = state.preview ? state.canvas.doc : '';
    state.openedPage = state.page;
  } catch (e) {
    host.textContent = String((e && e.message) || e);
    return;
  }
  if (generation !== state.drawing) return;
  state.answers.clear();
  state.messages.clear();
  state.asked.clear();
  pictures.drop();
  questions.drop();
  paintPages(state.canvas.pages);
  paintFormFactor(null);
  const root = document.createElement('div');
  root.className = 'pr-insight';
  root.dataset.ff = state.ff;
  // The insight's own filters (spec 124 T7) as readers have them: set in Preview. While designing, a bar only shows, and
  // the panel's place is the editor's (`paintSide`).
  root.innerHTML = '<button type="button" class="pr-insight-filters-open" hidden></button><div class="pr-insight-work">'
    + '<aside class="pr-insight-side" hidden></aside><div class="pr-insight-main"><div class="pr-insight-bar" role="group"></div></div></div>';
  const [opener, side, main, bar] = ['.pr-insight-filters-open', '.pr-insight-side', '.pr-insight-main', '.pr-insight-bar'].map((q) => root.querySelector(q));
  bar.setAttribute('aria-label', state.canvas.filtersLabel || 'Filters');
  bar.inert = !state.preview;
  if (state.preview) {
    // The chips of the published page: a chip per selection or slicer, each with its ×.
    const chips = document.createElement('div');
    chips.className = 'pr-insight-filters';
    chips.setAttribute('aria-label', state.canvas.filtersLabel || 'Filters');
    main.append(chips);
  }
  const holder = document.createElement('div');
  main.append(holder);
  host.replaceChildren(root);
  state.own = !state.preview ? null : prFilters({
    root, side, bar, opener,
    keep: state.ownKeep,
    call: partCall,
    page: () => state.page,
    version: () => 'draft',
    words: state.canvas.barWords,
    send: async (frame) => JSON.parse(part.answer((await call('api/call', { id: state.id, frame })).returning)),
    gesture,
    may: () => state.preview,
    // The cards have another width: drawn again from the answers they have.
    relayout: () => { for (const [visual, answer] of state.answers) drawCard(holder, visual, answer); showBoard(); },
  });
  state.holder = holder;
  paintBar();
  paintSide();
  paintChips();
  if (designingPaper()) return paintPaper(); // the bands; Preview shows the sheets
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
  paintFormFactor(sk.paper ? null : sk.columns);
  dress(holder, sk);
  // A visual just added goes where there is room, often below what the window shows.
  if (state.show) cardOf(holder, state.show)?.scrollIntoView({ block: 'nearest' });
  state.show = '';
  prPointer(root, () => !state.moving);
  // In Preview a reader turns a 3D chart; while designing, the angle it is left at is the one it opens at.
  prTurns(root, {
    part: () => part,
    draw: (visual) => {
      const answer = state.answers.get(visual);
      const arg = answer && picture(holder, visual, answer);
      if (arg) pictures.now(visual, arg);
    },
    may: () => state.preview || !state.opened.readOnly,
    done: (visual, view) => {
      if (state.preview) return;
      if (state.selected !== visual || state.picked.length > 1) select(visual);
      lookSend(format_change, { visual, what: 'view', value: view ? `${view.turn} ${view.tilt}` : '', slot: '', from: '' });
    },
    words: { turn: state.canvas.turnWords.turn, keys: state.preview ? state.canvas.turnWords.keys : '' },
  })();
  state.entering = state.preview && state.entered !== state.page;
  state.entered = state.preview ? state.page : '';
  if (state.entering) sk.cards.forEach((c, i) => { const card = cardOf(holder, c.visual); if (card) prEnter(card, i); });
  await Promise.all(partCall('requests', { page: state.page, version: 'draft' }).map((r) => ask(holder, generation, r)));
  if (generation === state.drawing) showBoard();
}

// ── Preview's reader (T55): the published page's gestures, on the same part ──────────────────────────────────
// A click on a value selects it (Shift adds), a drag across a line or area chart brushes a period, a chip's × clears
// what it shows; each visual the part asks again is answered through the Backend as the canvas's other calls are,
// with the filters in the call (never SQL). Design keeps its own clicks: they select a visual to format.

function paintChips() {
  const bar = app().querySelector('.canvas .pr-insight-filters');
  if (!bar) return;
  bar.replaceChildren(...state.chips.map((chip) => {
    const el = document.createElement('span');
    el.className = 'pr-insight-chip';
    el.title = chip.tip || '';
    el.append(chip.text);
    const clear = document.createElement('button');
    clear.type = 'button';
    clear.textContent = '×';
    if (chip.kind === 'drill') clear.dataset.drill = chip.visual;
    clear.dataset.clear = chip.kind === 'selection' ? 'selection' : chip.field || '';
    clear.setAttribute('aria-label', (state.canvas.clearChip || 'Clear {}').replace('{}', chip.text));
    el.append(clear);
    return el;
  }));
}

// The readers' filters as the part writes them: in Preview they are set; while designing, a bar shows what readers get.
function paintBar() {
  if (state.own) return state.own.render();
  const bar = app().querySelector('.canvas .pr-insight-bar');
  if (!bar || !part) return;
  const shown = partCall('filters', { page: state.page, words: state.canvas.barWords, now: prClock() });
  bar.innerHTML = shown.at === 'bar' ? shown.html : ''; // every text in it is escaped
}

// ── the filters in Design (operator, 2026-12-25): the panel at the stage's left ───────────────────────────────
// `filters.rs` writes it: a section for each filter, the fields to add, where readers get them. What is open stays open,
// and the control that had the keyboard has it again.
const fside = () => app().querySelector('.fside');

function paintSide() {
  const side = fside();
  if (!side || !state.opened) return;
  side.hidden = state.preview;
  if (state.preview) return;
  const p = state.fpanel;
  const held = side.contains(document.activeElement) ? document.activeElement.dataset.at || '' : '';
  const top = side.querySelector('.pr-insight-side-list')?.scrollTop || 0;
  const lists = new Map([...side.querySelectorAll('.pr-insight-offer')].map((e) => [e.closest('[data-filterbox]').dataset.filterbox, e.scrollTop]));
  side.innerHTML = filter_panel(request({ open: p.open, adding: p.adding, offers: p.offers })); // every text in it is escaped
  side.setAttribute('aria-label', state.canvas?.filtersLabel || 'Filters');
  const wide = side.offsetWidth;
  side.classList.toggle('pr-folded', p.folded === null ? !(state.opened.insight.filters || []).length : p.folded);
  // The cards have another width: drawn again from the answers they have.
  if (wide && wide !== side.offsetWidth) for (const [visual, answer] of state.answers) drawCard(state.holder, visual, answer);
  side.querySelector('.pr-insight-side-list').scrollTop = top;
  for (const e of side.querySelectorAll('.pr-insight-offer')) e.scrollTop = lists.get(e.closest('[data-filterbox]').dataset.filterbox) || 0;
  if (held) side.querySelector(`[data-at="${CSS.escape(held)}"]`)?.focus({ preventScroll: true });
  offerValues();
}

// What the open lists offer, asked of the Backend by the filter's name; kept until the filter's field or kind changes.
async function offerValues() {
  const p = state.fpanel;
  if (!part || !state.canvas || fside().classList.contains('pr-folded')) return;
  const wanted = (state.opened.insight.filters || []).filter((f) => f.kind === 'values' && p.open.includes(f.id) && !p.offers[f.id] && !p.asking?.has(f.id));
  if (!wanted.length) return;
  p.asking ||= new Set();
  for (const f of wanted) p.asking.add(f.id);
  await Promise.all(wanted.map(async ({ id }) => {
    let kept;
    try {
      const answers = await Promise.all(partCall('offer', { filter: id, version: 'draft' }).map(async (frame) =>
        JSON.parse(part.answer((await call('api/call', { id: state.id, frame })).returning))));
      kept = partCall('offered', { filter: id, answers });
    } catch (e) {
      kept = { values: [], cut: false, problem: String((e && e.message) || e) };
    }
    p.asking.delete(id);
    if ((state.opened.insight.filters || []).some((f) => f.id === id && f.kind === 'values')) p.offers[id] = kept;
  }));
  if (p === state.fpanel) paintSide();
}

function foldSide(folded, adding) {
  state.fpanel.folded = folded;
  state.fpanel.adding = !!adding;
  paintSide();
  fside().querySelector(folded ? '[data-at="funfold"]' : adding ? '[data-at="add"]' : '[data-at="ffold"]')?.focus();
}

// The section of filter `id` opened, with the keyboard on `at` of it.
function openFilter(id, at) {
  const p = state.fpanel;
  if (!p.open.includes(id)) p.open.push(id);
  if (p.offers[id]?.problem) delete p.offers[id]; // the Backend may answer now
  if (fside().classList.contains('pr-folded')) foldSide(false);
  else paintSide();
  const e = fside().querySelector(`[data-at="${CSS.escape(at ? id + ':' + at : id)}"]`);
  e?.focus({ preventScroll: true });
  e?.closest('[data-filterbox], [data-parambox]')?.scrollIntoView({ block: 'nearest' });
}

// A filter added, changed, moved or removed, or where readers get them: filters.rs makes the patch, the IDE writes it in the draft.
const filterPatch = (make, arg) => inTurn(() => writeFilter(make, arg));

async function writeFilter(make, arg) {
  let made;
  try {
    made = JSON.parse(make(request(arg)));
  } catch (e) {
    paintSide();
    status(String((e && e.message) || e), true);
    return false;
  }
  const p = state.fpanel;
  const starts = () => JSON.stringify([state.opened.insight.parameters || [], (state.opened.insight.filters || []).filter((f) => f.default || f.param).map((f) => [f.field, f.default, f.param]).sort()]);
  if (made.patch.length) {
    const before = starts();
    try {
      const answer = await call('api/patch', { id: state.id, patch: made.patch });
      state.opened = answer;
      state.undo = answer.undo || 0;
      state.redo = answer.redo || 0;
      const there = new Map((answer.insight.filters || []).map((f) => [f.id, f.kind]));
      // A parameter renamed stays open under its new name.
      if (made.param && arg.param) p.open = p.open.map((id) => (id === `param:${arg.param}` ? `param:${made.param}` : id));
      const params = new Set((answer.insight.parameters || []).map((x) => `param:${x.name}`));
      p.open = p.open.filter((id) => there.has(id) || params.has(id));
      for (const id of Object.keys(p.offers)) if (there.get(id) !== 'values') delete p.offers[id];
      paint();
      // The visuals are asked again when what the page starts with changed; else only the insight around them did.
      if (before !== starts() || !relook()) await drawCanvas();
      else { paintBar(); paintSide(); }
      const errors = answer.errors || [];
      status(errors.length ? errors.join(' · ') : made.message || '', errors.length > 0);
    } catch (e) {
      paintSide();
      status(e.message, true);
      return false;
    }
  }
  if (make === filter_add) {
    p.adding = false;
    openFilter(made.filter, 'label');
  } else if (make === param_add) openFilter(`param:${made.param}`, 'name');
  return true;
}

const removeFilter = (id) => filterPatch(filter_remove, { filter: id }).then(() => {
  (fside().querySelector('summary[data-at]') || fside().querySelector('button'))?.focus();
});

document.addEventListener('click', (ev) => {
  const t = ev.target.closest && ev.target.closest('.fside button, .fside summary, .fun');
  if (!t || state.preview || !state.opened) return;
  const d = t.dataset;
  if (d.filterfield !== undefined) filterPatch(filter_add, { field: d.filterfield });
  else if (d.ffold !== undefined) foldSide(true);
  else if (d.funfold !== undefined) foldSide(false);
  else if (d.fplus !== undefined) foldSide(false, true);
  else if (d.filtergo) openFilter(d.filtergo);
  else if (d.filteradd) filterPatch(filter_add, { field: d.filteradd });
  else if (d.filtermove) filterPatch(filter_move, { filter: d.filter, way: d.filtermove });
  else if (d.filterremove) removeFilter(d.filterremove);
  else if (d.paramadd !== undefined) filterPatch(param_add, {});
  else if (d.paramremove) filterPatch(param_set, { param: d.paramremove, what: 'remove' }).then(() => fside().querySelector('[data-at="paramadd"]')?.focus());
  else if (t.matches('summary')) {
    // The click opens or closes it once this returns.
    const open = !t.parentElement.open;
    if (t.parentElement.matches('.fadd')) state.fpanel.adding = open;
    else if (open) { ev.preventDefault(); openFilter(d.at); } else state.fpanel.open = state.fpanel.open.filter((id) => id !== d.at);
  }
});
document.addEventListener('change', (ev) => {
  const e = ev.target;
  if (!e.closest || !e.closest('.fside')) return;
  const { filter, filterset } = e.dataset;
  const { param, paramset, paramlink } = e.dataset;
  if (paramset) return filterPatch(param_set, { param, what: paramset, value: e.type === 'checkbox' ? String(e.checked) : e.value });
  if (paramlink) return filterPatch(param_link, { filter, part: paramlink, value: e.value });
  if (filterset) return filterPatch(filter_set, { filter, what: filterset, value: e.value });
  if (e.matches('[data-filtersat]')) return filterPatch(filter_place, { at: e.value });
  const box = e.closest('[data-filterbox]');
  const added = e.matches('[data-filtervalue]') ? [e.value] : [];
  if (box) filterPatch(filter_set, { filter, what: 'values', value: [...box.querySelectorAll('[data-filtertick]:checked')].map((i) => i.value).concat(added).join('\n') });
});
// Delete or Backspace on a filter's name removes the filter. Elsewhere in the panel it removes nothing: not the visual
// selected on the canvas either.
document.addEventListener('keydown', (ev) => {
  if ((ev.key !== 'Delete' && ev.key !== 'Backspace') || !ev.target.closest || !ev.target.closest('.fside') || typing(ev.target)) return;
  ev.preventDefault();
  ev.stopImmediatePropagation();
  const box = ev.target.matches('summary') && ev.target.closest('[data-filterbox]');
  if (box && box.querySelector('[data-filterremove]')) removeFilter(box.dataset.filterbox);
}, true);

const questions = prSoon((requests) => {
  const generation = state.drawing;
  Promise.all(requests.map((r) => ask(state.holder, generation, r))).then(() => { if (generation === state.drawing) showBoard(); });
});

function gesture(kind, arg) {
  if (!part || !state.holder) return;
  let out;
  try {
    out = partCall(kind, Object.assign({ page: state.page, version: 'draft' }, arg));
  } catch (e) {
    status(String((e && e.message) || e), true);
    return;
  }
  state.chips = out.chips || [];
  paintChips();
  paintBar();
  prTrails(state.holder, out.trails);
  for (const visual of out.moved || []) state.answers.delete(visual); // of another level
  status(out.toast || '');
  const asked = new Set(out.requests.map((r) => r.visual));
  // The others keep their data; their highlight may have changed.
  for (const [visual, answer] of state.answers) if (!asked.has(visual)) drawCard(state.holder, visual, answer);
  for (const r of out.requests) {
    if (r.paper) continue;
    state.asked.set(r.visual, {}); // what is on its way answers an older question
    cardOf(state.holder, r.visual)?.querySelector('.pr-insight-body')?.classList.add('pr-insight-busy');
  }
  questions.add(out.requests, kind === 'slice' ? 200 : 0);
}

function previewClick(ev, card) {
  if (state.suppressClick) {
    state.suppressClick = false;
    return;
  }
  const up = ev.target.closest('.pr-insight-trail [data-rise]');
  if (up) return void gesture('rise', { visual: card.dataset.visual, to: Number(up.dataset.rise) });
  const mark = ev.target.closest('.pr-insight-body [data-key]');
  if (mark) gesture('select', { visual: card.dataset.visual, value: mark.dataset.key, level: Number(mark.dataset.level || 0), add: ev.shiftKey });
}

document.addEventListener('pointerdown', (ev) => {
  if (!state.preview || ev.button !== 0) return;
  const card = ev.target.closest && ev.target.closest('.canvas .pr-insight-card[data-kind="line"], .canvas .pr-insight-card[data-kind="area"]');
  if (card) state.brushing = { visual: card.dataset.visual, x: ev.clientX };
});
document.addEventListener('pointerup', (ev) => {
  const b = state.brushing;
  state.brushing = null;
  if (!b || !state.preview || Math.abs(ev.clientX - b.x) < 8) return;
  const card = cardOf(app(), b.visual);
  const answer = state.answers.get(b.visual);
  if (!card || !answer) return;
  const marks = [...card.querySelectorAll('.pr-insight-body circle[data-key]')].map((m) => {
    const r = m.getBoundingClientRect();
    return { key: m.dataset.key, x: r.left + r.width / 2 };
  });
  if (marks.length === 0) return;
  const nearest = (x) => marks.reduce((best, m) => (Math.abs(m.x - x) < Math.abs(best.x - x) ? m : best)).key;
  state.suppressClick = true; // the click that ends the drag is not a selection
  gesture('brush', { visual: b.visual, from: nearest(b.x), to: nearest(ev.clientX), answer });
});

// The page tabs of the stage's context bar (T45).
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
  // A paper report page has its sheet's size on every device; a dashboard page has a layout for each.
  const paper = !!paperPage();
  const shown = paper ? 'paper' : state.ff;
  for (const b of app().querySelectorAll('.ffs .ff[data-ff]')) {
    b.classList.toggle('on', b.dataset.ff === shown);
    b.setAttribute('aria-pressed', String(b.dataset.ff === shown));
    b.disabled = paper && b.dataset.ff !== 'paper';
  }
  const device = app().querySelector('.device');
  if (device) device.dataset.ff = shown;
  const cap = app().querySelector('.dev-cap .cap-grid');
  if (cap && state.canvas && state.canvas.gridCaption) {
    cap.textContent = columns ? state.canvas.gridCaption[state.ff].replace('{}', String(columns)) : '';
  }
}

const addVisual = (kind) => inTurn(() => writeVisual(kind));

async function writeVisual(kind) {
  let dropped;
  try {
    // The query chosen (spec 124 R14): the selected visual's, else the one open in Data, with the fields chosen of it.
    dropped = JSON.parse(drop_visual(worked({ kind, draft: (!state.selected && state.draft) || undefined })));
  } catch (e) {
    status(String(e), true);
    return;
  }
  try {
    const answer = await call('api/patch', { id: state.id, patch: dropped.patch });
    state.draft = null;
    state.selected = state.show = dropped.visual; // before the canvas is drawn again, so the new card comes up selected
    changed(answer);
    status(dropped.needs || dropped.added, !!dropped.needs);
  } catch (e) {
    status(e.message, true);
  }
}

// Ask (T86): the IDE's model chooses a visual for the author's words, and it is added to the page as any other: one step
// of Undo. The box stays open while the model answers; closing it leaves the question on its way.
function askPop(open) {
  const b = app().querySelector('[data-tool="ask"]');
  const pop = app().querySelector('#tool-ask-pop');
  if (!b || !pop) return;
  b.setAttribute('aria-expanded', String(open));
  pop.hidden = !open;
  if (open) pop.querySelector('textarea').focus();
}

async function askForVisual() {
  const pop = app().querySelector('#tool-ask-pop');
  const box = pop.querySelector('textarea'), go = pop.querySelector('[data-action="ask"]'), says = pop.querySelector('[role="status"]');
  const question = box.value.trim();
  if (!question || go.disabled) return box.focus();
  const id = state.id, page = state.page;
  go.disabled = true;
  says.classList.remove('bad');
  says.textContent = says.dataset.busy;
  try {
    const answer = await call('api/ask', { id, question });
    if (state.id !== id) return;
    if (answer.cannot) {
      says.textContent = answer.cannot;
      return;
    }
    await inTurn(async () => {
      const added = JSON.parse(asked_visual(request({ page, plan: answer.plan })));
      const after = await call('api/patch', { id, patch: added.patch });
      state.draft = null;
      if (state.page === page) state.selected = state.show = added.visual;
      changed(after);
      status(added.added);
    });
    box.value = says.textContent = '';
    askPop(false);
  } catch (e) {
    says.textContent = String((e && e.message) || e);
    says.classList.add('bad');
  } finally {
    go.disabled = false;
  }
}
document.addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter' && !ev.shiftKey && !ev.isComposing && ev.target.closest && ev.target.closest('#tool-ask-pop textarea')) {
    ev.preventDefault();
    askForVisual();
  }
});

// ── the keys on the canvas (operator, 2026-12-19) ─────────────────────────────
// Delete or Backspace removes the selected visual; ⌘X / Ctrl+X cuts it and ⌘C / Ctrl+C copies it, to the clipboard as
// text the Studio recognises; ⌘V / Ctrl+V pastes one onto the page; ⌘Z / Ctrl+Z undoes, ⇧⌘Z / Ctrl+Y redoes. Every
// change goes through the draft's undo. Never while a field, a list or the code editor has the keyboard, and never in
// Preview, where the page is the readers'.
const typing = (el) => !!el && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));
const editing = (ev) => !!state.opened && !state.preview && !typing(ev.target);

// The clipboard: the system's when the page may write it, and the Studio's own copy for a paste that gets no event.
function toClipboard(text) {
  state.clip = text;
  try { navigator.clipboard.writeText(text).catch(() => {}); } catch (e) { /* the Studio's own copy is enough */ }
}

function removeVisual(cut) {
  if (designingPaper()) return removeElements(cut);
  const visuals = state.picked;
  return inTurn(() => writeRemoval(visuals, cut));
}

async function writeRemoval(visuals, cut) {
  // A key held down asks again for what it removed.
  const there = new Set(state.opened.insight.pages.flatMap((p) => p.visuals || []).map((v) => v.id));
  visuals = visuals.filter((id) => there.has(id));
  if (!visuals.length) return;
  let r;
  try {
    r = JSON.parse(remove_visual(request({ visuals })));
  } catch (e) {
    status(String(e), true);
    return;
  }
  if (cut) toClipboard(r.clip);
  try {
    const answer = await call('api/patch', { id: state.id, patch: r.patch });
    state.selected = '';
    changed(answer);
    status(cut ? r.cut : r.removed, false);
  } catch (e) {
    status(e.message, true);
  }
}

function pasteVisual(text) {
  return designingPaper() ? paperSend('paste', text) : inTurn(() => writePaste(text));
}

async function writePaste(text) {
  let r;
  try {
    r = JSON.parse(paste_visual(request({ page: state.page, clip: text })));
  } catch (e) {
    status(String(e), true);
    return;
  }
  try {
    const answer = await call('api/patch', { id: state.id, patch: r.patch });
    state.picked = r.visuals;
    state.show = state.selected;
    changed(answer);
    status(r.pasted, false);
  } catch (e) {
    status(e.message, true);
  }
}

let pastePending = 0;
let pastedByKey = -Infinity; // when the key's own paste went ahead of the browser's event
document.addEventListener('keydown', (ev) => {
  if (!editing(ev) || ev.altKey) return;
  const mod = ev.metaKey || ev.ctrlKey;
  const key = ev.key.toLowerCase();
  if (paperKey(ev, mod, key)) return;
  const chip = ev.target.closest && ev.target.closest('.well .chip');
  if (!mod && (ev.key === 'Delete' || ev.key === 'Backspace') && chip) {
    // The keyboard is on a chip: it is the field that goes, not the visual.
    ev.preventDefault();
    formatSend({ visual: state.selected, what: 'remove', value: '', slot: chip.dataset.from, from: '' });
  } else if (!mod && (ev.key === 'Delete' || ev.key === 'Backspace') && state.selected) {
    ev.preventDefault();
    removeVisual(false);
  } else if (mod && !ev.shiftKey && key === 'x' && state.selected) {
    ev.preventDefault();
    removeVisual(true);
  } else if (mod && !ev.shiftKey && key === 'c' && state.selected && !String(getSelection()).trim()) {
    ev.preventDefault();
    try {
      const c = JSON.parse(copy_visual(request({ visuals: state.picked })));
      toClipboard(c.clip);
      status(c.copied, false);
    } catch (e) {
      status(String(e), true);
    }
  } else if (mod && !ev.shiftKey && key === 'v') {
    // The browser's paste event carries the system clipboard; without one, the Studio's own copy is pasted.
    clearTimeout(pastePending);
    pastedByKey = -Infinity;
    pastePending = setTimeout(() => {
      if (!state.clip) return;
      pastedByKey = performance.now();
      pasteVisual(state.clip);
    }, 60);
  } else if (mod && !ev.shiftKey && key === 'a' && !state.data && !state.sources) {
    // Every visual of the page (spec 125): a theme then dresses them all.
    ev.preventDefault();
    pick((state.sk ? state.sk.cards : []).map((c) => c.visual));
  } else if (!mod && ev.key.startsWith('Arrow') && state.selected && (ev.target === document.body || ev.target.closest('.canvas'))) {
    ev.preventDefault();
    nudge(ev.key, ev.shiftKey);
  } else if (mod && key === 'z') {
    ev.preventDefault();
    if (!(ev.shiftKey ? state.redo : state.undo)) return;
    act('api/' + (ev.shiftKey ? 'redo' : 'undo'), { id: state.id });
  } else if (ev.ctrlKey && !ev.metaKey && key === 'y') {
    ev.preventDefault();
    if (state.redo) act('api/redo', { id: state.id });
  }
});
document.addEventListener('paste', (ev) => {
  if (!editing(ev)) return;
  clearTimeout(pastePending);
  if (performance.now() - pastedByKey < 2000) {
    // The event of a key already answered, late on a busy computer: one key pastes once.
    pastedByKey = -Infinity;
    ev.preventDefault();
    return;
  }
  const text = (ev.clipboardData && ev.clipboardData.getData('text/plain')) || '';
  ev.preventDefault();
  // Text that is not a visual is refused by the Studio's own words ("The clipboard holds no visual to paste.").
  if (text) pasteVisual(text);
  else if (state.clip) pasteVisual(state.clip);
});

// ── the panes ─────────────────────────────────────────────────────────────────

// A pane drawn again keeps its scroll, and the control that had the keyboard has it again.
const KEYS = ['change', 'value', 'slot', 'kind', 'query', 'pp', 'i', 'look', 'place', 'itab'];
function redraw(pane, scroller, html) {
  const at = pane.contains(document.activeElement) ? document.activeElement : null;
  const was = at && KEYS.map((k) => at.dataset[k]);
  const top = scroller.scrollTop;
  pane.innerHTML = html; // the Studio's markup: every text in it is escaped
  scroller.scrollTop = top;
  if (!was || was.every((v) => v === undefined)) return;
  const all = [...pane.querySelectorAll('button, input, select, textarea')];
  const same = (e, but) => KEYS.every((k, n) => k === but || e.dataset[k] === was[n]);
  // A chip that moved or went leaves the keyboard to the one now in its place.
  (all.find((e) => same(e)) || all.find((e) => same(e, 'value')) || (was[0] && pane.querySelector('.chip button')))?.focus({ preventScroll: true });
}

// The Field wells card, the Visuals card and the Page panel, for the visual selected or the new one (T36, T53).
function paintFormat() {
  const body = app().querySelector('.pane.format .fmt-body');
  if (!body || !state.opened) return;
  paintPagePanel();
  if (designingPaper()) return paintPaper();
  redraw(body, body.parentElement, wells_pane(worked()));
  const tiles = app().querySelector('.pane.visuals');
  redraw(tiles, tiles, visuals_pane(worked()));
  nameCountries(tiles);
  paintStyle();
}

// The countries of a map's list go by their names in the Studio's language, in its order.
function nameCountries(pane) {
  const list = pane.querySelector('select[data-change="map"] optgroup:last-of-type');
  if (!list || state.lang === 'en') return;
  const names = new Intl.DisplayNames([state.lang], { type: 'region', fallback: 'none' });
  const options = [...list.children];
  for (const o of options) {
    const name = names.of(o.value.split('.')[0]);
    if (name) o.textContent = o.dataset.as ? o.dataset.as.replace('{}', name) : name;
  }
  list.append(...options.sort((a, b) => a.textContent.localeCompare(b.textContent, state.lang)));
}

// A pane of the look (spec 125). What was open, scrolled to and focused stays so: a change draws the pane again.
function paintLook(pane, html) {
  const open = new Set([...pane.querySelectorAll('details[open]')].map((d) => d.dataset.sect));
  const heard = document.activeElement;
  redraw(pane, pane, html);
  for (const d of pane.querySelectorAll('details')) d.open = open.has(d.dataset.sect);
  // A control inside a fold can take the keyboard only now that the fold is open.
  if (heard && heard !== document.activeElement && !heard.isConnected && heard.dataset) {
    const again = [...pane.querySelectorAll('[data-look], [data-place], [data-pp]')].find((e) => ['look', 'place', 'pp', 'value', 'i'].every((k) => e.dataset[k] === heard.dataset[k]));
    if (again) again.focus({ preventScroll: true });
  }
}

// The Styles tab: the selected visuals' look.
function paintStyle() {
  const pane = app().querySelector('.pane.style');
  if (!pane || !state.opened || designingPaper()) return;
  paintLook(pane, look_pane(request({ visuals: state.picked, ff: gridFf(), edit: (state.theme && !state.theme.page && state.theme) || undefined })));
}

// The Page panel, beside the page tabs: the insight's look, and this page's own settings.
function paintPagePanel() {
  const pop = app().querySelector('#page-pop');
  if (!pop || !state.opened) return;
  pop.hidden = !state.pageOpen;
  app().querySelector('[data-tool="page"]').setAttribute('aria-expanded', String(state.pageOpen));
  if (state.pageOpen) paintLook(pop, page_pane(request({ page: state.page, edit: (state.theme && state.theme.page && state.theme) || undefined })));
}
function pagePop(open) {
  if (state.pageOpen === open) return;
  state.pageOpen = open;
  if (!open && state.theme && state.theme.page) state.theme = null;
  paintPagePanel();
}

function paintPicked() {
  for (const c of app().querySelectorAll('.canvas .pr-insight-card')) {
    const on = !state.preview && state.picked.includes(c.dataset.visual);
    c.classList.toggle('selected', on);
    // One visual selected has a corner to resize it by.
    const corner = c.querySelector(':scope > .rsz');
    const wants = on && state.picked.length === 1 && !state.opened.readOnly;
    if (wants && !corner) {
      const i = document.createElement('i');
      i.className = 'rsz';
      i.setAttribute('aria-hidden', 'true');
      c.append(i);
    } else if (!wants && corner) {
      corner.remove();
    }
    // Round corners cut the card's own: the handle sits where the curve passes, so it can be held.
    const handle = c.querySelector(':scope > .rsz');
    if (handle) {
      const cut = `${Math.round((parseFloat(getComputedStyle(c).borderBottomRightRadius) || 0) * 0.29)}px`;
      handle.style.right = cut;
      handle.style.bottom = cut;
    }
  }
}

function pick(visuals) {
  // Left for a new visual, the cards stay on the query of the one that was selected.
  if (!visuals.length && state.selected && !state.draft) state.query = shownQuery();
  state.picked = visuals;
  state.theme = null;
  app().classList.toggle('is-new', !visuals.length);
  paintPicked();
  paintFormat();
  paintQueries();
}

// The visual selected alone; its query is the one open.
function select(visual) {
  pick(visual ? [visual] : []);
}

function formatChange(el) {
  const value = el.type === 'checkbox' ? String(el.checked) : (el.dataset.value !== undefined ? el.dataset.value : el.value);
  return formatSend({ visual: el.closest('.page-look') ? '' : state.selected, what: el.dataset.change, value, slot: el.dataset.slot || '', from: '' });
}

// One change in the cards: `what` = `value`, in place or well `slot`, a chip leaving place `from` (T53). With several visuals
// selected only their style changes.
function formatSend(asked) {
  if (asked.visual && state.picked.length > 1) { status(state.canvas?.manyHint || '', true); return Promise.resolve(); }
  return inTurn(() => writeFormat(asked));
}

async function writeFormat(asked) {
  let changedBy;
  try {
    changedBy = JSON.parse(format_change(request(Object.assign({ query: shownQuery() || '', draft: state.draft || undefined }, asked))));
  } catch (e) {
    status(String(e), true);
    paintFormat(); // the picker shows what the draft still holds
    return;
  }
  if (changedBy.draft) {
    // The new visual's: nothing is written until its kind is chosen.
    state.draft = changedBy.draft;
    paint();
    status(changedBy.message);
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

// ── the Styles tab and the Page panel (spec 125) ──────────────────────────────────────────────────
// Every change is made by the Studio's Rust (look.rs) and is one patch of the draft, so one undo, however many visuals
// are selected. A slider or a color shows on the canvas while it moves, and is written when it is let go.

const lookValue = (el) => {
  if (el.dataset.value !== undefined) return el.dataset.value;
  if (el.type === 'checkbox') return el.checked ? el.dataset.on : el.dataset.off;
  return el.value;
};

function lookSend(make, arg, play) {
  const asked = Object.assign({ visuals: state.picked, ff: gridFf() }, arg);

  return inTurn(() => writeLook(make, asked, play));
}

// The panes of the look, as the draft is.
const paintLooks = () => { paintStyle(); paintPagePanel(); };
const LOOKS = '.pane.style, .page-look';
// What a control of the look changes: the visuals selected, or, in the Page panel, the insight.
const dressed = (el) => (el.closest('.page-look') ? [] : state.picked);

async function writeLook(make, arg, play) {
  let made;
  try {
    made = JSON.parse(make(request(arg)));
  } catch (e) {
    status(String(e), true);
    paintLooks();
    relook();
    return false;
  }
  if (!made.patch.length) {
    if (arg.edit) state.theme = null; // saved as it was
    paintLooks();
    return true;
  }
  try {
    const answer = await call('api/patch', { id: state.id, patch: made.patch });
    state.opened = answer;
    state.undo = answer.undo || 0;
    state.redo = answer.redo || 0;
    if (arg.edit) state.theme = null;
    paint();
    if (!relook()) await drawCanvas();
    const errors = answer.errors || [];
    status(errors.length ? errors.join(' · ') : made.message, errors.length > 0);
    if (play) playEntrance(arg.visuals);
    return true;
  } catch (e) {
    status(e.message, true);
    paintLooks();
    relook();
    return false;
  }
}

// The entrance of `visuals`, or of the whole page, as a reader sees it.
function playEntrance(visuals) {
  if (!state.holder || !state.sk) return;
  state.sk.cards.filter((c) => !visuals.length || visuals.includes(c.visual)).forEach((c, i) => {
    const card = cardOf(state.holder, c.visual);
    if (!card) return;
    prEnter(card, i);
    const answer = state.answers.get(c.visual);
    if (answer) grow(state.holder, c.visual, answer);
  });
}

// A slider or a color picker being moved: the canvas shows it, nothing is written. One picture a frame at most.
let trying = 0;
document.addEventListener('input', (ev) => {
  const el = ev.target;
  if (!el.closest || !el.closest(LOOKS)) return;
  if (el.dataset.css) {
    const says = el.closest('.look').querySelector('.css-says');
    state.theme[el.dataset.css === 'name' ? 'name' : 'css'] = el.value;
    if (el.dataset.css === 'text' && says) says.outerHTML = theme_check(state.lang, el.value);
    return;
  }
  if (!el.dataset.look || !['range', 'color'].includes(el.type)) return;
  const shown = el.closest('label')?.querySelector('output');
  if (shown) shown.textContent = el.dataset.unit === '%' ? `${Math.round(el.value * 100)}%` : `${el.value}${el.dataset.unit}`;
  if (trying) return;
  trying = requestAnimationFrame(() => {
    trying = 0;
    if (!el.isConnected) return;
    try {
      const { patch } = JSON.parse(look_change(request({ visuals: dressed(el), what: el.dataset.look, value: lookValue(el) })));
      const opened = structuredClone(state.opened);
      for (const op of patch) applyOp(opened.insight, op);
      relook(JSON.parse(canvas_doc(JSON.stringify({ lang: state.lang, opened, catalog: state.catalog }))).doc);
    } catch (e) { /* what cannot be shown yet is said when it is let go */ }
  });
});

// One operation of the Studio's own patches (`add` or `remove` of an object's member, `test`), on a copy to show.
function applyOp(doc, op) {
  if (op.op === 'test') return;
  const keys = op.path.split('/').slice(1);
  const last = keys.pop();
  const at = keys.reduce((o, k) => o[k], doc);
  if (op.op === 'remove') delete at[last];
  else at[last] = op.value;
}

document.addEventListener('change', async (ev) => {
  const el = ev.target;
  if (!el.closest || !el.closest(LOOKS)) return;
  if (el.dataset.look) {
    const what = el.dataset.look;
    lookSend(look_change, { visuals: dressed(el), what, value: lookValue(el) }, ['enter', 'enterMs', 'ease', 'stagger'].includes(what));
  } else if (el.dataset.place) {
    lookSend(look_place, { visual: state.selected, what: el.dataset.place, value: el.type === 'checkbox' ? String(el.checked) : el.value });
  } else if (el.dataset.act === 'import-css' && el.files[0]) {
    const file = el.files[0];
    if (file.size > 64 * 1024) { status(`${file.name}: > 64 KB`, true); return; }
    const css = await file.text();
    state.theme = Object.assign(JSON.parse(theme_open(request({}))), { name: file.name.replace(/\.css$/i, '').slice(0, 40), css, page: !!el.closest('.page-look') });
    paintLooks();
  } else if (el.dataset.act === 'import-svg' && el.files[0]) {
    const file = el.files[0];
    if (file.size > 512 * 1024) { status(`${file.name}: > 512 KB`, true); return; }
    lookSend(look_change, { visuals: dressed(el), what: 'canvas.file', value: JSON.stringify({ name: file.name, svg: await file.text() }) });
  }
});

document.addEventListener('click', (ev) => {
  const b = ev.target.closest && ev.target.closest('.pane.style button, .page-look button');
  if (!b) return;
  const page = !!b.closest('.page-look');
  if (b.dataset.look !== undefined) {
    const theme = b.dataset.look === 'theme';
    lookSend(look_change, { visuals: dressed(b), what: b.dataset.look, value: b.dataset.value || '' }, theme);
  } else if (b.dataset.place) {
    lookSend(look_place, { visual: state.selected, what: b.dataset.place, value: '' });
  }
  const act = b.dataset.act;
  if (act === 'play') playEntrance(dressed(b));
  if (act === 'save-as' || act === 'new-css' || act === 'edit-css') {
    const host = b.closest(LOOKS);
    state.theme = Object.assign(JSON.parse(theme_open(request({ name: b.dataset.name || '', visual: page ? '' : state.selected, save: act === 'save-as' }))), { page });
    paintLooks();
    host.scrollTop = 0;
    host.querySelector('[data-css="name"]').focus();
  }
  if (act === 'cancel-css') { state.theme = null; paintLooks(); }
  if (act === 'save-css') lookSend(theme_save, { visuals: dressed(b), edit: state.theme }, true);
  if (act === 'delete-css') lookSend(theme_delete, { name: b.dataset.name });
});

// ── moving and resizing on the canvas (spec 125 R2) ───────────────────────────
// A card is dragged by any part of it, and resized by its corner. On the grid it goes from cell to cell, and what it
// lands on moves down; off the grid it goes where it is let go. The arrow keys do the same, with Shift to resize.

const GAP = 8;
const ROW = 64;

function placeOf(visual) {
  return state.sk && state.sk.cards.find((c) => c.visual === visual);
}

// The card's place after `dx`, `dy` pixels: moved, or resized.
function movedTo(c, dx, dy, resize) {
  const page = state.holder.firstElementChild;
  const wide = page.clientWidth;
  const f = c.free;
  if (f) {
    const px = (dx / (wide + 4)) * 100;
    return resize
      ? { x: f.x, y: f.y, w: Math.min(100 - f.x, Math.max(4, f.w + px)), h: Math.max(24, f.h + dy) }
      : { x: Math.min(100 - f.w, Math.max(0, f.x + px)), y: Math.max(0, f.y + dy), w: f.w, h: f.h };
  }
  const cols = state.sk.columns;
  const [mx, my] = [Math.round(dx / ((wide - 8 + state.gap) / cols)), Math.round(dy / (ROW + state.gap))];
  return resize
    ? { x: c.x, y: c.y, w: Math.min(cols - c.x, Math.max(1, c.w + mx)), h: Math.max(1, c.h + my) }
    : { x: Math.min(cols - c.w, Math.max(0, c.x + mx)), y: Math.max(0, c.y + my), w: c.w, h: c.h };
}

document.addEventListener('pointerdown', (ev) => {
  state.suppressClick = false;
  if (state.preview || ev.button !== 0 || !state.opened || state.opened.readOnly || ev.shiftKey || ev.metaKey || ev.ctrlKey) return;
  // A 3D chart is turned by dragging it: its card is moved by its title.
  if (ev.target.closest && ev.target.closest('svg.pr-iv-bar3d')) return;
  const card = ev.target.closest && ev.target.closest('.canvas .pr-insight-card');
  const c = card && placeOf(card.dataset.visual);
  if (!c) return;
  state.gap = parseFloat(getComputedStyle(state.holder.firstElementChild).rowGap) || GAP;
  state.grab = { card, c, x: ev.clientX, y: ev.clientY, resize: ev.target.classList.contains('rsz'), id: ev.pointerId };
});
document.addEventListener('pointermove', (ev) => {
  const g = state.grab;
  if (!g) return;
  const [dx, dy] = [ev.clientX - g.x, ev.clientY - g.y];
  if (!state.moving) {
    if (Math.hypot(dx, dy) < 5) return;
    state.moving = g;
    if (state.selected !== g.c.visual || state.picked.length > 1) select(g.c.visual);
    g.card.classList.add('moving');
    g.card.setPointerCapture(g.id);
  }
  g.to = movedTo(g.c, dx, dy, g.resize);
  prPlace(g.card, g.c.free ? { free: Object.assign({}, g.c.free, g.to) } : g.to);
});
function endMove(ev) {
  const g = state.grab;
  const moving = state.moving;
  state.grab = null;
  state.moving = null;
  if (!moving) return;
  g.card.classList.remove('moving');
  state.suppressClick = true;
  setTimeout(() => { state.suppressClick = false; }, 0); // no click follows a drag let go elsewhere
  if (ev.type === 'pointercancel') { relook(); return; }
  // A drag begun before this one is kept starts from here.
  const c = placeOf(g.c.visual);
  if (c) Object.assign(c.free || c, g.to);
  lookSend(look_place, { visual: g.c.visual, what: 'rect', value: JSON.stringify(g.to) });
}
document.addEventListener('pointerup', endMove);
document.addEventListener('pointercancel', endMove);

async function nudge(key, resize) {
  // A key held down waits for its last step to be kept.
  if (!placeOf(state.selected) || state.opened.readOnly || state.nudging) return;
  const asked = { visuals: state.picked, ff: gridFf(), visual: state.selected, what: 'rect' };
  state.nudging = true;
  // Worked out in its turn, from where the change before it left the card.
  const step = async () => {
    const c = placeOf(asked.visual);
    return c && writeLook(look_place, Object.assign(asked, { value: JSON.stringify(nudged(c, key, resize)) }));
  };
  try { await inTurn(step); } finally { state.nudging = false; }
}

// The card's place after one step of an arrow key.
function nudged(c, key, resize) {
  const [dx, dy] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[key];
  const f = c.free;
  const at = f || c;
  const step = f ? [100 / (state.holder.firstElementChild.clientWidth / 4), 4] : [1, 1];
  const to = { x: at.x, y: at.y, w: at.w, h: at.h };
  const wide = f ? 100 : state.sk.columns;
  const least = f ? [4, 24] : [1, 1];
  if (resize) {
    to.w = Math.min(wide - to.x, Math.max(least[0], to.w + dx * step[0]));
    to.h = Math.max(least[1], to.h + dy * step[1]);
  } else {
    to.x = Math.min(wide - to.w, Math.max(0, to.x + dx * step[0]));
    to.y = Math.max(0, to.y + dy * step[1]);
  }
  return to;
}

// ── the band designer (spec 117 §12.3, T79) ──────────────────────────────────
// A paper report page is designed as its bands, one under the other at true size, each element drawn as the sheet prints
// it (paper.rs). Every change is made by the Studio's Rust (paper_edit.rs) and is one patch of the draft, so one undo.

const pageOpen = () => (state.opened?.insight.pages || []).find((p) => p.id === state.page);
const paperPage = () => { const p = pageOpen(); return p && p.paper ? p : null; };
const designingPaper = () => !state.preview && !!paperPage();
const paperArg = (extra) => request(Object.assign({ page: state.page, picked: state.paper.picked, band: state.paper.band }, extra || {}));

function paintPaper() {
  let v;
  try { v = JSON.parse(paper_view(paperArg())); } catch (e) { status(String(e), true); return; }
  // What is selected may be gone after an undo.
  const bands = paperPage().paper.bands || [];
  state.paper.picked = state.paper.picked.filter((id) => bands.some((b) => (b.elements || []).some((e) => e.id === id)));
  if (state.paper.band !== null && state.paper.band >= bands.length) state.paper.band = null;
  if (state.holder) state.holder.innerHTML = v.surface; // the Studio's markup: every text in it is escaped
  // The elements in the first card, what is selected in the second.
  const rail = app().querySelector('.pane.queries');
  if (rail) redraw(rail, rail, v.rail);
  const body = app().querySelector('.pane.format .fmt-body');
  if (body) redraw(body, body.parentElement, v.inspector);
}

function pickPaper(picked, band) {
  state.paper = { picked, band: band === undefined ? null : band };
  paintPaper();
}

// `value` may be a function: worked out in its turn, from the page as the change before it left it.
function paperSend(what, value, i) {
  const asked = { page: state.page, picked: state.paper.picked, band: state.paper.band, what, value: value || '', i: i || '' };
  return inTurn(async () => {
    if (typeof value === 'function') asked.value = value(state.opened.insight.pages.find((p) => p.id === asked.page));
    return writePaper(asked);
  });
}

async function writePaper(asked) {
  let made;
  try {
    made = JSON.parse(paper_change(paperArg(asked)));
  } catch (e) {
    status(String(e), true);
    paintFormat(); // the setting shows what the draft still holds
    return false;
  }
  try {
    const answer = await call('api/patch', { id: state.id, patch: made.patch });
    state.paper = { picked: made.picked, band: made.band };
    changed(answer);
    if (!(answer.errors || []).length) status(made.message);
    return true;
  } catch (e) {
    status(e.message, true);
    paintFormat();
    return false;
  }
}

function copyElements() {
  const c = JSON.parse(paper_copy(paperArg()));
  toClipboard(c.clip);
  return c.copied;
}

async function removeElements(cut) {
  if (cut) copyElements();
  await paperSend('remove');
}

// The canvas's keys, on the elements selected. True when the key was one of them.
function paperKey(ev, mod, key) {
  if (!designingPaper() || state.data || state.sources) return false;
  const some = state.paper.picked.length > 0;
  const el = ev.target.closest && ev.target.closest('.bands [data-el]');
  const step = { ArrowLeft: [-2, 0], ArrowRight: [2, 0], ArrowUp: [0, -2], ArrowDown: [0, 2] }[ev.key];
  if (!mod && el && (ev.key === 'Enter' || ev.key === ' ')) pickPaper([el.dataset.el]);
  else if (!mod && some && (ev.key === 'Delete' || ev.key === 'Backspace')) removeElements(false);
  else if (mod && !ev.shiftKey && key === 'x' && some) removeElements(true);
  else if (mod && !ev.shiftKey && key === 'c' && some && !String(getSelection()).trim()) status(copyElements());
  else if (mod && !ev.shiftKey && key === 'a') pickPaper((paperPage().paper.bands || []).flatMap((b) => (b.elements || []).map((e) => e.id)));
  else if (!mod && step && some && (ev.target === document.body || ev.target.closest('.canvas'))) {
    const by = ev.shiftKey ? 4 : 1;
    // A key held down waits for its last step to be kept.
    if (!state.nudging) {
      state.nudging = true;
      paperSend('nudge', JSON.stringify({ dx: step[0] * by, dy: step[1] * by })).finally(() => { state.nudging = false; });
    }
  } else return false;
  ev.preventDefault();
  return true;
}

// Dragging an element, its corner, or a band's lower edge. The drawing follows the pointer; the draft changes when it is
// let go. A press without a drag selects.
document.addEventListener('pointerdown', (ev) => {
  const svg = ev.button === 0 && designingPaper() && ev.target.closest && ev.target.closest('.canvas svg.bands');
  if (!svg) return;
  const el = ev.target.closest('[data-el]');
  const edge = ev.target.closest('[data-edge]');
  const band = ev.target.closest('[data-band]');
  if (el) {
    const id = el.dataset.el;
    const { picked } = state.paper;
    const many = ev.shiftKey || ev.metaKey || ev.ctrlKey;
    if (many) return pickPaper(picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]);
    // One of several selected keeps the others, to move them together; it leads.
    pickPaper(picked.includes(id) ? [...picked.filter((p) => p !== id), id] : [id]);
  } else if (band) {
    pickPaper([], Number(band.dataset.band));
  }
  if (state.opened.readOnly || (!el && !edge)) return;
  // The surface was drawn again: the new one takes the pointer.
  const now = app().querySelector('.canvas svg.bands');
  const from = svgPoint(now, ev);
  state.pdrag = { svg: now, from, kind: el ? (ev.target.closest('[data-corner]') ? 'resize' : 'move') : 'edge', band: edge ? edge.dataset.edge : '', by: null };
  now.setPointerCapture(ev.pointerId);
  ev.preventDefault();
});
document.addEventListener('pointermove', (ev) => {
  const d = state.pdrag;
  if (!d) return;
  if (!d.svg.isConnected) {
    // The answer to an earlier change drew the surface again: the drag goes on, on the new one.
    const now = app().querySelector('.canvas svg.bands');
    if (!now) return;
    Object.assign(d, { svg: now, w: undefined, h: undefined, y: undefined });
  }
  const p = svgPoint(d.svg, ev);
  const [dx, dy] = [p.x - d.from.x, p.y - d.from.y];
  if (!d.by && Math.hypot(dx, dy) < 4) return;
  d.by = { dx, dy };
  d.svg.querySelector('[data-corner]')?.remove(); // back when the change is kept
  if (d.kind === 'move') {
    for (const g of d.svg.querySelectorAll('.el.on')) {
      if (!g.dataset.at) g.dataset.at = g.getAttribute('transform');
      g.setAttribute('transform', `${g.dataset.at} translate(${dx} ${dy})`);
      // Drawn over the bands under it, so it stays in sight there.
      if (g.parentNode !== d.svg) d.svg.append(g);
    }
  } else if (d.kind === 'resize') {
    const frame = d.svg.querySelector('.el.on .frame');
    if (!frame) return;
    if (!d.w) [d.w, d.h] = [Number(frame.getAttribute('width')), Number(frame.getAttribute('height'))];
    frame.setAttribute('width', Math.max(1, d.w + dx));
    frame.setAttribute('height', Math.max(1, d.h + dy));
  } else {
    const line = d.svg.querySelector(`[data-edge="${d.band}"]`);
    if (d.y === undefined) d.y = Number(line.getAttribute('y'));
    line.classList.add('held');
    line.setAttribute('y', d.y + dy);
  }
});
function endPaperDrag(ev) {
  const d = state.pdrag;
  state.pdrag = null;
  if (!d || !d.by) return;
  if (ev.type === 'pointercancel') return paintPaper();
  if (d.kind !== 'edge') return paperSend(d.kind, JSON.stringify(d.by));
  paperSend('band_height', (page) => String(Math.max(0, (page?.paper?.bands?.[Number(d.band)]?.height || 0) + d.by.dy)), d.band);
}
document.addEventListener('pointerup', endPaperDrag);
document.addEventListener('pointercancel', endPaperDrag);

// The rail's elements and fields: a click puts one in the selected band, a drag where it is dropped.
const PAPER = 'application/x-prc-paper';
const paperKind = (b) => (b.dataset.pfield ? { kind: 'field', field: b.dataset.pfield } : { kind: b.dataset.pel });
document.addEventListener('dragstart', (ev) => {
  const b = ev.target.closest && ev.target.closest('.prail [data-pel][draggable="true"]');
  if (!b) return;
  ev.dataTransfer.setData(PAPER, JSON.stringify(paperKind(b)));
  ev.dataTransfer.effectAllowed = 'copy';
});
document.addEventListener('dragover', (ev) => {
  if (ev.target.closest && ev.target.closest('.canvas svg.bands') && ev.dataTransfer.types.includes(PAPER)) ev.preventDefault();
});
document.addEventListener('drop', (ev) => {
  const svg = ev.target.closest && ev.target.closest('.canvas svg.bands');
  const text = ev.dataTransfer.getData(PAPER);
  if (!svg || !text) return;
  ev.preventDefault();
  paperSend('add', JSON.stringify(Object.assign(JSON.parse(text), svgPoint(svg, ev))));
});
document.addEventListener('click', (ev) => {
  const b = ev.target.closest && ev.target.closest('button');
  if (!b || !app().contains(b)) return;
  if (b.dataset.pel) paperSend('add', JSON.stringify(paperKind(b)));
  else if (b.dataset.pband) pickPaper([], Number(b.dataset.pband));
  else if (b.dataset.pp) paperSend(b.dataset.pp, b.dataset.value || '', b.dataset.i);
});
document.addEventListener('change', async (ev) => {
  const el = ev.target;
  if (el.dataset?.pp) return paperSend(el.dataset.pp, el.type === 'checkbox' ? String(el.checked) : el.value, el.dataset.i);
  const file = el.dataset?.ppicture && el.files[0];
  if (!file) return;
  const data = await new Promise((done) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result));
    r.onerror = () => done('');
    r.readAsDataURL(file);
  });
  paperSend('picture', JSON.stringify({ name: file.name.replace(/\.[^.]*$/, ''), data }));
});

// ── pages: another one shown, one added ──────────────────────────────────────

function goToPage(id) {
  state.page = id;
  state.picked = [];
  state.paper = { picked: [], band: null };
  paint();
  drawCanvas();
}

function addPagePop(open) {
  const b = app().querySelector('[data-tool="addpage"]');
  const pop = app().querySelector('#addpage-pop');
  if (!b || !pop) return;
  b.setAttribute('aria-expanded', String(open));
  pop.hidden = !open;
}

function addPage(kind) {
  addPagePop(false);
  return inTurn(() => writePage(kind));
}

async function writePage(kind) {
  try {
    const made = JSON.parse(page_add(request({ kind, query: shownQuery() || '' })));
    const answer = await call('api/patch', { id: state.id, patch: made.patch });
    state.page = made.page;
    state.picked = [];
    state.paper = { picked: [], band: null };
    changed(answer);
    if (!(answer.errors || []).length) status(made.message);
  } catch (e) {
    status(String((e && e.message) || e), true);
  }
}

// The Data card: the query of the visual worked on is open, its fields under the queries (T47).
function paintQueries() {
  const pane = app().querySelector('.pane.queries');
  if (pane && state.opened && !designingPaper()) redraw(pane, pane, queries_pane(worked()));
}

function paint() {
  paintQueries();
  paintFormat();
  paintTabs();
  const u = app().querySelector('[data-action="undo"]');
  const r = app().querySelector('[data-action="redo"]');
  if (u) u.disabled = (state.data ? (state.flow?.undo || 0) : state.undo) === 0;
  if (r) r.disabled = (state.data ? (state.flow?.redo || 0) : state.redo) === 0;
}

// A table's first rows, read by the IDE once per table and kept for the session.
async function loadSample(table) {
  state.samples[table] = null; // being read
  try {
    state.samples[table] = await call('api/sample?table=' + encodeURIComponent(table));
  } catch (e) {
    state.samples[table] = { error: e.message };
  }
  paintSources();
}

// A query chosen in the Data card: a new visual starts on it. The fields chosen of another query go with that query.
function showQuery(id) {
  const from = state.selected;
  if (from && shownQuery() === id) return; // the selected visual's own
  if (!state.draft || state.draft.query !== id) state.draft = null;
  state.picked = [];
  state.query = id;
  state.theme = null;
  paintPicked();
  paint();
  const q = (state.opened.insight.queries || []).find((x) => x.id === id);
  status(from && q && state.canvas ? state.canvas.newOn.replace('{}', q.name) : '');
}

// The next visual: none selected, no field chosen yet, the Data card open to choose them.
function newVisual() {
  state.draft = null;
  select('');
  if (!state.panes.data.shown) {
    state.panes.data.shown = true;
    savePanes();
    drawCanvas();
  }
  paint();
  app().querySelector('.pane.queries .fld, .pane.queries .query')?.focus();
}

// The query an open card reads, in the Queries step.
function openInStep(name) {
  enterStep('data', name);
}

// The query open in the Data card: the selected visual's, else the one chosen there; none is the first.
function shownQuery() {
  if (state.selected && state.opened) {
    for (const p of state.opened.insight.pages || []) {
      const v = (p.visuals || []).find((x) => x.id === state.selected);
      if (v) return v.query;
    }
  }
  const rows = paperPage()?.paper.rows;
  if (rows && rows.query) return rows.query;
  return state.query;
}

// The steps (spec 124 T5): `sources` (1 Sources), `data` (2 Queries, the prep flows), `design` (3 Design), `preview`.
function enterStep(mode, query) {
  state.sources = mode === 'sources';
  state.data = mode === 'data';
  state.preview = mode === 'preview';
  if (state.preview || state.data || state.sources) select('');
  paintTabs();
  if (state.data) openData(query);
  else if (state.sources) { markFlow(''); paintSources(); }
  else { markFlow(''); paint(); drawCanvas(); } // the canvas is wider without the cards
}

// The Sources step: the data sources, the columns of the one selected, and its first rows as the IDE reads them.
function paintSources() {
  const host = app().querySelector('.shost');
  if (!host || !state.sources || !state.opened) return;
  const sample = state.stable ? state.samples[state.stable] : null;
  // The lists keep their place, and the control that had the focus has it again, across the repaint.
  const scrolls = ['.sleft', '.splaces', '.stables'].map((q) => [q, host.querySelector(q)?.scrollTop || 0]);
  const focused = host.contains(document.activeElement) ? sourceKey(document.activeElement) : '';
  host.innerHTML = sources_stage(request({ table: state.stable, sample: sample || null, adding: state.adding }));
  for (const [q, top] of scrolls) { const e = host.querySelector(q); if (e) e.scrollTop = top; }
  if (focused) host.querySelector(focused)?.focus();
}

// A selector for a control of the Sources step, by what it stands for.
function sourceKey(e) {
  if (e.dataset.place !== undefined) return `[data-place-kind="${e.dataset.placeKind}"][data-place="${CSS.escape(e.dataset.place)}"]`;
  for (const [k, a] of [['sourceTable', 'source-table'], ['tick', 'tick'], ['look', 'look'], ['sourceact', 'sourceact'], ['csv', 'csv']]) {
    if (e.dataset[k] !== undefined) return `[data-${a}="${CSS.escape(e.dataset[k])}"]`;
  }
  return '';
}

// Add data source (T6): the IDE lists the connections and files, reads the tables and writes the sources. Each
// answer is taken only while it is still the last one asked for.
async function addingCall(work, take) {
  const a = state.adding;
  if (!a) return;
  const n = ++state.addwork;
  Object.assign(a, { busy: true, error: '', problems: [] });
  paintSources();
  let answer = null;
  try { answer = await work(); } catch (e) { if (n === state.addwork) a.error = e.message; }
  if (n !== state.addwork || state.adding !== a) return;
  a.busy = false;
  if (answer) take(answer, a);
  paintSources();
}

function openAdding() {
  state.adding = { places: {}, kind: '', name: '', tables: [], ticked: [], table: '', look: null, delimiter: ',', header: true, path: '', busy: false, error: '', problems: [] };
  addingCall(() => call('api/places'), (places, a) => { a.places = places; });
}

const addingPlace = (a, extra) => Object.assign({ kind: a.kind, name: a.name, delimiter: a.delimiter, header: a.header, path: a.path }, extra || {});

function choosePlace(kind, name) {
  Object.assign(state.adding, { kind, name, tables: [], ticked: [], table: '', look: null, path: '', error: '', problems: [] });
  // A service or a store is asked once the person has said what: the path is theirs to give.
  if (kind === 'rest' || kind === 's3') { paintSources(); app().querySelector('.shost [data-csv="path"]')?.focus(); return; }
  readTables();
}

// The tables of the place chosen, the first one looked at.
function readTables() {
  const { kind } = state.adding;
  Object.assign(state.adding, { tables: [], ticked: [], table: '', look: null });
  addingCall(() => call('api/source/tables', addingPlace(state.adding)), (answer, a) => {
    a.tables = answer.tables;
    // The one table of a file or a program, ticked unless a source reads it already.
    if (kind !== 'sql' && a.tables.length === 1) a.ticked = a.tables.filter((t) => !t.readBy).map((t) => t.name);
    const first = a.tables.find((t) => !t.readBy) || a.tables[0];
    if (first) lookAt(first.name);
  });
}

function lookAt(table) {
  Object.assign(state.adding, { table, look: null });
  addingCall(() => call('api/source/look', addingPlace(state.adding, { table })), (look, a) => { a.look = look; });
}

async function addSources() {
  await addingCall(async () => {
    const answer = await call('api/source/add', addingPlace(state.adding, { tables: state.adding.ticked }));
    if (answer.added.length) state.catalog = await call('api/catalog?id=' + encodeURIComponent(state.id));
    return answer;
  }, (answer, a) => {
    if (answer.added.length) state.stable = answer.added[0].table;
    if (!answer.problems.length) { state.adding = null; loadSample(state.stable); return; }
    // What was written stays written; the rest stays ticked, with why.
    const by = Object.fromEntries(answer.added.map((d) => [d.from, d.name]));
    for (const t of a.tables) if (by[t.name]) t.readBy = by[t.name];
    a.ticked = a.ticked.filter((n) => !by[n]);
    a.problems = answer.problems;
  });
}

// The step's line and what the next step needs, for the Queries step's stage.
function stepHint(step) {
  if (!state.opened) return '';
  try { const h = JSON.parse(step_hint(request({ step }))); return h.needs ? `${h.hint} ${h.needs}` : h.hint; } catch (e) { return ''; }
}

// The Visuals card's tabs: which is on, which pane shows; and what the page is showing.
function paintTabs() {
  for (const b of app().querySelectorAll('[data-itab]')) {
    const me = b.dataset.itab === state.tab;
    b.classList.toggle('on', me);
    b.setAttribute('aria-selected', String(me));
  }
  for (const p of app().querySelectorAll('[data-card="visuals"] .pane')) p.hidden = p.dataset.pane !== state.tab;
  app().classList.toggle('is-new', !state.picked.length);
  app().classList.toggle('is-paper', designingPaper());
  app().classList.toggle('is-preview', state.preview);
  app().classList.toggle('is-data', state.data || state.sources);
  const fhost = app().querySelector('.fhost');
  if (fhost) fhost.hidden = !state.data;
  const shost = app().querySelector('.shost');
  if (shost) shost.hidden = !state.sources;
  paintPanes();
  const mode = state.sources ? 'sources' : state.data ? 'data' : state.preview ? 'preview' : 'design';
  for (const b of app().querySelectorAll('[data-mode]')) {
    const me = b.dataset.mode === mode;
    b.classList.toggle('on', me);
    b.setAttribute('aria-pressed', String(me));
  }
}

function changed(answer) {
  state.opened = answer;
  state.undo = answer.undo || 0;
  state.redo = answer.redo || 0;
  paint();
  drawCanvas();
  status((answer.errors || []).join(' · '), (answer.errors || []).length > 0);
  if (answer.state && !app().querySelector('header .st-' + answer.state)) freshState();
}

// The title bar's badges and the state icon's words as the insight now is: a change makes a published one Edited, and
// publishing makes it Published.
async function freshState() {
  const id = state.id;
  try {
    const res = await fetch('api/session?insight=' + encodeURIComponent(id), { cache: 'no-store' });
    if (!res.ok || state.id !== id) return;
    const next = document.createElement('template');
    next.innerHTML = shell(await res.text());
    const from = next.content.querySelector('header'), to = app().querySelector('header');
    if (state.id !== id || !from.querySelector('.st')) return;
    for (const old of to.querySelectorAll(':scope > .st')) old.remove();
    to.querySelector(':scope > .name').after(...from.querySelectorAll(':scope > .st'));
    const icon = to.querySelector('[data-tool="state"]'), now = from.querySelector('[data-tool="state"]');
    icon.className = now.className;
    icon.title = now.title;
    icon.setAttribute('aria-label', now.title);
    to.querySelector('#tool-state-pop').textContent = now.title;
  } catch (e) { /* the next change or a reload shows it */ }
}

async function draw() {
  await ready;
  const hash = new URLSearchParams(location.hash.slice(1));
  state.id = hash.get('insight') || '';
  // A flow in the address (spec 118 R11): the Data mode starts on it, with or without an insight.
  const asked = new URLSearchParams();
  if (state.id) asked.set('insight', state.id);
  if (hash.get('flow')) asked.set('flow', hash.get('flow'));
  let session;
  try {
    const res = await fetch('api/session' + (asked.toString() ? '?' + asked : ''), { cache: 'no-store' });
    session = await res.text();
    if (!res.ok) { app().textContent = session; return; }
  } catch (e) {
    // The IDE that launched the Studio is gone (A3).
    app().textContent = 'Start Visual Insight Studio from the PowerRustCOBOL IDE.';
    return;
  }
  state.lang = lang(session);
  paintPanes();
  document.documentElement.lang = state.lang;
  try { app().innerHTML = shell(session); } catch (e) { app().textContent = String(e); return; }
  const s = JSON.parse(session);
  state.data = !!s.flow;
  if (state.data) { state.preview = false; state.flow = null; state.fsel = ''; state.fedge = ''; paintTabs(); }
  if (!s.insight) { if (s.flow) openData(s.flow); return; }
  try {
    const id = encodeURIComponent(state.id);
    [state.opened, state.catalog] = await Promise.all([call('api/insight?id=' + id), call('api/catalog?id=' + id)]);
    state.undo = state.opened.undo || 0;
    state.redo = state.opened.redo || 0;
    paint();
    drawCanvas();
    // The first step that has nothing yet (spec 124 R2), unless the address names a flow.
    if (s.flow) openData(s.flow);
    else enterStep(opening_step(request()));
  } catch (e) {
    status(e.message, true);
  }
}

function act(path, body) {
  return inTurn(async () => {
    try { changed(await call(path, body)); } catch (e) { status(e.message, true); }
  });
}

document.addEventListener('click', (ev) => {
  const chipX = ev.target.closest('.canvas .pr-insight-chip button[data-clear]');
  if (chipX && state.preview) return chipX.dataset.drill ? gesture('rise', { visual: chipX.dataset.drill, to: 0 }) : gesture('clear', { what: chipX.dataset.clear });
  const card = ev.target.closest('.canvas .pr-insight-card:not(.pr-insight-sheets)');
  if (card && state.preview) return previewClick(ev, card); // Preview: the page as its readers use it (T55)
  if (card) {
    if (state.suppressClick) { state.suppressClick = false; return; } // the click that ends a drag
    // Selecting a visual: the cards edit it (T36). With Shift, ⌘ or Ctrl it is added to the others, or taken out.
    const v = card.dataset.visual;
    if (ev.shiftKey || ev.metaKey || ev.ctrlKey) pick(state.picked.includes(v) ? state.picked.filter((p) => p !== v) : [...state.picked, v]);
    else select(v);
    return;
  }
  const t = ev.target.closest('button');
  if (!t && ev.target.closest('.canvas') && state.selected && !state.preview) {
    // A click on the page around the cards: nothing selected, so the cards are the new visual's.
    select('');
    return;
  }
  if (!t || !app().contains(t)) return;
  if (t.dataset.change && (t.classList.contains('reset') || t.classList.contains('fld') || t.classList.contains('chip-x'))) {
    // A reset, a field chosen or taken out in the Data card, a chip moved up or taken out of its well (T53).
    formatChange(t);
  } else if (t.dataset.itab) {
    state.tab = t.dataset.itab;
    paintTabs();
  } else if (t.dataset.mode) {
    enterStep(t.dataset.mode);
  } else if (t.dataset.toggle) {
    // One card, or all of them: hidden when one shows, shown when none does.
    const cards = t.dataset.toggle === 'all' ? CARDS : [t.dataset.toggle];
    const show = !cards.some((c) => state.panes[c].shown);
    for (const c of cards) state.panes[c].shown = show;
    savePanes();
    paintPanes();
    drawCanvas(); // the canvas is wider, or narrower
  } else if (t.classList.contains('query') && t.dataset.query) {
    showQuery(t.dataset.query);
  } else if (t.dataset.openQuery) {
    openInStep(t.dataset.openQuery);
  } else if (t.classList.contains('kind')) {
    // The selected visual shown another way, or a new one.
    if (state.selected) formatSend({ visual: state.selected, what: 'kind', value: t.dataset.kind, slot: '', from: '' });
    else addVisual(t.dataset.kind);
  } else if (t.dataset.action === 'new-visual') {
    newVisual();
  } else if (t.dataset.tool === 'ask') {
    askPop(t.getAttribute('aria-expanded') !== 'true');
  } else if (t.dataset.action === 'ask') {
    askForVisual();
  } else if (t.dataset.tool === 'page') {
    pagePop(!state.pageOpen);
  } else if (t.classList.contains('pg') && t.dataset.page) {
    goToPage(t.dataset.page);
  } else if (t.dataset.tool === 'addpage') {
    addPagePop(t.getAttribute('aria-expanded') !== 'true');
  } else if (t.dataset.addpage) {
    addPage(t.dataset.addpage);
  } else if (t.classList.contains('ff') && t.dataset.ff && !paperPage()) {
    state.ff = t.dataset.ff;
    drawCanvas();
  } else if ((t.dataset.action === 'undo' || t.dataset.action === 'redo') && state.data) {
    flowStep(t.dataset.action);
  } else if (t.dataset.action === 'undo' || t.dataset.action === 'redo') {
    act('api/' + t.dataset.action, { id: state.id });
  } else if (t.dataset.tool === 'state') {
    statePop(t.getAttribute('aria-expanded') !== 'true');
  } else if (t.dataset.tool === 'versions') {
    if (state.versions) closeVersions(); else openVersions();
  } else if (t.dataset.tool === 'publish') {
    if (state.publish) closePublish(); else openPublish();
  } else if (t.dataset.action === 'publish') {
    publish();
  }
});

// The state icon's popover (operator, 2026-12-14): the insight's state in words, open while its icon is lit. A click
// anywhere else, or Escape, closes it.
function statePop(open) {
  const b = app().querySelector('[data-tool="state"]');
  const pop = app().querySelector('#tool-state-pop');
  if (!b || !pop) return;
  b.setAttribute('aria-expanded', String(open));
  pop.hidden = !open;
}
document.addEventListener('click', (ev) => {
  if (!(ev.target.closest && ev.target.closest('.tool-at'))) { statePop(false); askPop(false); addPagePop(false); pagePop(false); }
}, true);
document.addEventListener('keydown', (ev) => {
  if (ev.key === 'Escape') { statePop(false); askPop(false); addPagePop(false); pagePop(false); closeVersions(); closePublish(); }
});

// The Versions panel (spec 117 M15): the published versions, and what differs between two of them, or one and the
// draft. It is read from the IDE each time it opens, so it shows a version published meanwhile.
function paintVersions() {
  const b = app().querySelector('[data-tool="versions"]');
  const pop = app().querySelector('#versions-pop');
  if (!b || !pop) return;
  b.setAttribute('aria-expanded', String(!!state.versions));
  pop.hidden = !state.versions;
  if (!state.versions) return;
  pop.innerHTML = versions_panel(JSON.stringify(Object.assign({ lang: state.lang }, state.versions)));
  placeUnder('#versions-pop');
}
// Under its button, and moved as far as it must be to stay on the screen: the title bar wraps, so the button may be
// near either edge.
function placeUnder(which) {
  const pop = app().querySelector(which);
  if (!pop || pop.hidden) return;
  const at = pop.parentElement.getBoundingClientRect();
  const left = Math.max(8, Math.min(at.left, document.documentElement.clientWidth - pop.offsetWidth - 8));
  pop.style.left = (left - at.left) + 'px';
}
window.addEventListener('resize', () => { placeUnder('#versions-pop'); placeUnder('#publish-pop'); });
function closeVersions() {
  if (!state.versions) return;
  state.versions = null;
  paintVersions();
}
async function openVersions() {
  const v = state.versions = { versions: [], from: '', to: '', differences: null, error: '' };
  try {
    v.versions = (await call('api/versions?id=' + encodeURIComponent(state.id))).versions;
    Object.assign(v, JSON.parse(versions_first(JSON.stringify(v))) || {});
  } catch (e) { v.error = e.message; }
  if (state.versions !== v) return; // closed, or opened again, meanwhile
  paintVersions();
  if (v.from) compareVersions(v.from, v.to);
}
async function compareVersions(from, to) {
  const v = state.versions;
  if (!v) return;
  Object.assign(v, { from, to, differences: null, error: '' });
  if (from !== to) {
    try {
      const answer = await call('api/compare?id=' + encodeURIComponent(state.id) + '&from=' + encodeURIComponent(from) + '&to=' + encodeURIComponent(to));
      if (state.versions !== v || v.from !== from || v.to !== to) return; // another comparison was asked for
      v.differences = answer.differences;
    } catch (e) {
      if (state.versions !== v || v.from !== from || v.to !== to) return;
      v.error = e.message;
    }
  } else {
    v.differences = [];
  }
  paintVersions();
}
document.addEventListener('change', (ev) => {
  const s = ev.target.closest && ev.target.closest('#versions-pop select[data-vside]');
  if (!s || !state.versions) return;
  const side = { from: state.versions.from, to: state.versions.to, [s.dataset.vside]: s.value };
  compareVersions(side.from, side.to).then(() => {
    const again = app().querySelector('#versions-pop select[data-vside="' + s.dataset.vside + '"]');
    if (again) again.focus(); // the panel was drawn again under the reader's keyboard
  });
});
document.addEventListener('click', (ev) => {
  if (!(ev.target.closest && ev.target.closest('#versions-pop, [data-tool="versions"]'))) closeVersions();
  // A button of the panel is gone from the page once the panel was drawn again: that click was on it all the same.
  if (ev.target.isConnected && !(ev.target.closest && ev.target.closest('#publish-pop, [data-tool="publish"]'))) closePublish();
}, true);

// The Publish panel (spec 117 §9.1): the IDE checks the draft and the project, then publishes, as its own Publish… does.
function paintPublish() {
  const b = app().querySelector('[data-tool="publish"]');
  const pop = app().querySelector('#publish-pop');
  if (!b || !pop) return;
  b.setAttribute('aria-expanded', String(!!state.publish));
  pop.hidden = !state.publish;
  if (!state.publish) return;
  pop.innerHTML = publish_panel(JSON.stringify(Object.assign({ lang: state.lang }, state.publish)));
  placeUnder('#publish-pop');
}
// While it publishes the panel stays, to say how it went.
function closePublish() {
  if (!state.publish || state.publish.busy) return;
  state.publish = null;
  paintPublish();
}
async function openPublish() {
  const p = state.publish = { checked: null, label: '', notes: '', reason: '', busy: false, done: null, error: '' };
  paintPublish();
  try {
    await changing; // what was changed last is in the draft first
    p.checked = await call('api/validate?id=' + encodeURIComponent(state.id));
  } catch (e) { p.error = e.message; }
  if (state.publish !== p) return; // closed, or opened again, meanwhile
  paintPublish();
  app().querySelector('#publish-pop [data-pub="label"]')?.focus();
}
async function publish() {
  const p = state.publish, id = state.id;
  if (!p || p.busy || !p.checked || p.checked.errors.length) return;
  Object.assign(p, { busy: true, error: '' });
  paintPublish();
  try {
    p.done = await inTurn(() => call('api/publish', { id, label: p.label, notes: p.notes, reason: p.reason }));
  } catch (e) { p.error = e.message; }
  p.busy = false;
  if (state.id !== id) return;
  paintPublish();
  if (!p.done) return;
  state.opened.state = p.done.state;
  freshState();
}
document.addEventListener('input', (ev) => {
  const field = ev.target.closest && ev.target.closest('#publish-pop [data-pub]');
  if (field && state.publish) state.publish[field.dataset.pub] = field.value;
});

// Dragging a tile onto the canvas always adds a visual, whatever is selected.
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

// ── field wells (T53): a field from the Data card, or a chip from its well, dragged onto a well ─────────
// The measures take every field: a dimension among them is counted (T54).
const FIELD = 'application/x-prc-field';
let dragging = null; // { field, kind, from }

function clearWells() {
  for (const w of app().querySelectorAll('.fmt .well')) w.classList.remove('over');
}

document.addEventListener('dragstart', (ev) => {
  const f = ev.target.closest && ev.target.closest('.card [data-field][draggable="true"]');
  if (!f) return;
  dragging = { field: f.dataset.field, kind: f.dataset.kind, from: f.dataset.from || '' };
  ev.dataTransfer.setData(FIELD, f.dataset.field);
  ev.dataTransfer.effectAllowed = 'move';
});
// On the filters' panel, a field from the Data card becomes a filter.
const onSide = (ev) => (dragging && !dragging.from && ev.target.closest && !state.opened?.readOnly ? ev.target.closest('.fside') : null);
document.addEventListener('dragover', (ev) => {
  if (!onSide(ev)) return;
  ev.preventDefault();
  ev.dataTransfer.dropEffect = 'move';
  fside().classList.add('over');
});
document.addEventListener('dragleave', (ev) => {
  if (ev.target.closest && ev.target.closest('.fside') && !fside().contains(ev.relatedTarget)) fside().classList.remove('over');
});
document.addEventListener('drop', (ev) => {
  if (!onSide(ev)) return;
  ev.preventDefault();
  const { field } = dragging;
  dragging = null;
  fside().classList.remove('over');
  filterPatch(filter_add, { field });
});
document.addEventListener('dragover', (ev) => {
  const w = ev.target.closest && ev.target.closest('.fmt .well');
  if (w && dragging && ev.dataTransfer.types.includes(FIELD)) {
    ev.preventDefault();
    ev.dataTransfer.dropEffect = 'move';
    w.classList.add('over');
  }
});
document.addEventListener('dragleave', (ev) => {
  const w = ev.target.closest && ev.target.closest('.fmt .well');
  if (w && !w.contains(ev.relatedTarget)) w.classList.remove('over');
});
document.addEventListener('drop', (ev) => {
  const w = ev.target.closest && ev.target.closest('.fmt .well');
  const d = dragging;
  if (!w || !d) return;
  ev.preventDefault();
  dragging = null;
  clearWells();
  const home = !d.from ? '' : d.from.startsWith('measure') ? 'measures' : d.from.startsWith('drill') ? 'drill' : 'dims';
  if (home === w.dataset.well) return; // dropped back where it was
  formatSend({ visual: state.selected, what: 'drop', value: d.field, slot: w.dataset.well, from: d.from });
});
document.addEventListener('dragend', () => {
  dragging = null;
  clearWells();
});

// A map of the insight's own, from a file with its regions' borders.
document.addEventListener('change', async (ev) => {
  const file = ev.target.dataset?.mapFile && ev.target.files[0];
  if (!file) return;
  const visual = state.selected;
  const large = file.size > Number(ev.target.dataset.mapFile);
  const text = large ? '' : await file.text();
  formatSend({ visual, what: 'map_file', value: JSON.stringify({ name: file.name.replace(/\.[^.]*$/, ''), text, large }), slot: '', from: '' });
});
document.addEventListener('change', (ev) => {
  if (ev.target.closest('.card, .page-look') && ev.target.dataset.change) {
    formatChange(ev.target);
  } else if (ev.target.dataset.insert !== undefined && ev.target.value) {
    // Into a narrative's text, where its caret was.
    const text = ev.target.closest('.fmt').querySelector('textarea[data-change="text"]');
    text.setRangeText(ev.target.value, text.selectionStart, text.selectionEnd, 'end');
    ev.target.value = '';
    formatChange(text);
  }
});

// ── the cards: open or folded, and their widths (T47, T48) ────────────────────
// `shown` is true while a card is open; a folded card keeps the width it had, for when it opens again.

function loadPanes() {
  const panes = Object.fromEntries(CARDS.map((c) => [c, { shown: true, width: 0 }]));
  try {
    const saved = JSON.parse(localStorage.getItem(PANES_KEY) || '{}');
    for (const c of CARDS) {
      const p = saved[c] || {};
      if (typeof p.shown === 'boolean') panes[c].shown = p.shown;
      if (Number.isFinite(p.width) && p.width >= MIN_OPEN[c]) panes[c].width = Math.round(p.width);
    }
  } catch (e) { /* no storage, or not ours: the defaults */ }
  return panes;
}

function savePanes() {
  try { localStorage.setItem(PANES_KEY, JSON.stringify(state.panes)); } catch (e) { /* kept for this page only */ }
}

const cardAt = (c) => app().querySelector(`[data-card="${c}"]`);

// The cards as state.panes says: open or folded, at the developer's width or the default (0).
function paintPanes() {
  const el = app();
  for (const c of CARDS) {
    const p = state.panes[c];
    el.classList.toggle('fold-' + c, !p.shown);
    const prop = `--c-${c}-user`;
    if (p.width) el.style.setProperty(prop, p.width + 'px'); else el.style.removeProperty(prop);
    el.querySelector(`[data-toggle="${c}"]`)?.setAttribute('aria-expanded', String(p.shown));
    const split = el.querySelector(`[data-split="${c}"]`);
    const card = cardAt(c);
    if (split && card) split.setAttribute('aria-valuenow', String(Math.round(card.getBoundingClientRect().width)));
  }
  const all = el.querySelector('[data-toggle="all"]');
  if (!all) return;
  const some = CARDS.some((c) => state.panes[c].shown);
  const label = some ? all.dataset.hide : all.dataset.show;
  all.setAttribute('aria-pressed', String(some));
  all.title = label;
  all.setAttribute('aria-label', label);
  all.querySelector('span').textContent = label;
}

// The widest a card may be: the stage keeps MIN_STAGE beside the other cards.
function maxCard(card) {
  const wide = (c) => { const e = cardAt(c); return e && e.offsetParent ? e.getBoundingClientRect().width + 10 : 0; };
  const others = CARDS.filter((c) => c !== card).reduce((sum, c) => sum + wide(c), 0);
  return Math.max(MIN_OPEN[card], app().querySelector('.main').getBoundingClientRect().width - others - 10 - MIN_STAGE);
}

// A card asked to be `width` wide: narrower than it can be open, it folds and keeps its width; otherwise it opens at that
// width, as far as the stage allows.
function setCard(card, width) {
  const p = state.panes[card];
  p.shown = width >= MIN_OPEN[card];
  if (p.shown) p.width = Math.round(Math.min(maxCard(card), width));
  paintPanes();
}

let drag = null;
document.addEventListener('pointerdown', (ev) => {
  const split = ev.target.closest && ev.target.closest('[data-split]');
  if (!split || ev.button !== 0) return;
  ev.preventDefault();
  const side = split.dataset.split;
  drag = { side, split, startX: ev.clientX, startWidth: cardAt(side).getBoundingClientRect().width, before: state.panes[side].width };
  split.setPointerCapture(ev.pointerId);
  split.classList.add('dragging');
  document.documentElement.classList.add('dragging-split');
});
document.addEventListener('pointermove', (ev) => {
  if (!drag) return;
  const dx = ev.clientX - drag.startX;
  setCard(drag.side, drag.startWidth + dx); // each splitter is on its card's right edge
});
function endDrag(ev) {
  if (!drag) return;
  const d = drag;
  drag = null;
  d.split.classList.remove('dragging');
  document.documentElement.classList.remove('dragging-split');
  try { d.split.releasePointerCapture(ev.pointerId); } catch (e) { /* already released */ }
  // Dragged shut: it opens again at the width it had before this drag, not one it passed on the way.
  if (!state.panes[d.side].shown) state.panes[d.side].width = d.before;
  savePanes();
  paintPanes();
  drawCanvas(); // the visuals are drawn for their new size
}
document.addEventListener('pointerup', endDrag);
document.addEventListener('pointercancel', endDrag);
document.addEventListener('dblclick', (ev) => {
  const split = ev.target.closest && ev.target.closest('[data-split]');
  if (!split) return;
  state.panes[split.dataset.split] = { shown: true, width: 0 }; // open, at the default width
  savePanes();
  paintPanes();
  drawCanvas();
});
// From the keyboard: the arrows move the splitter 16 px (a folded card opens at its width), Home opens it at the default.
document.addEventListener('keydown', (ev) => {
  const split = ev.target.closest && ev.target.closest('[data-split]');
  if (!split) return;
  const side = split.dataset.split;
  const grow = ev.key === 'ArrowRight' ? 16 : ev.key === 'ArrowLeft' ? -16 : 0; // each splitter is on its card's right edge
  if (grow && !state.panes[side].shown) {
    if (grow > 0) { state.panes[side].shown = true; paintPanes(); }
  } else if (grow) {
    setCard(side, cardAt(side).getBoundingClientRect().width + grow);
  } else if (ev.key === 'Home') {
    state.panes[side] = { shown: true, width: 0 };
    paintPanes();
  } else {
    return;
  }
  ev.preventDefault();
  savePanes();
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(drawCanvas, 200);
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

// ── the Data mode (spec 118 T15): a prep flow as a graph of steps ─────────────────────────────────────────
// The markup and every change are made by the Studio's Rust (flows.rs); this page only sends them to the IDE
// (api/flow/…), which checks and writes the flow and answers it with what the engine infers.

const fhost = () => app().querySelector('.fhost');
const flowArg = (extra) => JSON.stringify(Object.assign({ lang: state.lang, flow: state.flow, parameters: state.opened?.insight?.parameters }, extra || {}));

function paintData() {
  const host = fhost();
  if (!host || !state.data) return;
  const keep = host.querySelector('.fstage')?.scrollLeft || 0;
  const keepTop = host.querySelector('.fstage')?.scrollTop || 0;
  const scrolled = host.querySelector('.finspect')?.scrollTop || 0;
  const leftAt = host.querySelector('.fleft')?.scrollTop || 0;
  const focused = editorKey(document.activeElement);
  // With an insight open (spec 124 T5): the queries it uses, the data sources a new query may read, the step's line.
  const used = state.opened ? (state.opened.insight.queries || []).map((q) => q.source) : null;
  const sources = state.catalog ? (state.catalog.sources || []).map((e) => ({ name: e.source.name, table: e.source.table.name })) : null;
  host.innerHTML = flow_stage(JSON.stringify({ lang: state.lang, flows: state.flows || { flows: [] }, flow: state.flow, selected: state.fsel, edge: state.fedge, used, sources, hint: stepHint('data') }));
  const stage = host.querySelector('.fstage');
  if (stage) { stage.scrollLeft = keep; stage.scrollTop = keepTop; }
  const inspect = host.querySelector('.finspect');
  if (inspect) inspect.scrollTop = scrolled;
  const left = host.querySelector('.fleft');
  if (left) left.scrollTop = leftAt;
  // The editor that had the focus has it again, so Tab goes on from field to field across the repaint.
  if (focused) host.querySelector(focused)?.focus();
  paintTabs();
  const u = app().querySelector('[data-action="undo"]');
  const r = app().querySelector('[data-action="redo"]');
  if (u) u.disabled = !undoes('undo');
  if (r) r.disabled = !undoes('redo');
  if (state.freveal) reveal(state.freveal);
  state.freveal = '';
  if (state.fsel) previewStep(state.fsel);
}

// A step just added may be past the canvas's visible part: scroll it in.
function reveal(id) {
  const stage = fhost()?.querySelector('.fstage');
  const node = stage?.querySelector(`.fnode[data-node="${CSS.escape(id)}"]`);
  if (!stage || !node) return;
  const s = stage.getBoundingClientRect();
  const n = node.getBoundingClientRect();
  const pad = 24;
  if (n.right > s.right - pad) stage.scrollLeft += n.right - s.right + pad;
  else if (n.left < s.left + pad) stage.scrollLeft -= s.left + pad - n.left;
  if (n.bottom > s.bottom - pad) stage.scrollTop += n.bottom - s.bottom + pad;
  else if (n.top < s.top + pad) stage.scrollTop -= s.top + pad - n.top;
}

async function previewStep(node) {
  const n = ++state.fpreview;
  const box = () => fhost()?.querySelector(`.fpreview[data-preview-of="${CSS.escape(node)}"]`);
  // Another step: its first page, unsorted. The same step keeps its page and sort across repaints.
  if (state.fview.node !== node) state.fview = { node, offset: 0, sort: null, desc: false };
  const v = state.fview;
  const page = (v.offset ? `&offset=${v.offset}` : '') + (v.sort !== null ? `&sort=${v.sort}` + (v.desc ? '&desc=1' : '') : '');
  try {
    const p = await call(`api/flow/preview?name=${encodeURIComponent(state.flow.name)}&node=${encodeURIComponent(node)}${page}`);
    if (n === state.fpreview && box()) box().innerHTML = flow_preview(JSON.stringify({ lang: state.lang, preview: p }));
  } catch (e) {
    if (n === state.fpreview && box()) { const b = box(); b.textContent = ''; const m = document.createElement('p'); m.className = 'fnone bad'; m.textContent = e.message; b.append(m); }
  }
}

// The flow the Data mode shows, kept in the address so a reload or a bookmark opens it again; none outside the Data
// mode. Replaced, not pushed: no history entry, and no hashchange to draw the page again.
function markFlow(name) {
  const hash = new URLSearchParams(location.hash.slice(1));
  if ((hash.get('flow') || '') === name) return;
  if (name) hash.set('flow', name); else hash.delete('flow');
  const text = hash.toString();
  history.replaceState(null, '', location.pathname + location.search + (text ? '#' + text : ''));
}

// The Data mode on the flow open, else on `wanted` (the one the Studio was opened on), else on the first.
async function openData(wanted) {
  try {
    state.flows = await call('api/flows');
    const names = state.flows.flows.map((f) => f.name);
    const other = names.includes(wanted) && state.flow?.name !== wanted;
    if (other || !state.flow || !names.includes(state.flow.name)) {
      const first = names.includes(wanted) ? wanted : names[0];
      state.flow = first ? await call('api/flow?name=' + encodeURIComponent(first)) : null;
      state.fsel = ''; state.fedge = '';
    }
    markFlow(state.flow ? state.flow.name : '');
    paintData();
  } catch (e) {
    status(e.message, true);
  }
}

async function openFlow(name) {
  try {
    state.flow = await call('api/flow?name=' + encodeURIComponent(name));
    state.fsel = ''; state.fedge = '';
    markFlow(state.flow.name);
    paintData();
  } catch (e) {
    status(e.message, true);
  }
}

// After a change: the flow as the IDE wrote it, and the list's problem counts.
async function flowChanged(answer) {
  state.flow = answer;
  state.edited = 'flow';
  const ids = (answer.flow.nodes || []).map((n) => n.id);
  if (state.fsel && !ids.includes(state.fsel)) state.fsel = '';
  state.fedge = '';
  try { state.flows = await call('api/flows'); } catch (e) { /* the list stays as it was */ }
  paintData();
  status('', false);
}

// `made` makes the change (flows.rs); `before`, given what it made, readies the page for the answer.
const flowPatch = (made, before) => inTurn(() => writeFlow(made, before));

async function writeFlow(made, before) {
  let answer;
  try { answer = JSON.parse(made()); } catch (e) { status(String((e && e.message) || e), true); return null; }
  if (!answer.patch || answer.patch.length === 0) return answer;
  if (before) before(answer);
  try {
    await flowChanged(await call('api/flow/patch', { name: state.flow.name, patch: answer.patch }));
    return answer;
  } catch (e) {
    // Refused: the flow is as it was, and a step selected for it may not be there.
    if (!(state.flow.flow.nodes || []).some((n) => n.id === state.fsel)) state.fsel = '';
    state.freveal = '';
    paintData();
    status(e.message, true);
    return null;
  }
}

// What Undo or Redo acts on in the Queries step: what was changed last, the open query or the insight (its queries),
// else the other one; '' for neither.
function undoes(which) {
  const has = { flow: !!(state.flow && state.flow[which]), insight: !!(state.opened && state[which]) };
  const other = state.edited === 'flow' ? 'insight' : 'flow';
  return has[state.edited] ? state.edited : has[other] ? other : '';
}

const flowStep = (which) => inTurn(() => writeFlowStep(which));

async function writeFlowStep(which) {
  const what = undoes(which);
  if (what === 'insight') return insightChanged('api/' + which, { id: state.id });
  if (!what) return;
  try { await flowChanged(await call('api/flow/' + which, { name: state.flow.name })); } catch (e) { status(e.message, true); }
}

async function newFlow(name, source) {
  if (!name) return;
  try {
    state.flow = await call('api/flow/create', { name, label: '', source: source || '' });
    // A query made from a data source in an insight is used by it at once (spec 124 R8).
    if (source && state.opened) await useQuery(state.flow.name, true);
    state.fsel = ''; state.fedge = '';
    markFlow(state.flow.name);
    state.flows = await call('api/flows');
    paintData();
  } catch (e) {
    status(e.message, true);
  }
}

// Use the query `name` in this insight, or stop using it (spec 124 R9): the IDE writes the insight's query.
function useQuery(name, used) {
  return inTurn(() => insightChanged('api/use', { id: state.id, query: name, used }));
}

// A change of the insight made from the Queries step: its queries.
async function insightChanged(path, body) {
  try {
    const answer = await call(path, body);
    state.opened = answer;
    state.undo = answer.undo || 0;
    state.redo = answer.redo || 0;
      state.edited = 'insight';
    state.catalog = await call('api/catalog?id=' + encodeURIComponent(state.id));
    status('', false);
  } catch (e) {
    status(e.message, true);
  }
  paintData();
}

async function addStep(kind, source) {
  await flowPatch(() => flow_add(flowArg({ kind, source: source || '', after: state.fsel })), (made) => {
    state.fsel = made.id; state.freveal = made.id;
  });
}

function removeSelected() {
  if (state.fedge) return flowPatch(() => flow_unlink(flowArg({ edge: state.fedge })));
  if (state.fsel) {
    const id = state.fsel;
    return flowPatch(() => flow_remove(flowArg({ id })));
  }
  return null;
}

// A point of the pointer in the canvas's own coordinates.
function svgPoint(svg, ev) {
  const m = svg.getScreenCTM();
  if (!m) return { x: ev.clientX, y: ev.clientY };
  const p = new DOMPoint(ev.clientX, ev.clientY).matrixTransform(m.inverse());
  return { x: p.x, y: p.y };
}

// The Sources step: a data source chosen shows its columns, and its first rows once the IDE has read them.
document.addEventListener('click', (ev) => {
  const b = ev.target.closest && ev.target.closest('.shost button[data-source-table]');
  if (!b || !state.sources) return;
  ev.stopImmediatePropagation();
  state.adding = null;
  state.stable = b.dataset.sourceTable;
  paintSources();
  if (!(state.stable in state.samples)) loadSample(state.stable);
}, true);

// Add data source (T6): open or cancel it, choose a place, look at a table, tick, add.
document.addEventListener('click', (ev) => {
  const b = ev.target.closest && ev.target.closest('.shost button');
  if (!b || !state.sources) return;
  const a = state.adding;
  if (b.dataset.sourceact === 'new') { if (a) { state.adding = null; paintSources(); } else openAdding(); }
  else if (!a) return;
  else if (b.dataset.sourceact === 'cancel') { state.adding = null; paintSources(); }
  else if (b.dataset.sourceact === 'all') { a.ticked = a.tables.filter((t) => !t.readBy).map((t) => t.name); paintSources(); }
  else if (b.dataset.sourceact === 'add') addSources();
  else if (b.dataset.place !== undefined) choosePlace(b.dataset.placeKind, b.dataset.place);
  else if (b.dataset.look !== undefined) lookAt(b.dataset.look);
  else return;
  ev.stopImmediatePropagation();
}, true);

document.addEventListener('change', (ev) => {
  const e = ev.target;
  const a = state.adding;
  if (!state.sources || !a || !app().querySelector('.shost')?.contains(e)) return;
  if (e.dataset.tick !== undefined) {
    a.ticked = a.tables.map((t) => t.name).filter((n) => (n === e.dataset.tick ? e.checked : a.ticked.includes(n)));
    paintSources();
  } else if (e.dataset.csv === 'delimiter') { a.delimiter = e.value; lookAt(a.table); }
  else if (e.dataset.csv === 'header') { a.header = e.checked; lookAt(a.table); }
  else if (e.dataset.csv === 'path') a.path = e.value.trim();
  else return;
  ev.stopImmediatePropagation();
}, true);

document.addEventListener('submit', (ev) => {
  const f = ev.target.closest && ev.target.closest('.shost form[data-service]');
  if (!f || !state.adding) return;
  ev.preventDefault();
  ev.stopImmediatePropagation();
  state.adding.path = f.querySelector('[data-csv="path"]').value.trim();
  readTables();
}, true);

document.addEventListener('click', (ev) => {
  if (!state.data || !fhost()?.contains(ev.target)) return;
  if (ev.target.closest('button[data-fset], button[data-insert]')) return; // a step's settings: handled below
  ev.stopImmediatePropagation();
  const t = ev.target.closest('button');
  // The preview's pager and its sortable headers (T17): the IDE pages and sorts every row the run kept.
  if (t?.dataset.fpage !== undefined && state.fsel) { state.fview.offset = Number(t.dataset.fpage) || 0; return previewStep(state.fsel); }
  if (t?.dataset.fsort !== undefined && state.fsel) {
    Object.assign(state.fview, { sort: Number(t.dataset.fsort), desc: t.dataset.fdesc === '1', offset: 0 });
    return previewStep(state.fsel);
  }
  if (t?.dataset.flow) return openFlow(t.dataset.flow);
  if (t?.dataset.flowact === 'remove') return removeSelected();
  if (t?.dataset.flowact === 'use' && state.flow) return useQuery(state.flow.name, t.dataset.used !== 'true');
  if (t?.dataset.step) return addStep(t.dataset.step);
}, true);

document.addEventListener('submit', (ev) => {
  const f = ev.target.closest && ev.target.closest('form[data-flowact="new"]');
  if (!f) return;
  ev.preventDefault();
  newFlow(f.elements.name.value.trim(), f.elements.source ? f.elements.source.value : '');
});

document.addEventListener('change', (ev) => {
  if (!state.data || !ev.target.matches('select[data-flowsource]') || !ev.target.value) return;
  ev.stopImmediatePropagation();
  addStep('source', ev.target.value);
}, true);

document.addEventListener('pointerdown', (ev) => {
  if (!state.data || ev.button !== 0) return;
  const svg = ev.target.closest && ev.target.closest('svg.fcanvas');
  if (!svg) return;
  const p = svgPoint(svg, ev);
  const out = ev.target.closest('[data-out]');
  const node = ev.target.closest('.fnode');
  const edge = ev.target.closest('[data-edge]');
  if (out) {
    state.fgesture = { kind: 'connect', from: out.dataset.out, svg, x0: p.x, y0: p.y };
  } else if (node) {
    const m = /translate\(([-\d.]+)[ ,]+([-\d.]+)\)/.exec(node.getAttribute('transform') || '');
    state.fgesture = { kind: 'move', id: node.dataset.node, node, svg, x0: p.x, y0: p.y, nx: m ? +m[1] : 0, ny: m ? +m[2] : 0, moved: false };
  } else if (edge) {
    state.fsel = ''; state.fedge = edge.dataset.edge; paintData(); return;
  } else {
    if (state.fsel || state.fedge) { state.fsel = ''; state.fedge = ''; paintData(); }
    return;
  }
  ev.preventDefault();
  try { svg.setPointerCapture(ev.pointerId); } catch (e) { /* a pointer the page did not see go down */ }
}, true);

document.addEventListener('pointermove', (ev) => {
  const g = state.fgesture;
  if (!g) return;
  const p = svgPoint(g.svg, ev);
  if (g.kind === 'move') {
    const dx = p.x - g.x0, dy = p.y - g.y0;
    if (!g.moved && Math.hypot(dx, dy) < 4) return;
    g.moved = true;
    g.node.setAttribute('transform', `translate(${Math.max(0, g.nx + dx)} ${Math.max(0, g.ny + dy)})`);
  } else {
    const path = g.svg.querySelector('.fdrag');
    const bend = Math.max(40, Math.abs(p.x - g.x0) / 2);
    path?.setAttribute('d', `M${g.x0} ${g.y0} C${g.x0 + bend} ${g.y0} ${p.x - bend} ${p.y} ${p.x} ${p.y}`);
  }
});

async function endFlowGesture(ev) {
  const g = state.fgesture;
  if (!g) return;
  state.fgesture = null;
  if (g.kind === 'move') {
    if (!g.moved) { state.fsel = g.id; state.fedge = ''; paintData(); return; }
    const p = svgPoint(g.svg, ev);
    state.fsel = g.id;
    const r = await flowPatch(() => flow_move(flowArg({ id: g.id, x: g.nx + p.x - g.x0, y: g.ny + p.y - g.y0 })));
    if (r && r.patch && r.patch.length === 0) paintData();
    return;
  }
  g.svg.querySelector('.fdrag')?.setAttribute('d', '');
  const under = document.elementFromPoint(ev.clientX, ev.clientY);
  const to = under && under.closest && under.closest('.fnode');
  if (!to || to.dataset.node === g.from) return;
  state.fsel = to.dataset.node;
  await flowPatch(() => flow_connect(flowArg({ from: g.from, to: to.dataset.node })));
}
document.addEventListener('pointerup', endFlowGesture);
document.addEventListener('pointercancel', () => { state.fgesture = null; paintData(); });

document.addEventListener('keydown', (ev) => {
  if (!state.data) return;
  const typing = ev.target.closest && ev.target.closest('input, textarea, select, [contenteditable="true"]');
  if (typing) return;
  const mod = ev.metaKey || ev.ctrlKey;
  if (!mod && (ev.key === 'Delete' || ev.key === 'Backspace') && (state.fsel || state.fedge)) {
    ev.preventDefault(); ev.stopImmediatePropagation();
    removeSelected();
  } else if (mod && ev.key.toLowerCase() === 'z') {
    ev.preventDefault(); ev.stopImmediatePropagation();
    flowStep(ev.shiftKey ? 'redo' : 'undo');
  } else if (ev.key === 'Escape' && (state.fsel || state.fedge)) {
    state.fsel = ''; state.fedge = ''; paintData();
  }
}, true);

// ── a step's settings (spec 118 T16): each editor says what it changes, flows.rs makes the patch ────────────
function editorKey(el) {
  if (!el || !el.dataset || !el.dataset.fset || !fhost()?.contains(el)) return '';
  let k = `[data-fset="${CSS.escape(el.dataset.fset)}"]`;
  if (el.dataset.at !== undefined) k += `[data-at="${CSS.escape(el.dataset.at)}"]`;
  if (el.dataset.column !== undefined) k += `[data-column="${CSS.escape(el.dataset.column)}"]`;
  return k;
}

function setStep(el) {
  const of = el.closest('.fsettings')?.dataset.of || state.fsel;
  const arg = { id: of, what: el.dataset.fset, value: el.type === 'checkbox' ? '' : (el.value ?? '') };
  if (el.dataset.at !== undefined) arg.at = Number(el.dataset.at);
  if (el.dataset.column !== undefined) arg.column = el.dataset.column;
  if (el.type === 'checkbox') arg.checked = el.checked;
  // A rename moves the selection with the step; a change written as the selection moved on keeps it where it went.
  return flowPatch(() => flow_set(flowArg(arg)), (made) => { if (state.fsel === of) state.fsel = made.id || of; });
}

document.addEventListener('change', (ev) => {
  const el = ev.target;
  if (!state.data || !el.dataset || !el.dataset.fset || !fhost()?.contains(el)) return;
  ev.stopImmediatePropagation();
  if (!el.matches('textarea.fcode')) setStep(el);
}, true);

// A formula is written when it loses the focus with other text than it had: the chips change it from the script, and a
// browser sends no change for that.
document.addEventListener('focusout', (ev) => {
  const area = ev.target;
  if (!state.data || !area.matches || !area.matches('textarea.fcode') || !fhost()?.contains(area)) return;
  if (area.value !== area.defaultValue) setStep(area);
});

document.addEventListener('click', (ev) => {
  if (!state.data || !fhost()?.contains(ev.target)) return;
  const b = ev.target.closest('button[data-fset]');
  if (b) { ev.stopImmediatePropagation(); setStep(b); return; }
  const chip = ev.target.closest('button[data-insert]');
  if (chip) {
    ev.stopImmediatePropagation();
    const area = chip.closest('.fformula')?.querySelector('textarea');
    if (!area) return;
    const at = area.selectionStart ?? area.value.length;
    const end = area.selectionEnd ?? at;
    area.value = area.value.slice(0, at) + chip.dataset.insert + area.value.slice(end);
    const caret = at + chip.dataset.insert.length;
    area.focus();
    area.setSelectionRange(caret, caret);
    area.dispatchEvent(new Event('input', { bubbles: true }));
  }
}, true);

// A chip pressed keeps the formula's focus: the formula is written when it loses it, not before the chip is inserted.
document.addEventListener('pointerdown', (ev) => {
  if (state.data && ev.target.closest && ev.target.closest('button[data-insert]')) ev.preventDefault();
}, true);

// The formula checked as it is typed, by the engine's own parser and type checker (flow_settings.rs).
document.addEventListener('input', (ev) => {
  const area = ev.target;
  if (!state.data || !area.matches || !area.matches('textarea.fcode') || !state.flow) return;
  const arg = { id: area.closest('.fsettings')?.dataset.of || state.fsel, formula: area.value };
  if (area.dataset.at !== undefined) arg.at = Number(area.dataset.at);
  const out = area.closest('.fformula')?.querySelector('[data-check]');
  if (!out) return;
  try {
    const v = JSON.parse(flow_formula(flowArg(arg)));
    out.textContent = v.text;
    out.className = 'fcheck ' + (v.ok ? 'ok' : 'bad');
  } catch (e) {
    out.textContent = String((e && e.message) || e);
    out.className = 'fcheck bad';
  }
});

// Cmd/Ctrl+Enter writes a formula; Escape puts back the one written.
document.addEventListener('keydown', (ev) => {
  const area = ev.target;
  if (!state.data || !area.matches || !area.matches('textarea.fcode')) return;
  if (ev.key === 'Enter' && (ev.metaKey || ev.ctrlKey)) {
    ev.preventDefault();
    area.blur();
  } else if (ev.key === 'Escape') {
    ev.preventDefault();
    area.value = area.defaultValue;
    area.dispatchEvent(new Event('input', { bubbles: true }));
    area.blur();
  }
}, true);

