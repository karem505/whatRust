// whatRust: recover from failed WhatsApp Web Bootloader loads (infinite spinners).
// When a lazy-loaded module (such as WAWebMediaViewerFlow.react when opening an
// image) fails once during sleep, offline periods, or transient network errors,
// WhatsApp Web's Bootloader leaves the resource marked in `requested` (and
// `BootloaderEvents` replays its last "persistent" error via Arbiter). Subsequent
// retries by WAWebLazyLoadedRetriable never re-request the module and hang
// forever on the spinner modal. Clearing failed Bootloader state and ignoring
// stale persistent replays lets retries and subsequent opens succeed cleanly.
(function () {
  "use strict";
  if (typeof window === "undefined") return;
  if (window.location && window.location.origin && window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__wrBootloaderHook) return;
  window.__wrBootloaderHook = true;

  var LOAD_TIMEOUT_MS = 25000;
  var bootloader = null;
  var resourceListeners = new Set();

  function deleteFromMap(map, key) {
    if (map && typeof map.delete === "function") map.delete(key);
  }

  function clearEventKey(dbg, key) {
    var ev = dbg && dbg.events;
    if (!ev || key == null) return;
    deleteFromMap(ev.$2, key);
    if (ev.$1) deleteFromMap(ev.$1.$4, key);
  }

  function clearResourceHash(dbg, hash) {
    if (!dbg || hash == null) return;
    deleteFromMap(dbg.requested, hash);
    deleteFromMap(dbg.loaded, hash);
    deleteFromMap(dbg.errors, hash);
    clearEventKey(dbg, hash);
  }

  function collectComponentHashes(comp) {
    var out = [];
    if (!comp) return out;
    if (Array.isArray(comp.r)) out.push.apply(out, comp.r);
    if (comp.rdfds && Array.isArray(comp.rdfds.r)) out.push.apply(out, comp.rdfds.r);
    if (comp.rds && Array.isArray(comp.rds.r)) out.push.apply(out, comp.rds.r);
    return out;
  }

  function clearFailure(mod, hash) {
    var dbg = bootloader && bootloader.__debug;
    if (!dbg) return;
    if (hash != null) clearResourceHash(dbg, hash);
    if (mod != null) {
      clearResourceHash(dbg, "async:" + mod);
      var keys = ["t1:", "t2:", "t3:", "t2s:", "t3s:", "beDone:", "bl:"];
      for (var i = 0; i < keys.length; i++) clearEventKey(dbg, keys[i] + mod);
      var comp = dbg.componentMap && typeof dbg.componentMap.get === "function"
        ? dbg.componentMap.get(mod)
        : null;
      var hashes = collectComponentHashes(comp);
      for (var j = 0; j < hashes.length; j++) {
        var h = hashes[j];
        var failed = dbg.errors && typeof dbg.errors.has === "function" && dbg.errors.has(h);
        var loaded = dbg.loaded && typeof dbg.loaded.has === "function" && dbg.loaded.has(h);
        if (failed || !loaded) clearResourceHash(dbg, h);
      }
    }
  }

  function moduleUsesHash(mod, hash) {
    var dbg = bootloader && bootloader.__debug;
    if (!dbg || mod == null || hash == null) return false;
    if (hash === "async:" + mod) return true;
    var comp = dbg.componentMap && typeof dbg.componentMap.get === "function"
      ? dbg.componentMap.get(mod)
      : null;
    return collectComponentHashes(comp).indexOf(hash) >= 0;
  }

  function patchBootloaderEvents(exports) {
    if (!exports || typeof exports !== "object" || exports.__wrBlEventsPatched) return false;
    if (typeof exports.onBootloadEndpointError !== "function" && typeof exports.notifyBootloadEndpointError !== "function") {
      return false;
    }
    exports.__wrBlEventsPatched = true;
    if (typeof exports.onBootloadEndpointError === "function") {
      var origOnErr = exports.onBootloadEndpointError;
      exports.onBootloadEndpointError = function (cb) {
        var armed = false;
        var sub = origOnErr.call(this, function (ev) {
          if (!armed) return;
          return cb(ev);
        });
        armed = true;
        return sub;
      };
    }
    if (typeof exports.notifyBootloadEndpointError === "function") {
      var origNotify = exports.notifyBootloadEndpointError;
      exports.notifyBootloadEndpointError = function (ev) {
        try {
          clearFailure(ev && ev.module, ev && ev.hash);
        } catch (e) {}
        return origNotify.apply(this, arguments);
      };
    }
    return true;
  }

  function patchBootloader(exports) {
    var bl = (exports && exports.default) || exports;
    if (!bl || typeof bl.loadModules !== "function" || bl.__wrBlPatched) return false;
    bl.__wrBlPatched = true;
    bootloader = bl;
    if (typeof bl.done === "function") {
      var origDone = bl.done;
      bl.done = function (hash) {
        var dbg = bl.__debug;
        var hadError = !!(dbg && dbg.errors && typeof dbg.errors.has === "function" && dbg.errors.has(hash));
        var res = origDone.apply(this, arguments);
        if (hadError) {
          try {
            clearResourceHash(dbg, hash);
            resourceListeners.forEach(function (listener) {
              try { listener(hash); } catch (e) {}
            });
          } catch (e) {}
        }
        return res;
      };
    }
    return true;
  }

  function patchJSResource(exports) {
    var Impl = (exports && exports.default) || exports;
    if (!Impl || !Impl.prototype || typeof Impl.prototype.load !== "function" || Impl.prototype.__wrJrPatched) {
      return false;
    }
    Impl.prototype.__wrJrPatched = true;
    var origLoad = Impl.prototype.load;
    Impl.prototype.load = function () {
      var self = this;
      var mod = typeof self.getModuleId === "function" ? self.getModuleId() : null;
      var inner = origLoad.apply(self, arguments);
      if (!inner || typeof inner.then !== "function") return inner;

      var settled = false;
      var timer = null;
      var onResourceErr = null;
      function cleanup() {
        if (timer !== null) {
          clearTimeout(timer);
          timer = null;
        }
        if (onResourceErr) {
          resourceListeners.delete(onResourceErr);
          onResourceErr = null;
        }
      }

      var wrapped = new Promise(function (resolve, reject) {
        function fail(err) {
          if (settled) return;
          settled = true;
          cleanup();
          try { clearFailure(mod, mod != null ? "async:" + mod : null); } catch (e) {}
          reject(err);
        }
        onResourceErr = function (hash) {
          if (moduleUsesHash(mod, hash)) {
            fail(new Error("Bootloading module " + mod + " failed resource " + hash));
          }
        };
        resourceListeners.add(onResourceErr);
        timer = setTimeout(function () {
          fail(new Error("Bootloading module " + mod + " timed out"));
        }, LOAD_TIMEOUT_MS);
        inner.then(function (val) {
          if (settled) return;
          settled = true;
          cleanup();
          resolve(val);
        }, function (err) {
          fail(err);
        });
      });

      if (inner.__displayName) wrapped.__displayName = inner.__displayName;
      return wrapped;
    };
    return true;
  }

  var PATCHERS = {
    BootloaderEvents: patchBootloaderEvents,
    Bootloader: patchBootloader,
    JSResourceReferenceImpl: patchJSResource,
  };

  function wrapDefine(define) {
    if (typeof define !== "function" || define.__wrBootloaderWrapped) return define;
    var wrapped = function (name, deps, factory) {
      var patcher = PATCHERS[name];
      if (patcher && typeof factory === "function") {
        var original = factory;
        arguments[2] = function () {
          var result = original.apply(this, arguments);
          try {
            for (var i = 0; i < arguments.length; i++) {
              if (patcher(arguments[i])) break;
            }
          } catch (e) { /* leave WhatsApp untouched */ }
          return result;
        };
      }
      return define.apply(this, arguments);
    };
    wrapped.__wrBootloaderWrapped = true;
    return wrapped;
  }

  var prevDesc = null;
  try {
    prevDesc = Object.getOwnPropertyDescriptor(window, "__d");
  } catch (e) {}
  if (prevDesc && prevDesc.configurable === false) return;

  var current = prevDesc && typeof prevDesc.get === "function"
    ? prevDesc.get.call(window)
    : window.__d;
  try {
    Object.defineProperty(window, "__d", {
      configurable: true,
      enumerable: true,
      get: function () {
        return prevDesc && typeof prevDesc.get === "function"
          ? prevDesc.get.call(window)
          : current;
      },
      set: function (v) {
        var wrapped = wrapDefine(v);
        if (prevDesc && typeof prevDesc.set === "function") {
          prevDesc.set.call(window, wrapped);
          current = typeof prevDesc.get === "function" ? prevDesc.get.call(window) : wrapped;
        } else {
          current = wrapped;
        }
      },
    });
    if (typeof current === "function") {
      var initial = wrapDefine(current);
      if (prevDesc && typeof prevDesc.set === "function") {
        prevDesc.set.call(window, initial);
      } else {
        current = initial;
      }
    }
  } catch (e) { /* not patchable: leave it */ }
})();
