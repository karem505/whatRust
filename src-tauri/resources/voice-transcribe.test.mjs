// Run with: node --test src-tauri/resources/voice-transcribe.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./voice-transcribe.js', import.meta.url), 'utf8');

class Element {
  constructor(tag) {
    this.tagName = String(tag).toUpperCase();
    this.style = {};
    this.className = '';
    this.textContent = '';
    this.children = [];
    this.parentNode = null;
    this.attributes = {};
    this.listeners = {};
    this.rect = null;
    this.hidden = false;
  }
  get parentElement() { return this.parentNode; }
  get parent() { return this.parentNode; }
  get isConnected() {
    let el = this;
    while (el) {
      if (el.tagName === 'BODY' || el.tagName === 'HTML') return true;
      el = el.parentNode;
    }
    return false;
  }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  getAttribute(name) { return name in this.attributes ? this.attributes[name] : null; }
  removeAttribute(name) { delete this.attributes[name]; }
  addEventListener(name, fn, options) {
    (this.listeners[name] ||= []).push({ fn, options });
  }
  removeEventListener(name, fn) {
    this.listeners[name] = (this.listeners[name] || []).filter((l) => l.fn !== fn);
  }
  appendChild(child) {
    if (child.parentNode) child.parentNode.removeChild(child);
    child.parentNode = this;
    this.children.push(child);
    return child;
  }
  removeChild(child) {
    const i = this.children.indexOf(child);
    if (i >= 0) this.children.splice(i, 1);
    child.parentNode = null;
    return child;
  }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
  contains(node) {
    if (node === this) return true;
    return this.children.some((c) => c.contains(node));
  }
  attachShadow() {
    const shadow = new Element('shadow');
    shadow.host = this;
    this.shadow = shadow;
    return shadow;
  }
  getBoundingClientRect() {
    const r = this.rect || { left: 0, top: 0, width: 0, height: 0 };
    if (r.right == null) r.right = r.left + r.width;
    if (r.bottom == null) r.bottom = r.top + r.height;
    return r;
  }
  all() {
    return this.children.flatMap((c) => [c, ...c.all()]);
  }
}

function page({
  origin = 'https://web.whatsapp.com', lang = 'en', chat = null,
  decodeFails = false, audio = null, invoke = null, fetchFails = false,
} = {}) {
  const calls = [], fetched = [], copied = [], timers = [];
  const mutationObservers = [], resizeObservers = [], intersectionObservers = [];
  const body = new Element('body');
  const documentElement = new Element('html');
  body.parentNode = documentElement;
  const head = new Element('head');
  let main = null;
  if (chat) {
    main = new Element('main');
    main.id = 'main';
    main.style.overflowY = 'auto';
    main.rect = { left: chat.left, top: chat.top || 0, width: chat.width, height: chat.height || 600 };
  }
  const documentListeners = {};
  const windowListeners = {};
  const blobs = [];
  const decoded = audio || { duration: 0.0002, length: 3, numberOfChannels: 2, getChannelData: (c) => c ? [0, -1, 1] : [1, -1, 1] };

  class MutationObserver {
    constructor(fn) { this.fn = fn; this.observed = []; mutationObservers.push(this); }
    observe(target, options) { this.observed.push({ target, options }); }
    disconnect() { this.observed = []; }
  }
  class ResizeObserver {
    constructor(fn) { this.fn = fn; this.observed = []; resizeObservers.push(this); }
    observe(el) { this.observed.push(el); }
    unobserve(el) { this.observed = this.observed.filter((x) => x !== el); }
    disconnect() { this.observed = []; }
  }
  class IntersectionObserver {
    constructor(fn, options) { this.fn = fn; this.options = options; this.observed = []; intersectionObservers.push(this); }
    observe(el) { this.observed.push(el); }
    unobserve(el) { this.observed = this.observed.filter((x) => x !== el); }
    disconnect() { this.observed = []; }
  }
  let nextBlob = 0;
  const URL = {
    createObjectURL: (blob) => { blobs.push(blob); nextBlob++; return 'blob:https://web.whatsapp.com/' + nextBlob; },
    revokeObjectURL: () => {},
  };
  const fetch = async (url) => {
    fetched.push(url);
    if (fetchFails) throw new Error('revoked');
    return { blob: async () => new Blob(['opus']) };
  };
  const document = {
    body, documentElement, head,
    createElement: (tag) => new Element(tag),
    addEventListener: (name, fn, options) => { (documentListeners[name] ||= []).push({ fn, options }); },
    querySelector: (selector) => (selector === '#main' ? main : null),
    querySelectorAll: (selector) => (selector === 'audio' ? body.all().filter((el) => el.tagName === 'AUDIO' && el.isConnected) : []),
  };
  const context = {
    HTMLMediaElement: class {}, HTMLAudioElement: class extends Element {}, HTMLVideoElement: class {},
    Promise, Error, String, Math, DataView, ArrayBuffer, Blob, Map, Set, Array, Object, Number, isFinite,
    MutationObserver, ResizeObserver, IntersectionObserver, URL, fetch,
    setTimeout: (fn, ms) => { timers.push({ fn, ms, live: true }); return timers.length; },
    clearTimeout: (id) => { if (timers[id - 1]) timers[id - 1].live = false; },
    getComputedStyle: (el) => el.style,
    document,
    navigator: { clipboard: { writeText: async (t) => { copied.push(t); } } },
    OfflineAudioContext: class {
      constructor(channels, length, rate) { this.rate = rate; }
      async decodeAudioData() { assert.equal(this.rate, 16000); if (decodeFails) throw new Error('codec'); return decoded; }
    },
    FileReader: class {
      readAsDataURL(blob) {
        blob.arrayBuffer().then((b) => {
          this.result = 'data:application/octet-stream;base64,' + Buffer.from(b).toString('base64');
          this.onload();
        });
      }
    },
  };
  context.window = {
    addEventListener: (name, fn, options) => { (windowListeners[name] ||= []).push({ fn, options }); },
    location: { origin }, __WR_LANG: lang, URL,
    __TAURI__: { core: { invoke: async (cmd, args) => {
      calls.push({ cmd, args });
      return invoke ? invoke() : 'hello';
    } } },
  };
  runInNewContext(source, context);

  const makeAudio = (src, rect = { left: 320, top: 100, width: 100, height: 40 }) => {
    const a = new Element('audio');
    a.src = src;
    a.currentSrc = src;
    a.rect = { ...rect };
    return a;
  };
  const makeContainer = (rect = { left: 300, top: 0, width: 500, height: 600 }) => {
    const c = new Element('div');
    c.style.overflowY = 'auto';
    c.rect = { ...rect };
    return c;
  };
  const host = () => body.children.find((c) => c.getAttribute && c.getAttribute('data-whatrust') === 'voice');
  const root = () => host()?.shadow || host();
  const buttons = () => (root()?.children || []).filter((c) => c.tagName === 'BUTTON' && c.className === 'transcribe');
  const card = () => (root()?.children || []).find((c) => c.tagName === 'DIV' && /\bcard\b/.test(c.className));
  const find = (className) => card()?.all().find((c) => c.className === className);
  const fireMutation = () => mutationObservers.slice().forEach((o) => o.fn([]));
  const fireResize = () => resizeObservers.slice().forEach((o) => o.fn([{ target: o.observed[0] }]));
  const fireIntersection = (target, isIntersecting) => intersectionObservers.slice().forEach((o) => o.fn([{ target, isIntersecting }]));
  const fireScroll = (container) => {
    for (const l of (container.listeners.scroll || [])) l.fn({ type: 'scroll' });
    for (const l of (documentListeners.scroll || [])) l.fn({ type: 'scroll' });
  };
  const click = async (el) => {
    for (const l of (el.listeners.click || [])) l.fn({ preventDefault() {}, stopPropagation() {} });
    await settle();
  };
  const settle = async () => { for (let i = 0; i < 30; i++) await new Promise((r) => setImmediate(r)); };
  const mount = (audioEl, container) => {
    body.appendChild(container);
    container.appendChild(audioEl);
    fireMutation();
    return audioEl;
  };
  return {
    body, main, makeAudio, makeContainer, mount, host, root, buttons, card, find, click, settle,
    fireMutation, fireResize, fireIntersection, fireScroll, calls, fetched, copied, timers,
    blobs, mutationObservers, resizeObservers, intersectionObservers, URL, request: async (url = 'blob:1') => {
      const container = makeContainer();
      const audio = makeAudio(url);
      mount(audio, container);
      await click(buttons()[0]);
      return audio;
    },
  };
}

test('does nothing on other sites', () => {
  const p = page({ origin: 'https://example.org' });
  const container = p.makeContainer();
  const audio = p.makeAudio('blob:1');
  p.body.appendChild(container);
  container.appendChild(audio);
  assert.equal(p.mutationObservers.length, 0);
  assert.equal(p.buttons().length, 0);
});

test('renders nothing until an audio element exists', () => {
  const p = page();
  const text = new Element('div');
  p.body.appendChild(text);
  p.fireMutation();
  assert.equal(p.host(), undefined);
  assert.equal(p.buttons().length, 0);
});

test('an audio element gets a floating Transcribe button before it plays', () => {
  const p = page();
  const container = p.makeContainer();
  const audio = p.makeAudio('blob:1');
  p.mount(audio, container);
  const list = p.buttons();
  assert.equal(list.length, 1);
  assert.equal(list[0].textContent, 'Transcribe');
  assert.equal(list[0].style.pointerEvents, 'auto');
  assert.equal(p.host().style.pointerEvents, 'none');
  assert.equal(audio.plays || 0, 0);
});

test('incoming buttons pin right and outgoing buttons pin left using container geometry', () => {
  const p = page();
  const container = p.makeContainer({ left: 300, top: 0, width: 500, height: 600 });
  const incoming = p.makeAudio('blob:1', { left: 320, top: 100, width: 100, height: 40 });
  const outgoing = p.makeAudio('blob:2', { left: 560, top: 200, width: 140, height: 40 });
  p.mount(incoming, container);
  container.appendChild(outgoing);
  p.fireMutation();
  const [inBtn, outBtn] = p.buttons();
  assert.equal(inBtn.getAttribute('data-side'), 'incoming');
  assert.equal(inBtn.style.left, '776px');
  assert.equal(inBtn.style.top, '120px');
  assert.equal(inBtn.style.transform, 'translate(-100%,-50%)');
  assert.equal(outBtn.getAttribute('data-side'), 'outgoing');
  assert.equal(outBtn.style.left, '324px');
  assert.equal(outBtn.style.top, '220px');
  assert.equal(outBtn.style.transform, 'translate(0,-50%)');
});

test('sidebar resize and scrolling reposition buttons without overlapping', () => {
  const p = page();
  const container = p.makeContainer({ left: 300, top: 0, width: 500, height: 600 });
  const audio = p.makeAudio('blob:1', { left: 320, top: 100, width: 100, height: 40 });
  p.mount(audio, container);
  container.rect = { left: 200, top: 0, width: 500, height: 600 };
  audio.rect = { left: 220, top: 150, width: 100, height: 40 };
  p.fireResize();
  const btn = p.buttons()[0];
  assert.equal(btn.style.left, '676px');
  assert.equal(btn.style.top, '170px');
  audio.rect = { left: 220, top: 300, width: 100, height: 40 };
  p.fireScroll(container);
  assert.equal(btn.style.top, '320px');
});

test('buttons hide when scrolled outside the container or not intersecting', () => {
  const p = page();
  const container = p.makeContainer({ left: 300, top: 0, width: 500, height: 600 });
  const audio = p.makeAudio('blob:1', { left: 320, top: 700, width: 100, height: 40 });
  p.mount(audio, container);
  const btn = p.buttons()[0];
  assert.equal(btn.hidden, true);
  audio.rect = { left: 320, top: 100, width: 100, height: 40 };
  p.fireScroll(container);
  assert.equal(btn.hidden, false);
  p.fireIntersection(audio, false);
  assert.equal(btn.hidden, true);
  p.fireIntersection(audio, true);
  assert.equal(btn.hidden, false);
});

test('audio added or removed later is reconciled in the overlay only', () => {
  const p = page();
  const container = p.makeContainer();
  p.body.appendChild(container);
  const audio = p.makeAudio('blob:1');
  container.appendChild(audio);
  p.fireMutation();
  assert.equal(p.buttons().length, 1);
  audio.remove();
  p.fireMutation();
  assert.equal(p.buttons().length, 0);
  assert.equal(p.host(), undefined);
  assert.equal(container.children.length, 0);
});

test('the audio goes out as a 16 kHz mono WAV and the text comes back', async () => {
  const p = page({ invoke: () => 'مرحبا <b>' });
  await p.request();
  assert.equal(p.calls.length, 1);
  assert.equal(p.calls[0].cmd, 'transcribe_voice');
  const wav = Buffer.from(p.calls[0].args.wav, 'base64');
  assert.equal(wav.toString('latin1', 0, 4) + wav.toString('latin1', 8, 16), 'RIFFWAVEfmt ');
  assert.equal(wav.readUInt32LE(4), wav.length - 8);
  assert.equal(wav.readUInt16LE(22), 1);
  assert.equal(wav.readUInt32LE(24), 16000);
  assert.equal(wav.readUInt32LE(40), 6);
  assert.deepEqual([44, 46, 48].map((at) => wav.readInt16LE(at)), [16384, -32767, 32767]);
  assert.equal(p.find('text').textContent, 'مرحبا <b>');
  assert.equal(p.find('text').dir, 'auto');
  await p.click(p.find('copy'));
  assert.deepEqual(p.copied, ['مرحبا <b>']);
  assert.equal(p.find('copy').textContent, 'Copied');
  p.timers.find((t) => t.ms === 700 && t.live).fn();
  assert.equal(p.card(), undefined);
  assert.equal(p.buttons().length, 1);
});

test('a Blob captured from URL.createObjectURL is used when fetching the src fails', async () => {
  const p = page({ fetchFails: true, invoke: () => 'from blob' });
  const url = p.URL.createObjectURL(new Blob(['opus']));
  await p.request(url);
  assert.deepEqual(p.fetched, [url]);
  assert.equal(p.calls.length, 1);
  assert.equal(p.find('text').textContent, 'from blob');
});

test('a second message does not interrupt a running transcription', async () => {
  let finish;
  const p = page({ invoke: () => new Promise((r) => { finish = r; }) });
  const container = p.makeContainer();
  const first = p.makeAudio('blob:1');
  const second = p.makeAudio('blob:2');
  p.mount(first, container);
  container.appendChild(second);
  p.fireMutation();
  await p.click(p.buttons()[0]);
  assert.equal(p.find('text').textContent, 'Transcribing…');
  assert.equal(p.find('close'), undefined);
  await p.click(p.buttons()[1]);
  assert.deepEqual(p.fetched, ['blob:1']);
  finish('done');
  await p.settle();
  assert.equal(p.find('text').textContent, 'done');
  await p.click(p.buttons()[1]);
  assert.deepEqual(p.fetched, ['blob:1', 'blob:2']);
});

test('failures are shown and can be retried', async () => {
  const p = page({ invoke: () => { throw 'The transcription command failed.'; } });
  await p.request();
  assert.equal(p.card().className, 'card failed');
  assert.equal(p.find('text').textContent, 'The transcription command failed.');
  await p.click(p.find('retry'));
  assert.equal(p.calls.length, 2);
});

test('unreadable and overlong audio never reaches Rust', async () => {
  const bad = page({ decodeFails: true });
  await bad.request();
  assert.equal(bad.find('text').textContent, 'This audio could not be read.');
  assert.equal(bad.calls.length, 0);
  const long = page({ audio: { duration: 901 } });
  await long.request();
  assert.equal(long.find('text').textContent, 'The audio is longer than 15 minutes.');
  assert.equal(long.calls.length, 0);
});

test('silence is reported and the card closes without removing the button', async () => {
  const p = page({ invoke: () => '', lang: 'ar' });
  await p.request();
  assert.equal(p.find('text').textContent, 'لم يتم التعرف على كلام.');
  await p.click(p.find('close'));
  assert.equal(p.card(), undefined);
  assert.equal(p.buttons().length, 1);
});

test('the card stays inside the chat', async () => {
  const p = page({ chat: { left: 500, width: 400 } });
  const container = p.main;
  const audio = p.makeAudio('blob:1', { left: 520, top: 100, width: 100, height: 40 });
  p.mount(audio, container);
  await p.click(p.buttons()[0]);
  assert.equal(p.card().style.right, 'auto');
  assert.equal(p.card().style.left, '524px');
  assert.equal(p.card().style.maxWidth, '352px');
});
