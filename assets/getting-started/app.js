// Getting started with PowerRustCOBOL: language switch and the small animated demos.
// Plain script, no build step at run time. Each page carries one language; the others are
// one file each in lang/, loaded the first time they are chosen.
(() => {
  const root = document.documentElement;
  const app = document.getElementById('app');
  const $ = (s, el = app) => el.querySelector(s);
  const $$ = (s, el = app) => [...el.querySelectorAll(s)];
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const LANGS = ['en', 'pt', 'es', 'fr', 'ja', 'zh'];
  const HTML_LANG = { en: 'en', pt: 'pt-BR', es: 'es', fr: 'fr', ja: 'ja', zh: 'zh-Hans' };
  const store = window.GUIDE_CONTENT = window.GUIDE_CONTENT || {};
  // The page carries one language inline: English in index.html, another in pt.html, es.html and so on.
  const inline = LANGS.includes(root.dataset.lang) ? root.dataset.lang : 'en';
  store[inline] = store[inline] || app.innerHTML;
  let current = inline;
  let cleanup = [];   // timers and observers of the language now shown

  const watch = (el, fn, opts) => {
    if (!('IntersectionObserver' in window)) return;
    const io = new IntersectionObserver(fn, opts); io.observe(el); cleanup.push(() => io.disconnect());
  };

  // ---------- language ----------
  function show(code, keepPlace) {
    const here = keepPlace ? $$('section.chapter').find(s => s.getBoundingClientRect().bottom > 80) : null;
    cleanup.forEach(f => f()); cleanup = [];
    app.innerHTML = store[code];
    current = code;
    root.lang = HTML_LANG[code];
    root.dataset.lang = code;
    init();
    if (here) { const again = document.getElementById(here.id); if (again) again.scrollIntoView(); }
  }
  function choose(code, keepPlace) {
    if (!LANGS.includes(code)) code = 'en';
    try { localStorage.setItem('prc-guide-lang', code); } catch (e) { /* storage may be off */ }
    if (store[code]) return show(code, keepPlace);
    const s = document.createElement('script');
    s.src = 'lang/' + code + '.js';
    s.onload = () => show(store[code] ? code : 'en', keepPlace);
    s.onerror = () => show('en', keepPlace);
    document.head.append(s);
  }

  // ---------- screenshots open large (the dialog is outside #app) ----------
  const zoom = document.querySelector('dialog.zoom');
  if (zoom) zoom.addEventListener('click', e => { if (e.target === zoom) zoom.close(); });

  // ---------- everything that binds to the content ----------
  function init() {
    let str = {};
    try { str = JSON.parse($('.guide-strings').textContent); } catch (e) { str = {}; }
    if (str.title) document.title = str.title;

    const sel = $('#lang-select');
    if (sel) { sel.value = current; sel.addEventListener('change', () => choose(sel.value, true)); }

    // chapter chips follow the scroll
    const chips = $$('.chips a');
    $$('section.chapter').forEach(sec => watch(sec, es => es.forEach(e => {
      if (!e.isIntersecting) return;
      chips.forEach(c => c.classList.toggle('here', c.getAttribute('href') === '#' + e.target.id));
      const on = chips.find(c => c.classList.contains('here'));
      if (on) { const box = on.parentElement; box.scrollLeft = on.offsetLeft - box.offsetLeft - (box.clientWidth - on.offsetWidth) / 2; }
    }), { rootMargin: '-30% 0px -60% 0px' }));

    $$('figure.shot button').forEach(b => b.addEventListener('click', () => {
      const img = $('img', b), big = zoom.querySelector('img');
      big.src = img.src; big.alt = img.alt;
      if (zoom.showModal) zoom.showModal();
    }));

    // sequence steppers
    $$('.seq').forEach(seq => {
      const nodes = $$('.seq-node', seq), caps = $$('.seq-cap > [data-i]', seq), play = $('.seq-play', seq);
      let i = 0, timer = null;
      const paint = n => {
        i = (n + nodes.length) % nodes.length;
        nodes.forEach((el, k) => { el.classList.toggle('on', k === i); el.classList.toggle('done', k < i); });
        caps.forEach(c => c.classList.toggle('on', Number(c.dataset.i) === i));
      };
      const stop = () => { clearInterval(timer); timer = null; if (play) play.setAttribute('aria-pressed', 'false'); };
      const start = () => { stop(); timer = setInterval(() => paint(i + 1), Number(seq.dataset.interval) || 2600); if (play) play.setAttribute('aria-pressed', 'true'); };
      cleanup.push(stop);
      nodes.forEach((el, k) => {
        el.tabIndex = 0;
        const go = () => { stop(); paint(k); };
        el.addEventListener('click', go);
        el.addEventListener('keydown', e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); go(); } });
      });
      if (play) play.addEventListener('click', () => (timer ? stop() : start()));
      const next = $('.seq-next', seq);
      if (next) next.addEventListener('click', () => { stop(); paint(i + 1); });
      paint(0);
      if (!calm) watch(seq, es => es.forEach(e => (e.isIntersecting ? start() : stop())), { threshold: 0.4 });
    });

    // desktop: one click, one event, one handler
    const evt = $('#evt-demo');
    if (evt) {
      const label = $('.lbl1', evt), log = $('.evtlog', evt), lines = $$('.ln', evt);
      const msgs = str.evtMsgs || [], say = str.evtSay || 'Hello from COBOL!';
      let busy = false;
      $('.fbtn', evt).addEventListener('click', () => {
        if (busy) return;
        busy = true; label.textContent = 'Label-1';
        const step = (n, fn) => setTimeout(fn, calm ? 0 : n);
        log.innerHTML = msgs[0] || '';
        step(700, () => { log.innerHTML = msgs[1] || ''; lines[0].classList.add('hot'); });
        step(1500, () => { lines[0].classList.remove('hot'); lines[1].classList.add('hot'); log.innerHTML = msgs[2] || ''; });
        step(2100, () => { let k = 0; const t = setInterval(() => { label.textContent = say.slice(0, ++k); if (k >= say.length) clearInterval(t); }, calm ? 0 : 35); });
        step(3200, () => { lines[1].classList.remove('hot'); log.innerHTML = msgs[3] || ''; busy = false; });
      });
    }

    // web: what someone listening on the network reads
    const wire = $('#wire-demo');
    if (wire) {
      const out = $('.spy output', wire), tunnel = $('.tunnel', wire), pk = $('.packet', wire);
      const plain = '{"program":"PAY-INVOICE","card":"4111 1111 1111 1111","amount":1500.00}';
      let safe = true, t = null;
      const scramble = () => { let s = ''; for (let k = 0; k < 70; k++) s += '0123456789abcdef'[(Math.random() * 16) | 0]; return s; };
      const paint = () => {
        tunnel.classList.toggle('safe', safe);
        pk.textContent = safe ? 'TLS · 9f2c…e41a' : 'card 4111…';
        out.textContent = safe ? scramble() : plain;
        clearInterval(t);
        if (safe && !calm) t = setInterval(() => { out.textContent = scramble(); }, 160);
        $$('[data-wire]', wire).forEach(b => b.setAttribute('aria-pressed', String((b.dataset.wire === 'on') === safe)));
      };
      cleanup.push(() => clearInterval(t));
      $$('[data-wire]', wire).forEach(b => b.addEventListener('click', () => { safe = b.dataset.wire === 'on'; paint(); }));
      paint();
    }

    // web: the token is a wristband
    const gate = $('#gate-demo');
    if (gate) {
      const band = $('.band', gate), roleOut = $('[data-role-out]', gate), doors = $$('.door', gate);
      const w = Object.assign({ open: 'opens', noTok: 'refused · 2000', noRole: 'refused · 3000', none: '(none)' }, str.gate);
      let who = 'clerk';
      const paint = () => {
        band.classList.toggle('none', who === 'none');
        roleOut.textContent = who === 'none' ? w.none : '["' + who + '"]';
        doors.forEach(d => {
          const need = d.dataset.need;
          let ok, why;
          if (need === 'public') { ok = true; why = w.open; }
          else if (who === 'none') { ok = false; why = w.noTok; }
          else if (need.split(',').includes(who)) { ok = true; why = w.open; }
          else { ok = false; why = w.noRole; }
          d.classList.toggle('open', ok); d.classList.toggle('shut', !ok);
          const p = $('.pill', d); p.textContent = why; p.className = 'pill ' + (ok ? 'good' : 'bad');
        });
        $$('[data-who]', gate).forEach(b => b.setAttribute('aria-pressed', String(b.dataset.who === who)));
      };
      $$('[data-who]', gate).forEach(b => b.addEventListener('click', () => { who = b.dataset.who; paint(); }));
      paint();
    }

    // insights: click a bar, everything else follows (sample numbers)
    const xf = $('#xf-demo');
    if (xf) {
      const data = {
        East: { web: 7400, retail: 7600, partner: 7220, orders: 109 },
        North: { web: 8900, retail: 8500, partner: 8530, orders: 128 },
        South: { web: 3700, retail: 3900, partner: 3710, orders: 56 },
        West: { web: 4200, retail: 4050, partner: 4515, orders: 62 }
      };
      const fmt = n => Math.round(n).toLocaleString('en-US');
      const total = r => r.web + r.retail + r.partner;
      const max = Math.max(...Object.values(data).map(total));
      const regionBars = $('.bars.regions', xf);
      let pick = null;
      const tween = (el, to) => {
        const from = Number(el.dataset.v || to); el.dataset.v = to;
        if (calm || from === to) { el.textContent = fmt(to); return; }
        const t0 = performance.now();
        const tick = now => { const p = Math.min(1, (now - t0) / 450); el.textContent = fmt(from + (to - from) * p); if (p < 1) requestAnimationFrame(tick); };
        requestAnimationFrame(tick);
      };
      const paint = () => {
        const rows = pick ? [data[pick]] : Object.values(data);
        const sum = k => rows.reduce((a, r) => a + r[k], 0);
        tween($('[data-kpi="rev"]', xf), sum('web') + sum('retail') + sum('partner'));
        tween($('[data-kpi="ord"]', xf), sum('orders'));
        const cmax = Math.max(sum('web'), sum('retail'), sum('partner'));
        ['web', 'retail', 'partner'].forEach(k => {
          const row = $('[data-ch="' + k + '"]', xf);
          $('i', row).style.width = (sum(k) / cmax * 100) + '%';
          $('output', row).textContent = fmt(sum(k));
        });
        regionBars.classList.toggle('pick', !!pick);
        $$('.bar-row', regionBars).forEach(b => { b.classList.toggle('sel', b.dataset.r === pick); b.setAttribute('aria-pressed', String(b.dataset.r === pick)); });
        $('[data-xf-clear]', xf).hidden = !pick;
      };
      $$('.bar-row', regionBars).forEach(b => {
        $('i', b).style.width = (total(data[b.dataset.r]) / max * 100) + '%';
        $('output', b).textContent = fmt(total(data[b.dataset.r]));
        b.addEventListener('click', () => { pick = pick === b.dataset.r ? null : b.dataset.r; paint(); });
      });
      $('[data-xf-clear]', xf).addEventListener('click', () => { pick = null; paint(); });
      paint();
    }

    // AI: text becomes tokens. A rough picture only: real tokenizers differ for each model.
    const tk = $('#tok-demo');
    if (tk) {
      const samples = str.tokSamples || [$('.tok-src', tk).textContent];
      let n = 0;
      const seg = (typeof Intl !== 'undefined' && Intl.Segmenter) ? new Intl.Segmenter(HTML_LANG[current], { granularity: 'word' }) : null;
      const split = s => {
        const words = seg ? [...seg.segment(s)].map(x => x.segment).filter(x => x.trim()) : (s.match(/[\p{L}\p{N}]+|[^\s\p{L}\p{N}]/gu) || [s]);
        return words.flatMap(w => (w.length > 7 ? [w.slice(0, Math.ceil(w.length / 2)), w.slice(Math.ceil(w.length / 2))] : [w]));
      };
      const paint = () => {
        const s = samples[n % samples.length], parts = split(s);
        $('.tok-src', tk).textContent = s;
        const box = $('.toks', tk); box.textContent = '';
        parts.forEach((p, k) => { const sp = document.createElement('span'); sp.textContent = p; sp.style.animationDelay = (k * 45) + 'ms'; box.append(sp); });
        $('.tok-n', tk).textContent = parts.length;
        $('.meter i', tk).style.width = Math.min(100, parts.length * 5) + '%';
      };
      $('.tok-next', tk).addEventListener('click', () => { n++; paint(); });
      paint();
    }

    // glossary filter
    const gs = $('#gloss-filter');
    if (gs) {
      const items = $$('dl.gloss > div');
      if (str.glossPlaceholder) gs.placeholder = str.glossPlaceholder;
      gs.addEventListener('input', () => {
        const q = gs.value.trim().toLowerCase();
        items.forEach(d => { d.hidden = !!q && !d.textContent.toLowerCase().includes(q); });
      });
    }
  }

  // ---------- start ----------
  // A page opened for one language (data-fixed, as Help > Getting Started does) starts in it.
  // index.html starts in the language chosen last time, else the browser's.
  init();
  if (!root.dataset.fixed) {
    let first = '';
    try { first = localStorage.getItem('prc-guide-lang') || ''; } catch (e) { first = ''; }
    if (!first) first = (navigator.language || 'en').toLowerCase().slice(0, 2);
    if (LANGS.includes(first) && first !== current) choose(first, false);
  }
})();
