// Run with: node --test src-tauri/resources/media-session.test.mjs
// media.js section 8 (Linux): normalizes navigator.mediaSession so WebKitGTK's
// MPRIS publisher shows the active account instead of the web-process name
// (issue #226, item 15). A small fake MediaSession; the engine behaviour was
// verified against WebKitGTK's MediaSessionManager.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./media.js', import.meta.url), 'utf8');

function harness({ account = 'Work' } = {}) {
  const logs = [];
  class Event {
    constructor(type, trusted = false) { this.type = type; this.isTrusted = trusted; this.stopped = false; }
    stopImmediatePropagation() { this.stopped = true; }
  }
  class Element {
    constructor(tag) { this.tagName = String(tag).toUpperCase(); this.attrs = {}; this.listeners = []; }
    getAttribute(n) { return n in this.attrs ? this.attrs[n] : null; }
    setAttribute(n, v) { this.attrs[n] = String(v); }
    removeAttribute(n) { delete this.attrs[n]; }
    addEventListener(type, fn, capture) { this.listeners.push({ type, fn, capture: !!capture }); }
    removeEventListener(type, fn) { this.listeners = this.listeners.filter(l => !(l.type === type && l.fn === fn)); }
    dispatchEvent(e) {
      e.target = this;
      this.listeners.filter(l => l.type === e.type).forEach(l => { if (!e.stopped) l.fn.call(this, e); });
      return true;
    }
  }
  class HTMLMediaElement extends Element {
    constructor(tag) {
      super(tag);
      this._src = ''; this._preload = 'auto'; this._rs = 0; this._t = 0; this._paused = true;
      this.srcObject = null; this.duration = 3;
    }
    get src() { return this._src; } set src(v) { this._src = String(v); }
    get preload() { return this._preload; } set preload(v) { this._preload = String(v); }
    get readyState() { return this._rs; }
    get currentTime() { return this._t; } set currentTime(v) { this._t = Number(v); }
    get paused() { return this._paused; }
    play() { this._paused = false; return Promise.resolve(); }
    pause() { this._paused = true; }
    load() {}
  }
  class HTMLAudioElement extends HTMLMediaElement { constructor() { super('audio'); } }
  class HTMLVideoElement extends HTMLMediaElement { constructor() { super('video'); } }
  class HTMLImageElement extends Element { constructor() { super('img'); this._src = ''; } get src() { return this._src; } set src(v) { this._src = String(v); } }

  class MediaMetadata {
    constructor(init = {}) {
      this.title = init.title || '';
      this.artist = init.artist || '';
      this.album = init.album || '';
      this.artwork = init.artwork || [];
    }
  }
  class MediaSession {
    constructor() { this._metadata = null; this._playbackState = 'none'; }
    get metadata() { return this._metadata; }
    set metadata(v) { this._metadata = v; }
    get playbackState() { return this._playbackState; }
    set playbackState(v) { this._playbackState = v; }
  }
  const mediaSession = new MediaSession();

  const listeners = {};
  const document = {
    addEventListener(type, fn) { (listeners[type] ||= []).push(fn); },
    createElement(tag) { return tag === 'video' ? new HTMLVideoElement() : tag === 'audio' ? new HTMLAudioElement() : new HTMLImageElement(); },
    dispatchEvent(e) { (listeners[e.type] || []).forEach(fn => fn(e)); return true; },
  };
  let n = 0;
  const URL = { createObjectURL: () => 'blob:https://web.whatsapp.com/' + (++n), revokeObjectURL() {} };
  const window = {
    location: { origin: 'https://web.whatsapp.com' },
    top: {},
    navigator: { mediaSession },
    MediaMetadata,
    __whatrustMediaAccount: account,
    __TAURI__: { core: { invoke: (cmd, args) => { logs.push(args.msg); return Promise.resolve(); } } },
  };
  runInNewContext(source, {
    window, document, URL, Event, Element, HTMLMediaElement, HTMLAudioElement, HTMLVideoElement,
    HTMLImageElement, MediaMetadata, MediaSession, MutationObserver: class { observe() {} disconnect() {} },
    WeakSet, WeakMap, Map, Set, Object, String, Number, Array, Date, Promise, Proxy, Reflect,
    Error, TypeError, DOMException, isFinite, setTimeout: () => 0, clearTimeout() {},
  });
  const fire = (type, el, trusted = true) => document.dispatchEvent(Object.assign(new Event(type, trusted), { target: el }));
  return { mediaSession, MediaMetadata, HTMLAudioElement, HTMLVideoElement, fire, logs };
}

test('generic engine titles are replaced with the active account', () => {
  const { mediaSession, MediaMetadata } = harness({ account: 'Work' });
  mediaSession.metadata = new MediaMetadata({ title: 'WebKitWebProcess', artist: '', album: '' });
  assert.equal(mediaSession.metadata.title, 'Work');
  assert.equal(mediaSession.metadata.artist, 'Work');
  assert.equal(mediaSession.metadata.album, 'whatRust');
});

test('the page title is kept and the account is folded into the artist', () => {
  const { mediaSession, MediaMetadata } = harness({ account: 'Work' });
  mediaSession.metadata = new MediaMetadata({ title: 'Alice', artist: 'Narration', album: '' });
  assert.equal(mediaSession.metadata.title, 'Alice');
  assert.equal(mediaSession.metadata.artist, 'Work — Narration');
  assert.equal(mediaSession.metadata.album, 'whatRust');
  mediaSession.metadata = new MediaMetadata({ title: 'Alice', artist: 'Work — Call', album: 'Chat' });
  assert.equal(mediaSession.metadata.artist, 'Work — Call', 'never duplicates the account');
  assert.equal(mediaSession.metadata.album, 'Chat', 'a real album is preserved');
});

test('playbackState only ever carries the three MediaSession values', () => {
  const { mediaSession } = harness();
  mediaSession.playbackState = 'playing';
  assert.equal(mediaSession.playbackState, 'playing');
  mediaSession.playbackState = 'stalled';
  assert.equal(mediaSession.playbackState, 'none');
});

test('a voice note with no page metadata gets account metadata while playing', () => {
  const { mediaSession, HTMLAudioElement, fire } = harness({ account: 'Work' });
  const voice = new HTMLAudioElement();
  fire('play', voice);
  assert.equal(mediaSession.metadata.title, 'Work');
  assert.equal(mediaSession.metadata.artist, 'Work');
  assert.equal(mediaSession.playbackState, 'playing');
  fire('pause', voice);
  assert.equal(mediaSession.metadata, null, 'the fallback player is removed');
  assert.equal(mediaSession.playbackState, 'paused');
});

test('untrusted alert events never create a phantom media player', () => {
  const { mediaSession, HTMLAudioElement, fire } = harness({ account: 'Work' });
  const alert = new HTMLAudioElement();
  fire('play', alert, false);
  assert.equal(mediaSession.metadata, null);
  assert.equal(mediaSession.playbackState, 'none');
});

test('video playback is tracked like audio', () => {
  const { mediaSession, HTMLVideoElement, fire } = harness({ account: 'Personal' });
  const video = new HTMLVideoElement();
  fire('playing', video);
  assert.equal(mediaSession.metadata.title, 'Personal');
  fire('ended', video);
  assert.equal(mediaSession.metadata, null);
});
