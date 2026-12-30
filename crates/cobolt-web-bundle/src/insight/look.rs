// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! How a page and its cards look and move in the browser (spec 125): the script the published page and the Studio's
//! canvas share. It is written here because this crate keeps no JavaScript files.

pub(super) const LOOK_JS: &str = r###"// ── how the page and its cards look and move (spec 125) ───────────────────────
// Shared by a published insight's page and by the Studio's canvas, so both show the same. The part says what each card
// wears; these set it through the CSSOM (the page's CSP is `style-src 'self'`) and move it. Nothing moves when the
// viewer's system asks to reduce motion.

const prReduced = matchMedia('(prefers-reduced-motion: reduce)');
const PR_WORN = ['background', 'backdrop-filter', '-webkit-backdrop-filter', 'border-radius', 'border', 'box-shadow'];
const PR_EASE = { 'ease-out': 'cubic-bezier(.22,.8,.3,1)', 'ease-in-out': 'cubic-bezier(.65,0,.35,1)', linear: 'linear', spring: 'cubic-bezier(.34,1.56,.64,1)' };

function prBackdrop(el, b) {
  el.querySelector(':scope > .pr-iv-backdrop')?.remove();
  if (!b) return;
  el.insertAdjacentHTML('afterbegin', b.html); // the part's own markup: no text of the data is in it
  const d = el.firstElementChild;
  d.style.setProperty('--pr-turn', `${b.seconds}s`);
  d.style.opacity = String(b.strength);
  // The stars: each one's height, size, speed, start and color.
  for (const e of d.querySelectorAll('[data-fly]')) {
    const [down, size, turns, from, ink] = e.dataset.fly.split(' ');
    e.style.top = `${down}%`;
    e.style.color = ink;
    e.style.setProperty('--pr-size', size);
    e.style.setProperty('--pr-turns', turns);
    e.style.setProperty('--pr-from', from);
  }
}

// The page: its columns, its background and what moves behind it, and room for the cards that are off the grid.
function prDressPage(page, sk) {
  page.style.setProperty('--pr-insight-columns', String(sk.columns));
  page.style.background = sk.canvas || '';
  page.style.minHeight = sk.bottom ? `${Math.ceil(sk.bottom) + 8}px` : '';
  prBackdrop(page, sk.backdrop);
}

// Off the grid, x and w are percents of the page and y and h pixels. The grid's gap is counted in, so a card taken off
// the grid stays exactly where it was.
function prPlace(card, c) {
  const s = card.style;
  const f = c.free;
  card.classList.toggle('pr-free', !!f);
  s.gridColumn = f ? '' : `${c.x + 1} / span ${c.w}`;
  s.gridRow = f ? '' : `${c.y + 1} / span ${c.h}`;
  s.left = f ? `calc(4px + (100% + 4px) * ${f.x / 100})` : '';
  s.top = f ? `${4 + f.y}px` : '';
  s.width = f ? `calc((100% + 4px) * ${f.w / 100} - 12px)` : '';
  s.height = f ? `${f.h}px` : '';
  s.zIndex = f ? String(2 + f.z) : '';
}

function prDressCard(card, c) {
  prPlace(card, c);
  setColors(card, c.colors);
  const look = c.look;
  for (const p of PR_WORN) card.style.removeProperty(p);
  for (const [p, v] of Object.entries(look.css)) {
    card.style.setProperty(p, v);
    if (p === 'backdrop-filter') card.style.setProperty('-webkit-backdrop-filter', v);
  }
  prBackdrop(card, look.backdrop);
  card.dataset.hover = look.hover;
  card.dataset.markHover = look.markHover;
  card.dataset.enter = look.enter;
  card.dataset.idle = look.idle;
  card.style.setProperty('--pr-ms', `${look.ms}ms`);
  card.style.setProperty('--pr-ease', PR_EASE[look.ease] || PR_EASE['ease-out']);
}

// A card comes in: `i` cards came before it. One whose values grow is moved by its frames instead (prGrow).
function prEnter(card, i) {
  if (prReduced.matches || ['none', 'grow'].includes(card.dataset.enter) || !card.dataset.enter) return;
  card.style.setProperty('--pr-delay', `${Math.min(i, 12) * 60}ms`);
  card.classList.remove('pr-entering');
  void card.offsetWidth; // the animation starts again
  card.classList.add('pr-entering');
  card.addEventListener('animationend', function done(e) {
    if (e.target !== card) return;
    card.classList.remove('pr-entering');
    card.removeEventListener('animationend', done);
  });
}

// The trail of each card whose visual has levels to drill down to, as the part wrote it (every text in it is escaped). The
// keyboard stays on the card when the level it was on is gone.
function prTrails(root, trails) {
  for (const { visual, html } of trails || []) {
    const nav = root.querySelector(`.pr-insight-card[data-visual="${CSS.escape(visual)}"] > .pr-insight-trail`);
    if (!nav || nav.innerHTML === html) continue;
    const held = nav.contains(document.activeElement);
    nav.innerHTML = html;
    if (held) nav.querySelector('button:last-of-type')?.focus({ preventScroll: true });
  }
}

// Draws the frames of a visual's movement, `frame(t)` with t from 0 to 1, while `current()` holds.
function prGrow(card, frame, current) {
  const ms = parseFloat(card.style.getPropertyValue('--pr-ms')) || 600;
  if (prReduced.matches || card.dataset.enter === 'none') {
    frame(1);
    return;
  }
  const start = performance.now();
  const step = (now) => {
    if (!current()) return;
    const t = Math.min(1, Math.max(0, now - start) / ms);
    frame(t);
    if (t < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

// The 3D charts under `root` are turned by dragging them, and put back by a double click; with the keyboard on one, the
// arrow keys turn it and Home puts it back. `o`: `part()` (the insight part), `draw(visual)`, `may()`, whether it can be
// turned now, `done(visual, view)`, told the angle a chart was left at (null: put back), and `words`, `turn` and `keys`.
// Answers a function to call once the page's cards are there.
function prTurns(root, o) {
  const chart = (e) => (e.target.closest ? e.target.closest('.pr-insight-card[data-kind="bar3d"] .pr-insight-body') : null);
  const visualOf = (body) => body.closest('.pr-insight-card').dataset.visual;
  let held = null;
  let frame = 0;
  const turn = (body, by) => {
    const visual = visualOf(body);
    const view = JSON.parse(o.part().turn(JSON.stringify({ visual, ...by })));
    body.classList.add('pr-turned');
    o.draw(visual);
    return view;
  };
  // One picture a frame at most, however often the pointer says where it is.
  const follow = () => {
    cancelAnimationFrame(frame);
    frame = 0;
    if (!held || (!held.dx && !held.dy)) return;
    held.view = turn(held.body, { x: held.dx, y: held.dy });
    held.dx = held.dy = 0;
  };
  root.addEventListener('pointerdown', (e) => {
    const body = chart(e);
    held = body && e.button === 0 && body.querySelector('svg.pr-iv-bar3d') && o.may()
      ? { body, id: e.pointerId, x: e.clientX, y: e.clientY, dx: 0, dy: 0, view: null, moved: false } : null;
  });
  root.addEventListener('pointermove', (e) => {
    if (!held || e.pointerId !== held.id) return;
    if (!e.buttons) { held = null; return; } // let go where the page did not see it
    if (!held.moved) {
      if (Math.hypot(e.clientX - held.x, e.clientY - held.y) < 4) return; // still a click on a box
      held.moved = true;
      held.body.classList.add('pr-turning');
      held.body.setPointerCapture(e.pointerId);
    }
    held.dx += e.clientX - held.x;
    held.dy += e.clientY - held.y;
    [held.x, held.y] = [e.clientX, e.clientY];
    if (!frame) frame = requestAnimationFrame(follow);
  });
  const release = (e) => {
    if (!held || e.pointerId !== held.id) return;
    follow();
    const { body, moved, view } = held;
    held = null;
    if (!moved) return;
    body.classList.remove('pr-turning');
    // The click that ends the drag selects nothing. The next press is a click of its own: on a busy computer it can come
    // before the timer, and what it was on would not hear of it.
    const swallow = (c) => c.stopPropagation();
    const over = () => {
      removeEventListener('click', swallow, { capture: true });
      removeEventListener('pointerdown', over, { capture: true });
    };
    addEventListener('click', swallow, { capture: true, once: true });
    addEventListener('pointerdown', over, { capture: true });
    setTimeout(over, 0);
    if (view) o.done(visualOf(body), view);
  };
  // A row of a pivot table is folded, not selected: before the card hears of the click.
  root.addEventListener('click', (e) => {
    const button = e.target.closest ? e.target.closest('.pr-insight-body [data-fold]') : null;
    if (!button || !o.may()) return;
    e.stopPropagation();
    const body = button.closest('.pr-insight-body');
    const visual = visualOf(body);
    const row = button.dataset.fold;
    o.part().fold(JSON.stringify({ visual, row }));
    o.draw(visual);
    [...body.querySelectorAll('[data-fold]')].find((b) => b.dataset.fold === row)?.focus({ preventScroll: true });
  }, true);
  root.addEventListener('pointerup', release);
  root.addEventListener('pointercancel', release);
  root.addEventListener('dblclick', (e) => {
    const body = chart(e);
    if (!body || !o.may()) return;
    turn(body, {});
    o.done(visualOf(body), null);
  });
  root.addEventListener('keydown', (e) => {
    const body = chart(e);
    const by = { ArrowLeft: { x: -18 }, ArrowRight: { x: 18 }, ArrowUp: { y: -11 }, ArrowDown: { y: 11 }, Home: {} }[e.key];
    if (!by || body !== e.target || !body.dataset.turns || e.altKey || e.ctrlKey || e.metaKey || !o.may()) return;
    e.preventDefault();
    e.stopPropagation();
    o.done(visualOf(body), turn(body, by));
  });
  return () => {
    for (const body of root.querySelectorAll('.pr-insight-card[data-kind="bar3d"] .pr-insight-body')) {
      body.dataset.hint = o.words.turn;
      if (!o.words.keys) continue;
      body.dataset.turns = 'keys';
      body.tabIndex = 0;
      body.setAttribute('role', 'group');
      body.setAttribute('aria-label', o.words.keys);
    }
  };
}

// What the pointer does over `root`: the value of the mark under it, beside it; and, while `moves()` holds, the
// movement of the card and of the mark. What is under the pointer is let go only once the pointer is some way outside the
// place it has at rest: a card that rises keeps the pointer it rose from under, and a hand that trembles on a border does
// not make it rise and fall (BUG-056).
function prPointer(root, moves) {
  // Beside the page, not in it: a card or a pane that blurs or moves would be what "fixed" is measured from.
  for (const old of document.querySelectorAll('.pr-insight-tip')) old.remove();
  const tip = document.createElement('div');
  tip.className = 'pr-insight-tip';
  tip.setAttribute('aria-hidden', 'true');
  tip.hidden = true;
  tip.style.fontFamily = getComputedStyle(root).fontFamily;
  document.body.append(tip);
  const held = { card: null, mark: null, told: null };
  const last = {}; // where the pointer last was on each of them
  // The place a card has at rest, whatever its movement makes of it now.
  const rest = (card) => {
    const from = card.offsetParent;
    if (!from) return card.getBoundingClientRect();
    const o = from.getBoundingClientRect();
    const k = o.width / from.offsetWidth || 1;
    const left = o.left + (from.clientLeft + card.offsetLeft - from.scrollLeft) * k;
    const top = o.top + (from.clientTop + card.offsetTop - from.scrollTop) * k;
    return { left, top, right: left + card.offsetWidth * k, bottom: top + card.offsetHeight * k };
  };
  const inside = (r, by, e) => e.clientX >= r.left - by && e.clientX <= r.right + by && e.clientY >= r.top - by && e.clientY <= r.bottom + by;
  const near = (what, e) => {
    const el = held[what];
    if (!el || !el.isConnected) return false;
    if (what === 'card') return inside(rest(el), 10, e) || inside(el.getBoundingClientRect(), 2, e);
    // A line or a country is not the box around it: near where the pointer last was on it.
    const at = last[what];
    return Math.hypot(e.clientX - at.x, e.clientY - at.y) <= 6 || (el.localName === 'rect' && inside(el.getBoundingClientRect(), 5, e));
  };
  const hold = (what, el, e) => {
    if (el) last[what] = { x: e.clientX, y: e.clientY };
    const now = el || (near(what, e) ? held[what] : null);
    if (now === held[what]) return now;
    if (what === 'card' && held.card) for (const p of ['--pr-rx', '--pr-ry']) held.card.style.removeProperty(p);
    if (what !== 'told') {
      held[what]?.classList.remove('pr-over');
      now?.classList.add('pr-over');
    }
    held[what] = now;
    return now;
  };
  const drop = () => {
    for (const what of ['card', 'mark']) held[what]?.classList.remove('pr-over');
    held.card = held.mark = held.told = null;
    tip.hidden = true;
  };
  root.addEventListener('pointerleave', drop);
  root.addEventListener('pointerdown', () => { tip.hidden = true; });
  root.addEventListener('pointermove', (e) => {
    if (e.pointerType === 'touch') return;
    const at = e.target.closest ? e.target : null;
    // The mark's <title> is the browser's own tip, late and plain: its text is taken over here, and kept for a screen reader.
    const mark = at?.closest('.pr-insight-body .pr-iv-marks *, .pr-insight-body svg .pr-iv-mark');
    const title = mark?.querySelector(':scope > title');
    if (title) {
      mark.dataset.tip = title.textContent;
      mark.setAttribute('aria-label', title.textContent);
      title.remove();
    }
    const text = hold('told', mark?.dataset.tip ? mark : null, e)?.dataset.tip || '';
    tip.hidden = !text;
    if (text) {
      if (tip.textContent !== text) tip.textContent = text;
      const w = tip.offsetWidth;
      const h = tip.offsetHeight;
      tip.style.left = `${Math.max(4, Math.min(innerWidth - w - 4, e.clientX + 14))}px`;
      tip.style.top = `${e.clientY - h - 12 < 4 ? e.clientY + 18 : e.clientY - h - 12}px`;
    }
    if (!moves() || prReduced.matches) {
      hold('card', null, { clientX: -1e6, clientY: -1e6 });
      hold('mark', null, { clientX: -1e6, clientY: -1e6 });
      return;
    }
    const card = hold('card', at?.closest('.pr-insight-card'), e);
    hold('mark', at?.closest('svg .pr-iv-mark'), e);
    if (card && card.dataset.hover === 'tilt') {
      const r = rest(card);
      const part = (at, from, to) => Math.max(0, Math.min(1, (at - from) / (to - from || 1)));
      card.style.setProperty('--pr-ry', `${((part(e.clientX, r.left, r.right) - 0.5) * 9).toFixed(2)}deg`);
      card.style.setProperty('--pr-rx', `${((0.5 - part(e.clientY, r.top, r.bottom)) * 9).toFixed(2)}deg`);
    }
  });
}
"###;
