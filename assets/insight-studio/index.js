// SPDX-License-Identifier: Apache-2.0
// Visual Insight Studio (spec 117 T32): load the Studio, ask the IDE for the session, draw the shell.
// Every URL is relative to the page, which the IDE serves under its launch's path (/s/<token>/).
import init, { shell, lang } from './studio.js';

const ready = init();

async function draw() {
  await ready;
  const app = document.getElementById('app');
  const id = new URLSearchParams(location.hash.slice(1)).get('insight') || '';
  let res;
  try {
    res = await fetch('api/session' + (id ? '?insight=' + encodeURIComponent(id) : ''), { cache: 'no-store' });
  } catch (e) {
    // The IDE that launched the Studio is gone (A3).
    app.textContent = 'Start Visual Insight Studio from the PowerRustCOBOL IDE.';
    return;
  }
  const text = await res.text();
  if (!res.ok) {
    app.textContent = text;
    return;
  }
  document.documentElement.lang = lang(text);
  try {
    app.innerHTML = shell(text);
  } catch (e) {
    app.textContent = String(e);
  }
}

window.addEventListener('hashchange', draw);
draw();
