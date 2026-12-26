// Run with: node --test src-tauri/resources/meta-ai.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./meta-ai.js', import.meta.url), 'utf8');

function page(origin = 'https://web.whatsapp.com', withRoot = true) {
  const styles = [], listeners = {};
  const root = { appendChild(el) { styles.push(el); } };
  const document = {
    head: null,
    documentElement: withRoot ? root : null,
    getElementById: (id) => styles.find((s) => s.id === id) || null,
    createElement: (tag) => ({ tag }),
    addEventListener(ev, fn) { listeners[ev] = fn; },
  };
  const run = () => runInNewContext(source, { window: { location: { origin } }, document });
  return { document, root, styles, listeners, run };
}

test('adds one stylesheet that hides buttons outside chats', () => {
  const p = page();
  p.run();
  p.listeners.DOMContentLoaded();
  p.run();
  assert.equal(p.styles.length, 1);
  const css = p.styles[0].textContent;
  assert.match(css, /^:is\(button,\[role="button"\]\)/);
  assert.match(css, /\[aria-label\*="Meta AI"\]/);
  assert.match(css, /:not\(#main \*,#pane-side \*\)\{display:none!important\}$/);
});

test('waits for the page when there is no root element yet', () => {
  const p = page(undefined, false);
  p.run();
  assert.equal(p.styles.length, 0);
  p.document.documentElement = p.root;
  p.listeners.DOMContentLoaded();
  assert.equal(p.styles.length, 1);
});

test('other sites are left alone', () => {
  const p = page('https://example.com');
  p.run();
  assert.equal(p.styles.length, 0);
  assert.deepEqual(p.listeners, {});
});
