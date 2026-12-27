// Run with: node --test src-tauri/resources/sidebar-resize.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./sidebar-resize.js', import.meta.url), 'utf8');

class MockElement {
  constructor(tag, id = '') {
    this.tagName = tag.toUpperCase();
    this.id = id;
    this.className = '';
    this.attrs = {};
    this.dataset = {};
    this.children = [];
    this.parentElement = null;
    this.parentNode = null;
    this.hidden = false;
    this.textContent = '';
    this.title = '';
    this.listeners = new Map();
    this.shadowRoot = null;
    this._computed = { display: 'block', visibility: 'visible', flexDirection: 'row', direction: 'ltr', position: 'static' };
    this._rectFn = () => ({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 });
    this._cssVars = new Map();
    this.style = {
      setProperty: (k, v) => { this._cssVars.set(k, String(v)); },
      removeProperty: (k) => { this._cssVars.delete(k); },
      getPropertyValue: (k) => this._cssVars.get(k) || '',
    };
  }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
    if (k === 'id') this.id = String(v);
    if (k === 'hidden') this.hidden = true;
  }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  removeAttribute(k) {
    delete this.attrs[k];
    if (k === 'hidden') this.hidden = false;
  }
  appendChild(child) {
    if (child.parentNode && child.parentNode.children) {
      const idx = child.parentNode.children.indexOf(child);
      if (idx >= 0) child.parentNode.children.splice(idx, 1);
    }
    child.parentNode = this;
    child.parentElement = this.tagName === '#SHADOW' ? null : this;
    this.children.push(child);
    return child;
  }
  remove() {
    if (this.parentNode && this.parentNode.children) {
      const idx = this.parentNode.children.indexOf(this);
      if (idx >= 0) this.parentNode.children.splice(idx, 1);
    }
    this.parentNode = null;
    this.parentElement = null;
  }
  contains(node) {
    let cur = node;
    while (cur) {
      if (cur === this) return true;
      cur = cur.parentNode;
    }
    return false;
  }
  attachShadow() {
    this.shadowRoot = new MockElement('#shadow');
    return this.shadowRoot;
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    this.listeners.get(type).add(fn);
  }
  removeEventListener(type, fn) {
    this.listeners.get(type)?.delete(fn);
  }
  dispatch(type, event = {}) {
    for (const fn of [...(this.listeners.get(type) || [])]) fn(event);
  }
  getBoundingClientRect() { return this._rectFn(); }
  setPointerCapture() {}
  releasePointerCapture() {}
}

function makeRect(left, top, width, height) {
  return { left, top, width, height, right: left + width, bottom: top + height };
}

function harness({
  origin = 'https://web.whatsapp.com',
  lang = 'en',
  storedWidth = null,
  containerWidth = 1100,
  containerHeight = 800,
  railWidth = 64,
  defaultSideWidth = 360,
  drawerWidth = 0,
  rtl = false,
  includeMain = true,
  earlyDocument = false,
  prevRelang = null,
  noCss = false,
} = {}) {
  const store = new Map(storedWidth != null ? [['whatrust.sidebarWidth.v1', String(storedWidth)]] : []);
  const html = new MockElement('html');
  const head = new MockElement('head');
  const body = new MockElement('body');
  html.appendChild(head);
  html.appendChild(body);

  const state = { containerWidth, containerHeight, railWidth, defaultSideWidth, drawerWidth, rtl };
  const overlays = [];

  const app = new MockElement('div', 'app');
  const two = new MockElement('div', 'two');
  two._computed = { display: 'flex', visibility: 'visible', flexDirection: 'row', direction: rtl ? 'rtl' : 'ltr', position: 'relative' };

  const rail = new MockElement('header', 'rail');
  const sideCol = new MockElement('section', 'list-col');
  const innerWrap = new MockElement('div', 'inner-wrap');
  const listHeader = new MockElement('header', 'list-header');
  const side = new MockElement('div', 'side');
  const paneSide = new MockElement('div', 'pane-side');
  const mainCol = new MockElement('div', 'main-col');
  const main = new MockElement('div', 'main');
  const drawer = new MockElement('div', 'drawer');

  function effectiveSideWidth() {
    if (html.getAttribute('data-wr-side-resized') === 'on') {
      const raw = html.style.getPropertyValue('--wr-side-width');
      const px = parseFloat(raw);
      if (Number.isFinite(px) && px > 0) return px;
    }
    return state.defaultSideWidth;
  }

  function layoutRects() {
    const h = state.containerHeight;
    const cw = state.containerWidth;
    const rw = state.railWidth;
    const dw = state.drawerWidth;
    const sw = effectiveSideWidth();
    const mw = Math.max(0, cw - rw - dw - sw);
    if (!state.rtl) {
      return {
        two: makeRect(0, 0, cw, h),
        rail: makeRect(0, 0, rw, h),
        side: makeRect(rw, 0, sw, h),
        main: makeRect(rw + sw, 0, mw, h),
        drawer: makeRect(rw + sw + mw, 0, dw, h),
      };
    }
    return {
      two: makeRect(0, 0, cw, h),
      rail: makeRect(cw - rw, 0, rw, h),
      side: makeRect(cw - rw - sw, 0, sw, h),
      main: makeRect(dw, 0, mw, h),
      drawer: makeRect(0, 0, dw, h),
    };
  }

  two._rectFn = () => layoutRects().two;
  rail._rectFn = () => layoutRects().rail;
  sideCol._rectFn = () => layoutRects().side;
  innerWrap._rectFn = () => layoutRects().side;
  side._rectFn = () => layoutRects().side;
  paneSide._rectFn = () => layoutRects().side;
  mainCol._rectFn = () => layoutRects().main;
  main._rectFn = () => layoutRects().main;
  drawer._rectFn = () => layoutRects().drawer;

  innerWrap.appendChild(listHeader);
  side.appendChild(paneSide);
  innerWrap.appendChild(side);
  sideCol.appendChild(innerWrap);
  if (includeMain) mainCol.appendChild(main);

  two.appendChild(rail);
  two.appendChild(sideCol);
  two.appendChild(mainCol);
  two.appendChild(drawer);
  app.appendChild(two);
  body.appendChild(app);

  const byId = new Map([
    ['app', app], ['two', two], ['rail', rail], ['list-col', sideCol],
    ['side', side], ['pane-side', paneSide], ['main-col', mainCol],
  ]);
  if (includeMain) byId.set('main', main);

  const docListeners = new Map();
  const winListeners = new Map();
  const timers = [];

  const document = {
    documentElement: earlyDocument ? null : html,
    head: earlyDocument ? null : head,
    body: earlyDocument ? null : body,
    createElement(tag) { return new MockElement(tag); },
    getElementById(id) {
      if (byId.has(id)) return byId.get(id);
      for (const c of [...head.children, ...body.children]) {
        if (c.id === id) return c;
      }
      return null;
    },
    querySelectorAll(sel) {
      if (sel.includes('dialog') || sel.includes('media-viewer')) return overlays;
      return [];
    },
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, new Set());
      docListeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      docListeners.get(type)?.delete(fn);
    },
  };

  class MockMutationObserver {
    constructor(cb) { this.cb = cb; }
    observe() {}
    disconnect() {}
    takeRecords() { return []; }
  }
  class MockResizeObserver {
    constructor(cb) { this.cb = cb; }
    observe() {}
    disconnect() {}
  }

  const window = {
    location: { origin },
    __WR_LANG: lang,
    __wrRelang: prevRelang,
    __WHATRUST_NO_CSS: noCss,
    MutationObserver: MockMutationObserver,
    ResizeObserver: MockResizeObserver,
    getComputedStyle(el) { return el._computed; },
    addEventListener(type, fn) {
      if (!winListeners.has(type)) winListeners.set(type, new Set());
      winListeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      winListeners.get(type)?.delete(fn);
    },
    dispatch(type, event = {}) {
      for (const fn of [...(winListeners.get(type) || [])]) fn(event);
    },
  };

  const sandbox = {
    window,
    document,
    getComputedStyle: window.getComputedStyle,
    MutationObserver: MockMutationObserver,
    ResizeObserver: MockResizeObserver,
    localStorage: {
      getItem: (k) => (store.has(k) ? store.get(k) : null),
      setItem: (k, v) => { store.set(k, String(v)); },
      removeItem: (k) => { store.delete(k); },
    },
    setTimeout(fn) { timers.push(fn); return timers.length; },
    clearTimeout() {},
    console,
  };

  runInNewContext(source, sandbox);

  function getHost() {
    return body.children.find((c) => c.id === '__whatrust_sidebar_resizer') || null;
  }
  function getHandle() {
    const h = getHost();
    return h && h.shadowRoot ? h.shadowRoot.children.find((c) => c.className === 'handle') : null;
  }

  return {
    window, document, html, head, body, state, store, overlays,
    sideCol, mainCol, side, main, drawer,
    docListeners, winListeners, sandbox,
    getHost, getHandle,
    flushTimers() { while (timers.length) timers.shift()(); },
  };
}

test('does nothing outside web.whatsapp.com', () => {
  const ctx = harness({ origin: 'https://example.com' });
  assert.equal(ctx.window.__whatrustSidebarResize, undefined);
  assert.equal(ctx.getHost(), null);
});

test('leaves default layout untouched and places handle without covering scrollbar', () => {
  const ctx = harness({ containerWidth: 1100, railWidth: 64, defaultSideWidth: 360 });
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), null);
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '');
  assert.equal(ctx.sideCol.getAttribute('data-wr-side-pane'), '1');
  assert.equal(ctx.mainCol.getAttribute('data-wr-main-pane'), '1');

  const host = ctx.getHost();
  assert.ok(host, 'resizer host is attached to document.body');
  assert.equal(host.hidden, false);
  // Seam is at 64 + 360 = 424; handle starts at seamX - 1 = 423 (1px in sidebar, 6px in main).
  assert.equal(host.style.left, '423px');
  assert.equal(host.style.top, '0px');
  assert.equal(host.style.height, '800px');
});

test('running twice installs only one host and one stylesheet', () => {
  const ctx = harness();
  runInNewContext(source, ctx.sandbox);
  assert.equal(ctx.body.children.filter((c) => c.id === '__whatrust_sidebar_resizer').length, 1);
  assert.equal(ctx.head.children.filter((c) => c.id === '__whatrust_sidebar_resize_style').length, 1);
});

test('works before a chat is opened (welcome pane without #main)', () => {
  const ctx = harness({ includeMain: false, defaultSideWidth: 380 });
  assert.equal(ctx.sideCol.getAttribute('data-wr-side-pane'), '1');
  assert.equal(ctx.mainCol.getAttribute('data-wr-main-pane'), '1');
  assert.equal(ctx.getHost().hidden, false);
  assert.equal(ctx.getHost().style.left, '443px'); // 64 + 380 - 1
});

test('dragging resizes live, clamps min/max, and persists on pointerup', () => {
  const ctx = harness({ containerWidth: 1100, railWidth: 64, defaultSideWidth: 360 });
  const handle = ctx.getHandle();

  // Secondary mouse button is ignored.
  handle.dispatch('pointerdown', { pointerType: 'mouse', button: 2, clientX: 424, pointerId: 1 });
  assert.equal(ctx.html.getAttribute('data-wr-side-dragging'), null);

  // Start primary drag at seam (x=424) and widen by +120px -> 480px.
  handle.dispatch('pointerdown', { pointerType: 'mouse', button: 0, clientX: 424, pointerId: 1 });
  assert.equal(ctx.html.getAttribute('data-wr-side-dragging'), 'on');

  ctx.window.dispatch('pointermove', { clientX: 544, pointerId: 1 });
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), 'on');
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '480px');
  assert.equal(ctx.store.has('whatrust.sidebarWidth.v1'), false, 'does not write storage mid-drag');

  // Clamp at minimum (260px).
  ctx.window.dispatch('pointermove', { clientX: 100, pointerId: 1 });
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '260px');

  // Clamp at maximum: combined = 1036, min(1036-260=776, floor(1036*0.65)=673) = 673px.
  ctx.window.dispatch('pointermove', { clientX: 1050, pointerId: 1 });
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '673px');

  // Settle at 440px and release.
  ctx.window.dispatch('pointermove', { clientX: 504, pointerId: 1 });
  ctx.window.dispatch('pointerup', { pointerId: 1 });
  assert.equal(ctx.html.getAttribute('data-wr-side-dragging'), null);
  assert.equal(ctx.store.get('whatrust.sidebarWidth.v1'), '440');
  assert.equal(ctx.window.__whatrustSidebarResize.getWidth(), 440);
});

test('clicking the divider without dragging does not lock in a custom width', () => {
  const ctx = harness({ defaultSideWidth: 360 });
  const handle = ctx.getHandle();
  handle.dispatch('pointerdown', { pointerType: 'mouse', button: 0, clientX: 424, pointerId: 2 });
  ctx.window.dispatch('pointermove', { clientX: 425, pointerId: 2 }); // < 2px jitter
  ctx.window.dispatch('pointerup', { pointerId: 2 });
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), null);
  assert.equal(ctx.store.has('whatrust.sidebarWidth.v1'), false);
});

test('pressing Escape during drag cancels and restores previous width', () => {
  const ctx = harness({ storedWidth: 420 });
  const handle = ctx.getHandle();
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '420px');

  handle.dispatch('pointerdown', { pointerType: 'mouse', button: 0, clientX: 484, pointerId: 3 });
  ctx.window.dispatch('pointermove', { clientX: 584, pointerId: 3 });
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '520px');

  ctx.window.dispatch('keydown', { key: 'Escape' });
  assert.equal(ctx.html.getAttribute('data-wr-side-dragging'), null);
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '420px');
  assert.equal(ctx.store.get('whatrust.sidebarWidth.v1'), '420');
});

test('double-clicking resets to WhatsApp default and clears storage', () => {
  const ctx = harness({ storedWidth: 460 });
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), 'on');
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '460px');

  ctx.getHandle().dispatch('dblclick', {});
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), null);
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '');
  assert.equal(ctx.store.has('whatrust.sidebarWidth.v1'), false);
  assert.equal(ctx.window.__whatrustSidebarResize.getWidth(), null);
});

test('saved width re-clamps for drawers or narrow windows without losing preference', () => {
  const ctx = harness({ containerWidth: 1100, railWidth: 64, storedWidth: 560 });
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '560px');

  // Open a 360px contact-info drawer: combined = 1100 - 64 - 360 = 676 -> max = 416.
  ctx.state.drawerWidth = 360;
  ctx.window.__whatrustSidebarResize.sync();
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '416px');
  assert.equal(ctx.window.__whatrustSidebarResize.getWidth(), 560);

  // Shrink window to minimum 560px (available = 496 < 520): pause override and hide handle.
  ctx.state.drawerWidth = 0;
  ctx.state.containerWidth = 560;
  ctx.window.__whatrustSidebarResize.sync();
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), null);
  assert.equal(ctx.getHost().hidden, true);
  assert.equal(ctx.window.__whatrustSidebarResize.getWidth(), 560);

  // Widen back to 1100px: full preferred 560px is restored automatically.
  ctx.state.containerWidth = 1100;
  ctx.window.__whatrustSidebarResize.sync();
  assert.equal(ctx.html.getAttribute('data-wr-side-resized'), 'on');
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '560px');
  assert.equal(ctx.getHost().hidden, false);
});

test('RTL layout places handle on left seam and dragging left widens sidebar', () => {
  const ctx = harness({ containerWidth: 1100, railWidth: 64, defaultSideWidth: 360, rtl: true });
  const host = ctx.getHost();
  const handle = ctx.getHandle();
  // Sidebar sits at [676..1036], left seam is 676, handle left = 676 - 6 = 670.
  assert.equal(host.getAttribute('data-rtl'), 'true');
  assert.equal(host.style.left, '670px');

  handle.dispatch('pointerdown', { pointerType: 'mouse', button: 0, clientX: 676, pointerId: 4 });
  ctx.window.dispatch('pointermove', { clientX: 576, pointerId: 4 }); // 100px left -> +100px width
  ctx.window.dispatch('pointerup', { pointerId: 4 });
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '460px');
  assert.equal(ctx.store.get('whatrust.sidebarWidth.v1'), '460');
  assert.equal(host.style.left, '570px'); // 576 - 6
});

test('hides handle while a modal dialog or media viewer covers the seam', () => {
  const ctx = harness({ containerWidth: 1100, railWidth: 64, defaultSideWidth: 360 });
  assert.equal(ctx.getHost().hidden, false);

  const modal = new MockElement('div');
  modal.setAttribute('role', 'dialog');
  modal._rectFn = () => makeRect(0, 0, 1100, 800);
  ctx.overlays.push(modal);
  ctx.window.__whatrustSidebarResize.sync();
  assert.equal(ctx.getHost().hidden, true);

  ctx.overlays.length = 0;
  ctx.window.__whatrustSidebarResize.sync();
  assert.equal(ctx.getHost().hidden, false);
});

test('defers cleanly when injected before <html> exists (WebView2)', () => {
  const ctx = harness({ earlyDocument: true, storedWidth: 400 });
  assert.equal(ctx.getHost(), null);
  assert.equal(ctx.docListeners.get('DOMContentLoaded')?.size, 1);

  ctx.document.documentElement = ctx.html;
  ctx.document.head = ctx.head;
  ctx.document.body = ctx.body;
  for (const fn of ctx.docListeners.get('DOMContentLoaded')) fn();
  assert.equal(ctx.html.style.getPropertyValue('--wr-side-width'), '400px');
  assert.equal(ctx.getHost().hidden, false);
});

test('chains onto existing __wrRelang and updates handle labels live', () => {
  let prevCalled = 0;
  const ctx = harness({ lang: 'pt-BR', prevRelang: () => { prevCalled++; } });
  const handle = ctx.getHandle();
  assert.match(handle.getAttribute('aria-label'), /Arraste para redimensionar/);

  ctx.window.__WR_LANG = 'en';
  ctx.window.__wrRelang();
  assert.equal(prevCalled, 1);
  assert.match(handle.getAttribute('aria-label'), /Drag to resize/);
});

test('no-CSS mode injects no sidebar stylesheet or divider', () => {
  const ctx = harness({ noCss: true });
  assert.equal(ctx.window.__whatrustSidebarResize, undefined);
  assert.equal(ctx.getHost(), null);
  assert.equal(ctx.head.children.length, 0);
});
