// Run with: node --test src-tauri/resources/notifications.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./bridge.js', import.meta.url), 'utf8');

function harness({ reject = false } = {}) {
  const calls = [], errors = [], intervals = [];
  const document = {
    title: '(3) WhatsApp', readyState: 'complete',
    querySelector: () => null, querySelectorAll: () => [],
    addEventListener() {},
  };
  const window = {
    location: { origin: 'https://web.whatsapp.com' }, addEventListener() {},
    ServiceWorkerRegistration: class {
      showNotification() {}
      getNotifications() {}
    },
    __TAURI__: { core: { invoke(cmd, args) {
      calls.push({ cmd, args });
      return reject ? Promise.reject('private message payload') : Promise.resolve();
    } } },
  };
  runInNewContext(source, {
    window, document, navigator: {},
    console: { warn: message => errors.push(message), error: message => errors.push(message), log() {} },
    MutationObserver: class { observe() {} },
    setInterval: (callback, delay) => { intervals.push({ callback, delay }); return 0; },
    setTimeout: () => 0, clearTimeout() {},
  });
  return { window, document, calls, errors, intervals };
}

test('page and service-worker registration notifications reach the custom Rust command', async () => {
  const { window, calls } = harness();
  new window.Notification('test A', { body: 'body A' });
  await new window.ServiceWorkerRegistration().showNotification('test B', { body: 'body B' });
  const notifications = calls.filter(c => c.cmd === 'notify');
  assert.equal(notifications.length, 2);
  assert.equal(notifications[0].args.title, 'test A');
  assert.equal(notifications[1].args.body, 'body B');
});

test('the two notification paths do not duplicate the same alert', async () => {
  const { window, calls } = harness();
  new window.Notification('same', { body: 'message' });
  await new window.ServiceWorkerRegistration().showNotification('same', { body: 'message' });
  assert.equal(calls.filter(c => c.cmd === 'notify').length, 1);
});

test('privacy blur masks both notification paths before they reach Rust', async () => {
  const { window, calls } = harness();
  window.__whatrustPrivacy = { mask: (title, options) => ({ title: 'WhatsApp', options: { body: 'New message' } }) };
  new window.Notification('Alice', { body: 'secret A', icon: 'data:image/png;base64,AAAA' });
  await new window.ServiceWorkerRegistration().showNotification('Bob', { body: 'secret B' });
  const sent = calls.filter(c => c.cmd === 'notify').map(c => c.args);
  assert.equal(sent.length, 1); // same masked text on both paths de-duplicates
  assert.deepEqual([sent[0].title, sent[0].body, sent[0].icon], ['WhatsApp', 'New message', undefined]);
  assert.ok(!JSON.stringify(calls).includes('secret'));
});

test('a throwing privacy mask never drops the notification', () => {
  const { window, calls } = harness();
  window.__whatrustPrivacy = { mask() { throw new Error('boom'); } };
  new window.Notification('Carol', { body: 'hello' });
  assert.equal(calls.filter(c => c.cmd === 'notify')[0].args.title, 'Carol');
});

test('unread initialization, changes and clearing reach Rust without repeating unchanged titles', () => {
  const { document, calls, intervals } = harness();
  const polls = intervals.filter(timer => timer.delay === 500).map(timer => timer.callback);
  const poll = () => polls.forEach(callback => { try { callback(); } catch {} });
  poll();
  document.title = '(4) WhatsApp'; poll();
  document.title = 'WhatsApp'; poll(); poll();
  assert.deepEqual(calls.filter(c => c.cmd === 'set_unread').map(c => c.args.title),
    ['(3) WhatsApp', '(4) WhatsApp', 'WhatsApp']);
});

test('IPC rejection is visible without logging private notification content', async () => {
  const { window, errors } = harness({ reject: true });
  new window.Notification('private title', { body: 'private body' });
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(errors.includes('[whatRust] notify was refused'));
  assert.ok(errors.includes('[whatRust] set_unread was refused'));
  assert.ok(errors.every(message => !message.includes('private')));
});

test('notification click callback dispatches onclick and click listeners by id once', () => {
  const { window, calls } = harness();
  let onclicks = 0;
  let listenerClicks = 0;
  let closed = 0;
  const n = new window.Notification('Alice', { body: 'ping' });
  let seen = null;
  n.onclick = function (ev) { onclicks++; seen = { self: this === n, type: ev && ev.type, target: ev && ev.target === n }; };
  const onClick = () => { listenerClicks++; n.close(); };
  n.addEventListener('click', onClick);
  n.addEventListener('close', () => { closed++; });
  const id = calls.find(c => c.cmd === 'notify').args.id;
  assert.ok(id, 'notify IPC carries a page notification id');
  assert.equal(window.__whatrustNotifClick(id), true);
  assert.equal(onclicks, 1);
  assert.deepEqual(seen, { self: true, type: 'click', target: true }, 'the handler gets the notification as this and a click event');
  assert.equal(listenerClicks, 1);
  assert.equal(closed, 1);
  assert.equal(window.__whatrustNotifClick(id), false, 'click id is consumed once');
});
