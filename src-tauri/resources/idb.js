// Avoid a first-login hang on WhatsApp Web where Dexie's local schema probe
// deadlocks against the newly registered Service Worker (/sw.js):
//
// Right after QR pairing, WhatsApp's main page runs
// `WAWebLocalSchemaVersions.getLocalSchemaVersions()`, which opens all 12
// database names (including `"sw"`) via `new Dexie(name).open()` with no
// schema. For a database that does not exist yet, Dexie's `onupgradeneeded`
// (oldVersion === 0) aborts the transaction, closes the handle, and calls
// `indexedDB.deleteDatabase(name)`, listening only for `onsuccess`/`onerror`
// (not `onblocked`).
//
// At the same moment on a fresh login, WhatsApp registers `/sw.js`, whose
// `WAWebSwObjectStores` opens `indexedDB.open("sw", 2)` and caches that
// connection without an `onversionchange` listener. Dexie's
// `deleteDatabase("sw")` then blocks indefinitely behind the Service Worker's
// open handle, `loadSchemaVersions()` never resolves, and WhatsApp hangs on
// the loading screen until the app is fully restarted.
//
// Aborting a 0 -> 1 `upgradeneeded` transaction already rolls back creation
// without touching another context's database, so skip the redundant
// `deleteDatabase` call when it is made synchronously after aborting an
// `oldVersion === 0` versionless `open()`.
(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__whatrustIdb) return;
  window.__whatrustIdb = true;

  var IDB = window.IDBFactory;
  if (!IDB || !IDB.prototype) return;
  var proto = IDB.prototype;
  var nativeOpen = proto.open;
  var nativeDelete = proto.deleteDatabase;
  if (typeof nativeOpen !== "function" || typeof nativeDelete !== "function") return;

  var abortedProbe = null;

  function syntheticDelete(probeReq) {
    var listeners = { success: [] };
    var settled = false;
    var fake = {
      readyState: "pending",
      result: undefined,
      error: null,
      onsuccess: null,
      onerror: null,
      onblocked: null,
      addEventListener: function (type, fn) {
        if (listeners[type] && typeof fn === "function") listeners[type].push(fn);
      },
      removeEventListener: function (type, fn) {
        if (listeners[type]) {
          listeners[type] = listeners[type].filter(function (f) { return f !== fn; });
        }
      },
    };
    function finish() {
      if (settled) return;
      settled = true;
      fake.readyState = "done";
      var ev = { type: "success", target: fake, currentTarget: fake };
      if (typeof fake.onsuccess === "function") fake.onsuccess.call(fake, ev);
      var list = listeners.success.slice();
      for (var i = 0; i < list.length; i++) list[i].call(fake, ev);
    }
    if (probeReq.readyState === "done") {
      Promise.resolve().then(finish);
    } else {
      probeReq.addEventListener("error", finish, { once: true });
      probeReq.addEventListener("success", finish, { once: true });
    }
    return fake;
  }

  proto.open = function (name, version) {
    var req = nativeOpen.apply(this, arguments);
    if (arguments.length < 2 || version === undefined) {
      var dbName = String(name);
      req.addEventListener("upgradeneeded", function (ev) {
        if (!ev || ev.oldVersion !== 0) return;
        var tx = req.transaction;
        if (!tx || typeof tx.abort !== "function") return;
        var nativeAbort = tx.abort;
        tx.abort = function () {
          var out = nativeAbort.apply(this, arguments);
          abortedProbe = { name: dbName, req: req };
          Promise.resolve().then(function () {
            if (abortedProbe && abortedProbe.req === req) abortedProbe = null;
          });
          return out;
        };
      });
    }
    return req;
  };

  proto.deleteDatabase = function (name) {
    var dbName = String(name);
    if (abortedProbe && abortedProbe.name === dbName) {
      var probeReq = abortedProbe.req;
      abortedProbe = null;
      return syntheticDelete(probeReq);
    }
    return nativeDelete.apply(this, arguments);
  };
})();
