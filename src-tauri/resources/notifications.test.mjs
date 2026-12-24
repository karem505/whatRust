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

test('clicking a banner runs the page click handler for that notification', () => {
  const { window, calls } = harness();
  const n = new window.Notification('Alice', { body: 'hi' });
  let fired = 0;
  n.addEventListener('click', () => { fired++; });
  n.onclick = () => { fired++; };
  const id = calls.filter(c => c.cmd === 'notify')[0].args.notifId;
  assert.equal(typeof id, 'number');
  assert.equal(window.__whatrustNotifClick(id), true);
  assert.equal(fired, 2);
  assert.equal(window.__whatrustNotifClick(id + 100), false);
});

test('closing a page notification never removes its banner inside 3 s', () => {
  const { window, calls } = harness();
  const n = new window.Notification('Alice', { body: 'hi' });
  n.close();
  // Deferred, not sent: the banner gets its three seconds first.
  assert.equal(calls.filter(c => c.cmd === 'dismiss_notifications').length, 0);
});

test('switching to another chat clears its banner, once', () => {
  const { window, document, calls, intervals } = harness();
  let open = 'Alice';
  document.querySelector = selector =>
    selector === '#main header span[title]' ? { getAttribute: () => open } : null;
  const tick = intervals.find(i => i.delay === 1000);
  tick.callback(); // first chat after load: never dismissed
  assert.equal(calls.filter(c => c.cmd === 'dismiss_notifications').length, 0);
  open = 'Bob';
  tick.callback();
  const dismissed = calls.filter(c => c.cmd === 'dismiss_notifications');
  assert.equal(dismissed.length, 1);
  assert.equal(dismissed[0].args.title, 'Bob');
  tick.callback();
  assert.equal(calls.filter(c => c.cmd === 'dismiss_notifications').length, 1);
});

test('a chat that just posted a notification keeps its banner for 3 s', () => {
  const { window, document, calls, intervals } = harness();
  let open = 'Alice';
  document.querySelector = selector =>
    selector === '#main header span[title]' ? { getAttribute: () => open } : null;
  const tick = intervals.find(i => i.delay === 1000);
  tick.callback();
  new window.Notification('Bob', { body: 'hi' });
  open = 'Bob';
  tick.callback();
  assert.equal(calls.filter(c => c.cmd === 'dismiss_notifications').length, 0);
});
