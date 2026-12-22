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

// What the pointer does over `root`: the value of the mark under it, beside it; and, while `moves()` holds, the
// movement of the card and of the mark. A card that rises keeps the pointer it rose from under: it is let go only once
// the pointer is outside the place it had, or it would fall and rise again at its lower edge.
function prPointer(root, moves) {
  // Beside the page, not in it: a card or a pane that blurs or moves would be what "fixed" is measured from.
  for (const old of document.querySelectorAll('.pr-insight-tip')) old.remove();
  const tip = document.createElement('div');
  tip.className = 'pr-insight-tip';
  tip.setAttribute('aria-hidden', 'true');
  tip.hidden = true;
  tip.style.fontFamily = getComputedStyle(root).fontFamily;
  document.body.append(tip);
  const held = { card: null, mark: null };
  const near = (el, e) => {
    if (!el || !el.isConnected) return false;
    const r = el.getBoundingClientRect();
    return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom + 9;
  };
  const hold = (what, el, e) => {
    const now = el || (near(held[what], e) ? held[what] : null);
    if (now === held[what]) return now;
    held[what]?.classList.remove('pr-over');
    if (what === 'card' && held.card) for (const p of ['--pr-rx', '--pr-ry']) held.card.style.removeProperty(p);
    held[what] = now;
    now?.classList.add('pr-over');
    return now;
  };
  const drop = () => {
    for (const what of ['card', 'mark']) {
      held[what]?.classList.remove('pr-over');
      held[what] = null;
    }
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
    const text = mark?.dataset.tip || '';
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
      const r = card.getBoundingClientRect();
      card.style.setProperty('--pr-ry', `${(((e.clientX - r.left) / r.width - 0.5) * 9).toFixed(2)}deg`);
      card.style.setProperty('--pr-rx', `${((0.5 - (e.clientY - r.top) / r.height) * 9).toFixed(2)}deg`);
    }
  });
}
"###;
