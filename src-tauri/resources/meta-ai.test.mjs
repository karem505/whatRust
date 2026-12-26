// Run with: node --test src-tauri/resources/meta-ai.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./meta-ai.js', import.meta.url), 'utf8');
const MARK = 'data-wr-meta-ai';

// Just enough DOM for the script: tag, #id and [role="..."] selectors.
class El {
  constructor(tag, attrs = {}, ...children) {
    this.nodeType = 1; this.tag = tag; this.attrs = { ...attrs }; this.childNodes = [];
    for (const c of children) this.appendChild(typeof c === 'string' ? { nodeType: 3, data: c } : c);
  }
  appendChild(c) { c.parentElement = this; this.childNodes.push(c); return c; }
  set id(v) { this.attrs.id = v; }
  get id() { return this.attrs.id; }
  get textContent() { return this.childNodes.map((c) => (c.nodeType === 3 ? c.data : c.textContent)).join(''); }
  set textContent(v) { this.childNodes = []; this.appendChild({ nodeType: 3, data: v }); }
  hasAttribute(n) { return n in this.attrs; }
  setAttribute(n, v) { this.attrs[n] = v; }
  removeAttribute(n) { delete this.attrs[n]; }
  matches(sel) {
    return sel.split(',').some((s) => {
      if (s[0] === '#') return this.attrs.id === s.slice(1);
      const role = /^\[role="(.+)"\]$/.exec(s);
      return role ? this.attrs.role === role[1] : this.tag === s;
    });
  }
  closest(sel) { for (let e = this; e; e = e.parentElement) if (e.matches(sel)) return e; return null; }
  all() { return this.childNodes.filter((c) => c.nodeType === 1).flatMap((c) => [c, ...c.all()]); }
  querySelectorAll(sel) { return this.all().filter((e) => e.matches(sel)); }
}

function page({ origin = 'https://web.whatsapp.com', withRoot = true } = {}) {
  const root = new El('html'), listeners = {}, observers = [];
  const document = {
    head: null,
    documentElement: withRoot ? root : null,
    getElementById: (id) => root.all().find((e) => e.id === id) || null,
    createElement: (tag) => new El(tag),
    addEventListener(ev, fn) { listeners[ev] = fn; },
  };
  const window = { location: { origin } };
  class MutationObserver {
    constructor(fn) { this.fn = fn; }
    observe() { observers.push(this.fn); }
  }
  const run = () => runInNewContext(source, { window, document, MutationObserver });
  const emit = (r) => observers.forEach((fn) => fn([{ addedNodes: [], ...r }]));
  const add = (el, parent = root) => {
    parent.appendChild(el);
    emit({ type: 'childList', target: parent, addedNodes: [el] });
    return el;
  };
  const styles = () => root.all().filter((e) => e.tag === 'style');
  return { document, root, listeners, observers, run, emit, add, styles };
}

const tile = (text) => new El('button', {}, new El('div', {}, text));

test('adds one stylesheet for labelled and marked buttons outside chats and lists', () => {
  const p = page();
  p.run();
  p.listeners.DOMContentLoaded();
  p.run();
  assert.equal(p.styles().length, 1);
  assert.equal(p.observers.length, 1);
  const css = p.styles()[0].textContent;
  assert.match(css, /^:is\(button,\[role="button"\]\):is\(\[data-wr-meta-ai\],/);
  assert.match(css, /\[aria-label\*="Meta AI"\]/);
  assert.match(css, /:not\(:is\(#main,#pane-side,.*\) \*\)\{display:none!important\}$/);
});

test('waits for the page when there is no root element yet', () => {
  const p = page({ withRoot: false });
  p.run();
  assert.equal(p.styles().length, 0);
  p.document.documentElement = p.root;
  p.listeners.DOMContentLoaded();
  assert.equal(p.styles().length, 1);
});

test('marks the "Ask Meta AI" tile in any language and leaves the other tiles', () => {
  const p = page();
  p.run();
  const row = p.add(new El('div', {}, tile('Wyślij dokument'), tile('Zapytaj Meta AI'), tile("Meta AI'ye sor")));
  assert.deepEqual(row.childNodes.map((b) => b.hasAttribute(MARK)), [false, true, true]);
});

test('chats, list rows and long texts are left alone', () => {
  const p = page();
  p.run();
  for (const parent of [new El('div', { id: 'main' }), new El('div', { id: 'pane-side' }), new El('div', { role: 'listitem' })]) {
    p.add(parent);
    assert.equal(p.add(tile('Meta AI'), parent).hasAttribute(MARK), false);
  }
  assert.equal(p.add(tile('A long text that only happens to mention Meta AI somewhere')).hasAttribute(MARK), false);
});

test('a button reused for something else is shown again', () => {
  const p = page();
  p.run();
  const b = p.add(tile('Ask Meta AI'));
  assert.equal(b.hasAttribute(MARK), true);
  const text = b.childNodes[0].childNodes[0];
  text.data = 'Add contact';
  p.emit({ type: 'characterData', target: text });
  assert.equal(b.hasAttribute(MARK), false);
});

test('other sites are left alone', () => {
  const p = page({ origin: 'https://example.com' });
  p.run();
  assert.equal(p.styles().length, 0);
  assert.equal(p.observers.length, 0);
  assert.deepEqual(p.listeners, {});
});
