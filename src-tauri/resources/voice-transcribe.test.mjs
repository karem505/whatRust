// Run with: node --test src-tauri/resources/voice-transcribe.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./voice-transcribe.js', import.meta.url), 'utf8');

class Element {
  constructor(tag) { this.tag = tag; this.children = []; this.listeners = {}; this.attributes = {}; this.parent = null; }
  get isConnected() { return !!this.parent; }
  setAttribute(name, value) { this.attributes[name] = value; }
  addEventListener(name, fn) { this.listeners[name] = fn; }
  appendChild(child) { child.parent = this; this.children.push(child); return child; }
  replaceChildren(...children) { this.children = []; children.forEach((c) => this.appendChild(c)); }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); this.parent = null; }
  attachShadow() { this.shadow = new Element('shadow'); return this.shadow; }
  all() { return this.children.flatMap((c) => [c, ...c.all()]); }
}

function page({ origin = 'https://web.whatsapp.com', lang = 'en', audio, decodeFails = false, invoke } = {}) {
  class HTMLMediaElement { constructor(src = '') { this.src = src; this.currentSrc = src; this.plays = 0; } play() { this.plays++; return 'played'; } }
  class HTMLAudioElement extends HTMLMediaElement {}
  class HTMLVideoElement extends HTMLMediaElement {}
  const calls = [], fetched = [], copied = [];
  const body = new Element('body');
  const decoded = audio || { duration: 0.0002, length: 3, numberOfChannels: 2, getChannelData: (c) => c ? [0, -1, 1] : [1, -1, 1] };
  const context = {
    HTMLMediaElement, HTMLAudioElement, Promise, Error, String, Math, DataView, ArrayBuffer, Blob,
    document: { body, createElement: (tag) => new Element(tag) },
    navigator: { clipboard: { writeText: async (t) => { copied.push(t); } } },
    fetch: async (url) => { fetched.push(url); return { blob: async () => new Blob(['opus']) }; },
    OfflineAudioContext: class {
      constructor(channels, length, rate) { this.rate = rate; }
      async decodeAudioData() { assert.equal(this.rate, 16000); if (decodeFails) throw new Error('codec'); return decoded; }
    },
    FileReader: class {
      readAsDataURL(blob) {
        blob.arrayBuffer().then((b) => { this.result = 'data:application/octet-stream;base64,' + Buffer.from(b).toString('base64'); this.onload(); });
      }
    },
  };
  context.window = {
    location: { origin }, __WR_LANG: lang,
    __TAURI__: { core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return invoke ? invoke() : 'hello'; } } },
  };
  runInNewContext(source, context);
  const card = () => body.children[0]?.shadow.children.find((c) => c.tag === 'div');
  const find = (className) => card()?.all().find((c) => c.className === className);
  const settle = async () => { for (let i = 0; i < 20; i++) await new Promise((r) => setImmediate(r)); };
  return {
    HTMLAudioElement, HTMLVideoElement, calls, fetched, copied, body, card, find, settle,
    click: async (className) => { find(className).listeners.click(); await settle(); },
  };
}

test('playing a voice message offers to transcribe it and sends nothing yet', async () => {
  const p = page();
  const voice = new p.HTMLAudioElement('blob:https://web.whatsapp.com/1');
  assert.equal(voice.play(), 'played');
  await p.settle();
  assert.equal(p.find('offer').textContent, 'Transcribe voice message');
  assert.deepEqual(p.fetched, ['blob:https://web.whatsapp.com/1']);
  assert.equal(p.calls.length, 0);
});

test('alert tones and videos are ignored', () => {
  const p = page();
  new p.HTMLAudioElement('https://static.whatsapp.net/tone.mp3').play();
  new p.HTMLVideoElement('blob:https://web.whatsapp.com/video').play();
  assert.equal(p.body.children.length, 0);
  assert.equal(p.fetched.length, 0);
});

test('the audio goes out as a 16 kHz mono WAV and the text comes back', async () => {
  const p = page({ invoke: () => 'مرحبا <b>' });
  new p.HTMLAudioElement('blob:1').play();
  await p.click('offer');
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
  await p.click('copy');
  assert.deepEqual(p.copied, ['مرحبا <b>']);
  assert.equal(p.find('copy').textContent, 'Copied');
});

test('a second message does not interrupt a running transcription', async () => {
  let finish;
  const p = page({ invoke: () => new Promise((r) => { finish = r; }) });
  new p.HTMLAudioElement('blob:1').play();
  await p.click('offer');
  assert.equal(p.find('text').textContent, 'Transcribing…');
  assert.equal(p.find('close'), undefined);
  new p.HTMLAudioElement('blob:2').play();
  assert.deepEqual(p.fetched, ['blob:1']);
  finish('done');
  await p.settle();
  assert.equal(p.find('text').textContent, 'done');
  new p.HTMLAudioElement('blob:2').play();
  assert.ok(p.find('offer'));
});

test('failures are shown and can be retried', async () => {
  const p = page({ invoke: () => { throw 'The transcription command failed.'; } });
  new p.HTMLAudioElement('blob:1').play();
  await p.click('offer');
  assert.equal(p.card().className, 'card failed');
  assert.equal(p.find('text').textContent, 'The transcription command failed.');
  await p.click('offer');
  assert.equal(p.calls.length, 2);
});

test('unreadable and overlong audio never reaches Rust', async () => {
  const bad = page({ decodeFails: true });
  new bad.HTMLAudioElement('blob:1').play();
  await bad.click('offer');
  assert.equal(bad.find('text').textContent, 'This audio could not be read.');
  assert.equal(bad.calls.length, 0);
  const long = page({ audio: { duration: 901 } });
  new long.HTMLAudioElement('blob:1').play();
  await long.click('offer');
  assert.equal(long.find('text').textContent, 'The audio is longer than 15 minutes.');
  assert.equal(long.calls.length, 0);
});

test('silence is reported and the card closes', async () => {
  const p = page({ invoke: () => '', lang: 'ar' });
  new p.HTMLAudioElement('blob:1').play();
  assert.equal(p.find('offer').textContent, 'تحويل الرسالة الصوتية إلى نص');
  await p.click('offer');
  assert.equal(p.find('text').textContent, 'لم يتم التعرف على كلام.');
  await p.click('close');
  assert.equal(p.body.children.length, 0);
});

test('does nothing on other sites', () => {
  const p = page({ origin: 'https://example.org' });
  new p.HTMLAudioElement('blob:1').play();
  assert.equal(p.body.children.length, 0);
});
