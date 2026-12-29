// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The insight part on a thread of its own (operator, 2026-12-25: "make sure insights stay responsive all the time"): the
//! script the published page and the Studio's canvas share. The page keeps its own copy of the part, which answers at once
//! what a gesture needs (the chips, the filters, which visuals ask again); the pictures are worked out by a second copy in
//! a worker, which is told every change of the reader's selections in the same order. It is written here because this
//! crate keeps no JavaScript files.
//!
//! The worker is made of the text of `insight.js`, read with the hash the page pins, and of what follows here: a page in a
//! sandboxed frame has no origin of its own, so it cannot start a worker from a file, but it can from a text it holds.
//! Where a worker cannot start (an older server's policy, a web view without them), the page draws the pictures itself,
//! one at a time, and takes what the reader does between them.

pub(super) const BEHIND_JS: &str = r###"
// ── the part behind the page ──────────────────────────────────────────────────

// What changes the session: the copy behind the page is told too, before anything asked of it later.
const PR_TOLD = ['open', 'visit', 'slice', 'clear', 'select', 'rise', 'brush', 'turn', 'fold', 'wear'];

// The worker's own script, after the text of insight.js.
const PR_WORKER = `
const prFns = { open, visit, slice, clear, select, rise, brush, turn, fold, wear, draw };
const prKept = new Map();
onmessage = ({ data: d }) => {
  if (d.module) {
    initSync({ module: d.module });
    postMessage({ ready: true });
  } else if (d.keep) prKept.set(d.keep, d.text);
  else if (d.forget) prKept.delete(d.forget);
  else if (d.told) {
    try { prFns[d.told](...d.args); } catch {} // the page has the same error, and says it
  } else {
    try {
      let arg = d.arg;
      for (const [name, id] of Object.entries(d.kept)) arg = '{"' + name + '":' + prKept.get(id) + (arg === '{}' ? '}' : ',' + arg.slice(1));
      postMessage({ id: d.id, out: JSON.parse(prFns[d.fn](arg)) });
    } catch (e) {
      postMessage({ id: d.id, error: String((e && e.message) || e) });
    }
  }
};`;

// The module of a response, compiled once for both copies.
async function prCompiled(response) {
  try {
    return await WebAssembly.compileStreaming(response.clone());
  } catch {
    return WebAssembly.compile(await response.arrayBuffer()); // a server that does not say it is WebAssembly
  }
}

// `mod` is the part the page loaded, `script` the text of its insight.js, and `module` its compiled module; without them
// everything runs on the page. Answers the part to use instead of `mod`: the same calls, and `later(fn, arg)`, which
// answers a promise of what `fn` says.
function prBehind(mod, script, module) {
  let worker = null;
  let next = 1;
  const waiting = new Map(); // id → what was asked, until it is answered
  const ids = new WeakMap(); // an answer the worker has → its id there
  const gone = new FinalizationRegistry((id) => worker?.postMessage({ forget: id }));

  // On the page: one at a time, with the page's own turn between two.
  let last = Promise.resolve();
  const here = (fn, arg) => {
    const mine = last.then(() => new Promise((r) => setTimeout(r))).then(() => JSON.parse(mod[fn](JSON.stringify(arg))));
    last = mine.catch(() => {});
    return mine;
  };
  const giveUp = () => {
    worker?.terminate();
    worker = null;
    for (const w of waiting.values()) here(w.fn, w.arg).then(w.resolve, w.reject);
    waiting.clear();
  };
  if (script && module) {
    try {
      const url = URL.createObjectURL(new Blob([script, PR_WORKER], { type: 'text/javascript' }));
      worker = new Worker(url, { type: 'module' });
      const late = setTimeout(giveUp, 5000);
      worker.onmessage = ({ data: d }) => {
        if (d.ready) {
          clearTimeout(late);
          URL.revokeObjectURL(url);
          return;
        }
        const w = waiting.get(d.id);
        waiting.delete(d.id);
        if (!w) return;
        if ('error' in d) w.reject(new Error(d.error));
        else w.resolve(d.out);
      };
      worker.onerror = (e) => {
        e.preventDefault();
        clearTimeout(late);
        giveUp();
      };
      worker.postMessage({ module });
    } catch {
      worker = null;
    }
  }

  // An answer goes over once, however many times it is drawn.
  const keep = (answer) => {
    let id = ids.get(answer);
    if (!id) {
      id = next++;
      ids.set(answer, id);
      gone.register(answer, id);
      worker.postMessage({ keep: id, text: JSON.stringify(answer) });
    }
    return id;
  };

  const part = { ...mod };
  for (const fn of PR_TOLD) {
    part[fn] = (...args) => {
      const out = mod[fn](...args);
      worker?.postMessage({ told: fn, args });
      return out;
    };
  }
  part.later = (fn, arg) => {
    if (!worker) return here(fn, arg);
    const { answer, previous, ...rest } = arg;
    const kept = {};
    if (answer) kept.answer = keep(answer);
    if (previous) kept.previous = keep(previous);
    return new Promise((resolve, reject) => {
      const id = next++;
      waiting.set(id, { fn, arg, resolve, reject });
      worker.postMessage({ id, fn, arg: JSON.stringify(rest), kept });
    });
  };
  part.apart = () => !!worker;
  return part;
}

// Pictures larger than this are placed whole: the browser's own work on each frame of a movement would hold the page.
const PR_STILL = 150000;

// The pictures of a page's visuals, one of each at a time: of those asked while one is worked out, only the last is.
// `o`: `part()`, `place(visual, drawn)` and `failed(visual, error)`.
function prPictures(o) {
  const slots = new Map();
  async function work(visual, slot) {
    while (slot.next && slots.get(visual) === slot) {
      const arg = slot.next;
      slot.next = null;
      let out = null;
      let error = null;
      try {
        out = await o.part().later('draw', arg);
      } catch (e) {
        error = e;
      }
      if (slots.get(visual) !== slot) return; // drawn at once meanwhile, or the page is another
      if (error) {
        slots.delete(visual);
        return o.failed(visual, error);
      }
      slot.large = out.markup.length > PR_STILL;
      o.place(visual, out);
    }
    slot.busy = false;
  }
  return {
    // `arg` is what the part's `draw` takes.
    ask(visual, arg) {
      let slot = slots.get(visual);
      if (!slot) slots.set(visual, (slot = {}));
      if (slot.large && arg.t < 1) return;
      slot.next = arg;
      if (slot.busy) return;
      slot.busy = true;
      work(visual, slot);
    },
    // Before anything else happens: a chart that follows the pointer.
    now(visual, arg) {
      slots.delete(visual);
      try {
        o.place(visual, JSON.parse(o.part().draw(JSON.stringify(arg))));
      } catch (e) {
        o.failed(visual, e);
      }
    },
    // What is being worked out is not placed.
    drop(visual) {
      if (visual === undefined) slots.clear();
      else slots.delete(visual);
    },
  };
}

// The questions of gestures that follow each other closely: sent `ms` after the last, one for each visual.
function prSoon(send) {
  const waiting = new Map();
  let timer = 0;
  const go = () => {
    clearTimeout(timer);
    const all = [...waiting.values()];
    waiting.clear();
    send(all);
  };
  return {
    add(requests, ms) {
      for (const r of requests) waiting.set(r.visual, r);
      clearTimeout(timer);
      if (ms) timer = setTimeout(go, ms);
      else go();
    },
    drop() {
      clearTimeout(timer);
      waiting.clear();
    },
  };
}
"###;
