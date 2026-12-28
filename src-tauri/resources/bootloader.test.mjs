import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';

const bootloaderSource = readFileSync(new URL('./bootloader.js', import.meta.url), 'utf8');
const upsellSource = readFileSync(new URL('./upsell.js', import.meta.url), 'utf8');

function setupBootloaderEnv(win, { failEndpointFor = new Set(), failScriptFor = new Set(), hangFor = new Set() } = {}) {
  const factories = new Map();
  const cache = new Map();
  const fetchCounts = new Map();

  win.__d = function (name, deps, factory) {
    factories.set(name, factory);
  };

  function req(name) {
    if (!cache.has(name)) {
      const exports = {};
      const module = { exports };
      factories.get(name)(win, req, req, req, module, exports, exports);
      cache.set(name, exports);
    }
    return cache.get(name);
  }

  win.__d('BootloaderEvents', [], (t, n, r, o, a, i, l) => {
    let lastPersistent = null;
    const listeners = new Set();
    l.onBootloadEndpointError = (cb) => {
      if (lastPersistent) cb(lastPersistent);
      listeners.add(cb);
      return { unsubscribe: () => listeners.delete(cb) };
    };
    l.notifyBootloadEndpointError = (ev) => {
      lastPersistent = ev;
      for (const cb of [...listeners]) cb(ev);
    };
  });

  win.__d('Bootloader', ['BootloaderEvents'], (t, n, r, o, a, i, l) => {
    const events = { $1: { $4: new Map() }, $2: new Map() };
    const requested = new Map();
    const loaded = new Map();
    const errors = new Map();
    const componentMap = new Map();

    const bl = {
      __debug: { componentMap, requested, loaded, errors, events },
      done(hash) {
        loaded.set(hash, Date.now());
        events.$2.set(hash, Date.now());
        events.$1.$4.set(hash, 1);
      },
      loadModules(mods, cb) {
        for (const mod of mods) {
          const hash = 'async:' + mod;
          if (requested.has(hash)) continue;
          requested.set(hash, Date.now());
          fetchCounts.set(mod, (fetchCounts.get(mod) || 0) + 1);

          queueMicrotask(() => {
            if (hangFor.has(mod)) return;
            if (failEndpointFor.has(mod)) {
              failEndpointFor.delete(mod);
              bl.done(hash);
              r('BootloaderEvents').notifyBootloadEndpointError({ module: mod, hash, status: 0 });
              return;
            }
            const comp = componentMap.get(mod);
            if (comp && comp.r) {
              for (const rHash of comp.r) {
                if (requested.has(rHash)) continue;
                requested.set(rHash, Date.now());
                if (failScriptFor.has(rHash)) {
                  failScriptFor.delete(rHash);
                  errors.set(rHash, Date.now());
                  bl.done(rHash);
                  return;
                }
                bl.done(rHash);
              }
            }
            bl.done(hash);
            cb({ MediaViewerFlow: true, moduleId: mod });
          });
        }
      },
    };
    l.default = bl;
  });

  win.__d('JSResourceReferenceImpl', ['BootloaderEvents', 'Bootloader'], (t, n, r, o, a, i, l) => {
    class Impl {
      constructor(id) { this.$1 = id; }
      getModuleId() { return this.$1; }
      getModuleIdAsRef() { return this.$1; }
      load() {
        const mod = this.getModuleId();
        return new Promise((resolve, reject) => {
          const sub = r('BootloaderEvents').onBootloadEndpointError((ev) => {
            if (ev.module === mod) {
              sub.unsubscribe();
              reject(new Error('Bootloading module ' + mod + ' failed'));
            }
          });
          r('Bootloader').default.loadModules([mod], (m) => {
            sub.unsubscribe();
            resolve(m);
          });
        });
      }
    }
    l.default = Impl;
  });

  return { req, fetchCounts };
}

test('recovers a received-sticker lazy module after an endpoint failure', async () => {
  const win = { location: { origin: 'https://web.whatsapp.com' } };
  runInNewContext(bootloaderSource, { window: win, setTimeout, clearTimeout, Promise, Set });
  const { req, fetchCounts } = setupBootloaderEnv(win, {
    failEndpointFor: new Set(['WAWebReceivedStickerWebpLimits']),
  });
  const Impl = req('JSResourceReferenceImpl').default;

  await assert.rejects(() => new Impl('WAWebReceivedStickerWebpLimits').load(), /failed/);
  const mod = await new Impl('WAWebReceivedStickerWebpLimits').load();
  assert.equal(mod.moduleId, 'WAWebReceivedStickerWebpLimits');
  assert.equal(fetchCounts.get('WAWebReceivedStickerWebpLimits'), 2);
});

test('ignores stale persistent endpoint errors on immediate retry', async () => {
  const win = { location: { origin: 'https://web.whatsapp.com' } };
  runInNewContext(bootloaderSource, { window: win, setTimeout, clearTimeout, Promise, Set });
  const { req, fetchCounts } = setupBootloaderEnv(win, {
    failEndpointFor: new Set(['WAWebReceivedStickerWebpLimits']),
  });
  const Impl = req('JSResourceReferenceImpl').default;

  await assert.rejects(() => new Impl('WAWebReceivedStickerWebpLimits').load(), /failed/);
  const mod = await new Impl('WAWebReceivedStickerWebpLimits').load();
  assert.equal(mod.moduleId, 'WAWebReceivedStickerWebpLimits');
  assert.equal(fetchCounts.get('WAWebReceivedStickerWebpLimits'), 2);
});

test('rejects and clears state when a JS/CSS sub-resource fails in Bootloader.done', async () => {
  const win = { location: { origin: 'https://web.whatsapp.com' } };
  runInNewContext(bootloaderSource, { window: win, setTimeout, clearTimeout, Promise, Set });
  const { req, fetchCounts } = setupBootloaderEnv(win, {
    failScriptFor: new Set(['hash-sticker-js']),
  });
  const bl = req('Bootloader').default;
  bl.__debug.componentMap.set('WAWebReceivedStickerWebpLimits', { r: ['hash-sticker-js'] });
  const Impl = req('JSResourceReferenceImpl').default;

  await assert.rejects(
    () => new Impl('WAWebReceivedStickerWebpLimits').load(),
    /failed resource hash-sticker-js/,
  );
  assert.equal(bl.__debug.requested.has('hash-sticker-js'), false);
  assert.equal(bl.__debug.errors.has('hash-sticker-js'), false);

  const mod = await new Impl('WAWebReceivedStickerWebpLimits').load();
  assert.equal(mod.moduleId, 'WAWebReceivedStickerWebpLimits');
  assert.equal(fetchCounts.get('WAWebReceivedStickerWebpLimits'), 2);
});

test('rejects and cleans state on timeout instead of hanging forever', async () => {
  const win = { location: { origin: 'https://web.whatsapp.com' } };
  let scheduledFn = null;
  const fakeSetTimeout = (fn) => { scheduledFn = fn; return 1; };
  const fakeClearTimeout = () => { scheduledFn = null; };
  runInNewContext(bootloaderSource, {
    window: win,
    setTimeout: fakeSetTimeout,
    clearTimeout: fakeClearTimeout,
    Promise,
    Set,
  });
  const { req } = setupBootloaderEnv(win, {
    hangFor: new Set(['WAWebReceivedStickerWebpLimits']),
  });
  const bl = req('Bootloader').default;
  const Impl = req('JSResourceReferenceImpl').default;

  const p = new Impl('WAWebReceivedStickerWebpLimits').load();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(typeof scheduledFn, 'function');
  assert.equal(bl.__debug.requested.has('async:WAWebReceivedStickerWebpLimits'), true);
  scheduledFn();
  await assert.rejects(() => p, /timed out/);
  assert.equal(bl.__debug.requested.has('async:WAWebReceivedStickerWebpLimits'), false);
});

test('composes cleanly with upsell.js in either load order', async () => {
  for (const order of [
    [bootloaderSource, upsellSource],
    [upsellSource, bootloaderSource],
  ]) {
    const win = { location: { origin: 'https://web.whatsapp.com' } };
    for (const src of order) {
      runInNewContext(src, { window: win, setTimeout, clearTimeout, Promise, Set });
    }
    const { req } = setupBootloaderEnv(win, {
      failEndpointFor: new Set(['WAWebReceivedStickerWebpLimits']),
    });
    win.__d('WAWebDesktopUpsellUtils', [], (t, n, r, o, a, i, l) => {
      l.getUserDesktopOs = () => 'WINDOWS';
      l.isAndroidAppUpsellEnabled = () => true;
    });
    assert.equal(req('WAWebDesktopUpsellUtils').getUserDesktopOs(), null);
    assert.equal(win.__wrUpsellPatched, true);

    const Impl = req('JSResourceReferenceImpl').default;
    await assert.rejects(() => new Impl('WAWebReceivedStickerWebpLimits').load(), /failed/);
    const mod = await new Impl('WAWebReceivedStickerWebpLimits').load();
    assert.equal(mod.moduleId, 'WAWebReceivedStickerWebpLimits');
  }
});

test('leaves non-sticker lazy modules and their bootloader state untouched', async () => {
  const win = { location: { origin: 'https://web.whatsapp.com' } };
  runInNewContext(bootloaderSource, { window: win, setTimeout, clearTimeout, Promise, Set });
  const { req, fetchCounts } = setupBootloaderEnv(win, {
    failEndpointFor: new Set(['WAWebSomeOtherModule']),
  });
  const bl = req('Bootloader').default;
  const Impl = req('JSResourceReferenceImpl').default;

  await assert.rejects(() => new Impl('WAWebSomeOtherModule').load(), /failed/);
  assert.equal(bl.__debug.requested.has('async:WAWebSomeOtherModule'), true);
  assert.equal(fetchCounts.get('WAWebSomeOtherModule'), 1);
});

test('does nothing outside https://web.whatsapp.com', () => {
  const win = { location: { origin: 'https://example.com' } };
  runInNewContext(bootloaderSource, { window: win, setTimeout, clearTimeout, Promise, Set });
  assert.equal(win.__wrBootloaderHook, undefined);
});
