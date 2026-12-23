// Run with: node --test src-tauri/resources/idb.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const source = readFileSync(new URL('./idb.js', import.meta.url), 'utf8');

function harness({ origin = 'https://web.whatsapp.com' } = {}) {
  const nativeDeletes = [];

  class FakeRequest {
    constructor() {
      this.readyState = 'pending';
      this.result = { close() {} };
      this.error = null;
      this.transaction = null;
      this.listeners = [];
      this.onsuccess = null;
      this.onerror = null;
      this.onupgradeneeded = null;
      this.onblocked = null;
    }
    addEventListener(type, fn, opts) {
      this.listeners.push({ type, fn, once: !!(opts && opts.once) });
    }
    removeEventListener(type, fn) {
      this.listeners = this.listeners.filter(l => !(l.type === type && l.fn === fn));
    }
    dispatch(type, ev = {}) {
      ev.type = type;
      ev.target = this;
      const list = this.listeners.filter(l => l.type === type);
      this.listeners = this.listeners.filter(l => !(l.type === type && l.once));
      for (const l of list) l.fn.call(this, ev);
      if (typeof this['on' + type] === 'function') this['on' + type].call(this, ev);
    }
  }

  class IDBFactory {
    open(name, version) {
      const req = new FakeRequest();
      req._name = name;
      req._version = version;
      req._aborted = false;
      req.transaction = {
        abort() {
          req._aborted = true;
          Promise.resolve().then(() => {
            req.readyState = 'done';
            req.error = { name: 'AbortError' };
            req.dispatch('error');
          });
        },
      };
      return req;
    }
    deleteDatabase(name) {
      nativeDeletes.push(name);
      const req = new FakeRequest();
      Promise.resolve().then(() => {
        req.readyState = 'done';
        req.dispatch('success');
      });
      return req;
    }
  }

  const indexedDB = new IDBFactory();
  const window = { location: { origin }, IDBFactory, indexedDB };
  runInNewContext(source, { window, Promise, String });
  return { window, indexedDB, nativeDeletes };
}

test('does nothing outside web.whatsapp.com', async () => {
  const { indexedDB, nativeDeletes } = harness({ origin: 'https://example.com' });
  const req = indexedDB.open('sw');
  req.onupgradeneeded = () => {
    req.transaction.abort();
    indexedDB.deleteDatabase('sw');
  };
  req.dispatch('upgradeneeded', { oldVersion: 0 });
  await Promise.resolve();
  assert.deepEqual(nativeDeletes, ['sw']);
});

test('skips native deleteDatabase after aborting a versionless oldVersion=0 probe and settles onsuccess', async () => {
  const { indexedDB, nativeDeletes } = harness();
  let settled = 0;
  let listenerSettled = 0;
  let delReq = null;

  const req = indexedDB.open('sw');
  req.onupgradeneeded = () => {
    req.onerror = () => {};
    req.transaction.abort();
    req.result.close();
    delReq = indexedDB.deleteDatabase('sw');
    delReq.onsuccess = delReq.onerror = () => { settled++; };
    delReq.addEventListener('success', () => { listenerSettled++; });
  };
  req.dispatch('upgradeneeded', { oldVersion: 0 });

  assert.equal(settled, 0, 'not synchronously before abort finishes');
  assert.deepEqual(nativeDeletes, [], 'native deleteDatabase is skipped');
  await Promise.resolve();
  assert.equal(delReq.readyState, 'done');
  assert.equal(settled, 1);
  assert.equal(listenerSettled, 1);
});

test('passes through real deleteDatabase calls outside an aborted probe', async () => {
  const { indexedDB, nativeDeletes } = harness();
  let settled = 0;
  const d = indexedDB.deleteDatabase('model-storage');
  d.onsuccess = () => { settled++; };
  await Promise.resolve();
  assert.deepEqual(nativeDeletes, ['model-storage']);
  assert.equal(settled, 1);
});

test('passes through deleteDatabase for a different name or after the microtask clears', async () => {
  const { indexedDB, nativeDeletes } = harness();
  const req = indexedDB.open('sw');
  req.onupgradeneeded = () => {
    req.transaction.abort();
    indexedDB.deleteDatabase('other-db');
  };
  req.dispatch('upgradeneeded', { oldVersion: 0 });
  await Promise.resolve();
  indexedDB.deleteDatabase('sw');
  await Promise.resolve();
  assert.deepEqual(nativeDeletes, ['other-db', 'sw']);
});

test('does not intercept versioned open() aborts', async () => {
  const { indexedDB, nativeDeletes } = harness();
  const req = indexedDB.open('sw', 2);
  req.onupgradeneeded = () => {
    req.transaction.abort();
    indexedDB.deleteDatabase('sw');
  };
  req.dispatch('upgradeneeded', { oldVersion: 0 });
  await Promise.resolve();
  assert.deepEqual(nativeDeletes, ['sw']);
});

test('does not intercept upgradeneeded when oldVersion > 0', async () => {
  const { indexedDB, nativeDeletes } = harness();
  const req = indexedDB.open('sw');
  req.onupgradeneeded = () => {
    req.transaction.abort();
    indexedDB.deleteDatabase('sw');
  };
  req.dispatch('upgradeneeded', { oldVersion: 2 });
  await Promise.resolve();
  assert.deepEqual(nativeDeletes, ['sw']);
});
