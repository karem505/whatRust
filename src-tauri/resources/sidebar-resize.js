// whatRust: draggable divider between WhatsApp Web's conversation list and
// main chat pane. WhatsApp Web uses a fixed/percentage flex split with no
// user-resizable border. This script anchors structurally off #side/#pane-side
// and its adjacent flex sibling (no hashed WhatsApp class names), places an
// unobtrusive handle in a Shadow DOM host outside #app so React reconciliation
// never sees it, and leaves WhatsApp's default layout untouched until the user
// drags the divider. Double-clicking the divider resets to WhatsApp's default.
(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__whatrustSidebarResize) return;

  // Interface language, injected by Rust (window.__WR_LANG) before page load.
  function L(pt, en, tr) { return window.__WR_LANG === "tr" && tr !== undefined ? tr : window.__WR_LANG === "en" ? en : pt; }

  var STORAGE_KEY = "whatrust.sidebarWidth.v1";
  var STYLE_ID = "__whatrust_sidebar_resize_style";
  var HOST_ID = "__whatrust_sidebar_resizer";
  var SIDE_ATTR = "data-wr-side-pane";
  var MAIN_ATTR = "data-wr-main-pane";
  var RESIZED_ATTR = "data-wr-side-resized";
  var DRAGGING_ATTR = "data-wr-side-dragging";

  // MIN_SIDE_PX >= 260 keeps both the chat list readable and integration.js's
  // header controls (which require >= 260px) mounted without flickering.
  var MIN_SIDE_PX = 260;
  var MIN_MAIN_PX = 260;
  var MAX_RATIO = 0.65;
  // z-index is the maximum: WhatsApp has full-size layers at z-index 100 that otherwise
  // swallow the pointer at the seam (found with a real WebView2 hit test, #250).
  // 7px hit area placed 1px inside the sidebar and 6px into the main pane so
  // #pane-side's 8px scrollbar on the sidebar's inner edge stays unobstructed.
  var HANDLE_W = 7;

  var PAGE_CSS = [
    'html[' + RESIZED_ATTR + '="on"] [' + SIDE_ATTR + '="1"]{flex:0 0 var(--wr-side-width)!important;width:var(--wr-side-width)!important;min-width:var(--wr-side-width)!important;max-width:var(--wr-side-width)!important}',
    'html[' + RESIZED_ATTR + '="on"] [' + SIDE_ATTR + '="1"] #side{max-width:none!important}',
    'html[' + RESIZED_ATTR + '="on"] [' + MAIN_ATTR + '="1"]{flex:1 1 0%!important;min-width:0!important;max-width:none!important}',
    'html[' + DRAGGING_ATTR + '="on"],html[' + DRAGGING_ATTR + '="on"] *{cursor:col-resize!important;user-select:none!important;-webkit-user-select:none!important}'
  ].join("\n");

  var HANDLE_CSS = [
    ":host{position:fixed;width:" + HANDLE_W + "px;z-index:2147483647;touch-action:none;cursor:col-resize;user-select:none;-webkit-user-select:none}",
    ":host([hidden]){display:none!important}",
    ".handle{position:relative;width:100%;height:100%;cursor:col-resize}",
    ".line{position:absolute;top:0;bottom:0;left:1px;width:2px;background:transparent;transition:background-color .12s ease;pointer-events:none}",
    ':host([data-rtl="true"]) .line{left:auto;right:1px}',
    ".handle:hover .line{background:rgba(134,150,160,.55)}",
    ':host([data-dragging="true"]) .line{background:rgba(33,192,99,.85)}'
  ].join("\n");

  var preferredWidth = loadWidth();
  var layout = null;
  var markedSide = null;
  var markedMain = null;
  var styleEl = null;
  var host = null;
  var handle = null;
  var observer = null;
  var resizeObserver = null;
  var observedContainer = null;
  var observedSide = null;
  var syncTimer = 0;

  var dragging = false;
  var dragMoved = false;
  var dragStartX = 0;
  var dragStartWidth = 0;
  var dragPrevPreferred = null;
  var dragPointerId = null;
  var dragRtl = false;

  function loadWidth() {
    try {
      var raw = localStorage.getItem(STORAGE_KEY);
      if (raw == null || raw === "") return null;
      var n = Math.round(Number(raw));
      return isFinite(n) && n >= MIN_SIDE_PX ? n : null;
    } catch (e) {
      return null;
    }
  }

  function saveWidth(px) {
    try {
      if (px == null) localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, String(Math.round(px)));
    } catch (e) {}
  }

  function clamp(v, lo, hi) {
    return Math.min(hi, Math.max(lo, v));
  }

  function rectOf(el) {
    return el && typeof el.getBoundingClientRect === "function"
      ? el.getBoundingClientRect()
      : null;
  }

  function styleOf(el) {
    var fn = typeof getComputedStyle === "function" ? getComputedStyle : window.getComputedStyle;
    return typeof fn === "function" ? fn(el) : null;
  }

  function verticalOverlap(a, b) {
    return Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
  }

  function isVisible(el, r) {
    if (!r || r.width <= 0 || r.height <= 0) return false;
    var cs = styleOf(el);
    return !cs || (cs.display !== "none" && cs.visibility !== "hidden");
  }

  function isObstructed(x, y) {
    if (typeof document.querySelectorAll !== "function") return false;
    var overlays = document.querySelectorAll('[role="dialog"],[data-animate-media-viewer]');
    for (var i = 0; i < overlays.length; i++) {
      var ov = overlays[i];
      if (host && (ov === host || (typeof host.contains === "function" && host.contains(ov)))) continue;
      var r = rectOf(ov);
      if (!isVisible(ov, r)) continue;
      if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return true;
    }
    return false;
  }

  function findLayout() {
    if (typeof document.getElementById !== "function") return null;
    var side = document.getElementById("side") || document.getElementById("pane-side");
    if (!side) return null;
    var main = document.getElementById("main");
    var el = side;
    var steps = 0;
    while (el && el !== document.body && el !== document.documentElement && steps++ < 12) {
      var parent = el.parentElement;
      if (!parent || parent === document.body || parent === document.documentElement) break;
      var pcs = styleOf(parent);
      var isFlexRow = !pcs || (
        (pcs.display === "flex" || pcs.display === "inline-flex") &&
        pcs.flexDirection !== "column" &&
        pcs.flexDirection !== "column-reverse"
      );
      var r = rectOf(el);
      var pr = rectOf(parent);
      if (isFlexRow && isVisible(el, r) && r.width >= 160 && r.height >= 200 && pr && pr.width > r.width + 100) {
        var rtl = !!(pcs && pcs.direction === "rtl");
        var best = null;
        var bestGap = Infinity;
        var kids = parent.children || [];
        for (var i = 0; i < kids.length; i++) {
          var sib = kids[i];
          if (sib === el || sib === host) continue;
          var scs = styleOf(sib);
          if (scs && (scs.position === "absolute" || scs.position === "fixed")) continue;
          if (scs && (scs.display === "none" || scs.visibility === "hidden")) continue;
          var sr = rectOf(sib);
          if (!sr || sr.height < 200) continue;
          if (verticalOverlap(r, sr) < Math.min(r.height, sr.height) * 0.5) continue;
          var gap = rtl ? r.left - sr.right : sr.left - r.right;
          if (gap < -8) continue;
          var hasMain = !!(main && (sib === main || (typeof sib.contains === "function" && sib.contains(main))));
          var isKnownMain = hasMain || (markedMain && sib === markedMain);
          if (!isKnownMain && sr.width < 160) continue;
          if (hasMain) {
            best = sib;
            break;
          }
          if (gap < bestGap) {
            best = sib;
            bestGap = gap;
          }
        }
        if (best) {
          return { container: parent, sideCol: el, mainCol: best, rtl: rtl };
        }
      }
      el = parent;
    }
    return null;
  }

  function bounds(l) {
    if (!l) return null;
    var sr = rectOf(l.sideCol);
    var mr = rectOf(l.mainCol);
    if (!sr || !mr) return null;
    var pr = rectOf(l.container);
    var otherW = 0;
    var kids = l.container.children || [];
    for (var i = 0; i < kids.length; i++) {
      var k = kids[i];
      if (k === l.sideCol || k === l.mainCol || k === host) continue;
      var kcs = styleOf(k);
      if (kcs && (kcs.position === "absolute" || kcs.position === "fixed")) continue;
      var kr = rectOf(k);
      if (isVisible(k, kr) && verticalOverlap(sr, kr) >= Math.min(sr.height, kr.height) * 0.5) {
        otherW += kr.width;
      }
    }
    var combined = pr ? Math.max(0, pr.width - otherW) : sr.width + mr.width;
    if (combined < MIN_SIDE_PX + MIN_MAIN_PX) return null;
    var maxByMain = Math.floor(combined - MIN_MAIN_PX);
    var maxByRatio = Math.floor(combined * MAX_RATIO);
    var max = Math.max(MIN_SIDE_PX, Math.min(maxByMain, maxByRatio));
    return { min: MIN_SIDE_PX, max: max, combined: combined };
  }

  function ensureStyle() {
    var root = document.documentElement;
    if (!root) return false;
    if (!styleEl || !styleEl.parentNode) {
      styleEl = document.getElementById && document.getElementById(STYLE_ID);
      if (!styleEl) {
        styleEl = document.createElement("style");
        styleEl.id = STYLE_ID;
        styleEl.textContent = PAGE_CSS;
        (document.head || root).appendChild(styleEl);
      }
    }
    return true;
  }

  function updateLabels() {
    if (!handle) return;
    var label = L(
      "Arraste para redimensionar; clique duplo para restaurar",
      "Drag to resize; double-click to reset",
      "Yeniden boyutlandırmak için sürükleyin; sıfırlamak için çift tıklayın"
    );
    handle.setAttribute("aria-label", label);
    handle.title = label;
  }

  function ensureHost() {
    if (!document.body) return false;
    if (host && host.parentNode === document.body) return true;
    if (!host) {
      host = document.createElement("div");
      host.id = HOST_ID;
      host.setAttribute("data-whatrust", "sidebar-resizer");
      host.hidden = true;
      host.style.position = "fixed";
      host.style.zIndex = "2147483647";
      host.style.width = HANDLE_W + "px";
      host.style.touchAction = "none";
      host.style.cursor = "col-resize";
      var root = typeof host.attachShadow === "function" ? host.attachShadow({ mode: "open" }) : host;
      var st = document.createElement("style");
      st.textContent = HANDLE_CSS;
      handle = document.createElement("div");
      handle.className = "handle";
      handle.setAttribute("role", "separator");
      handle.setAttribute("aria-orientation", "vertical");
      handle.setAttribute("tabindex", "-1");
      var line = document.createElement("div");
      line.className = "line";
      handle.appendChild(line);
      handle.addEventListener("pointerdown", onPointerDown);
      handle.addEventListener("dblclick", onDoubleClick);
      root.appendChild(st);
      root.appendChild(handle);
      updateLabels();
    }
    document.body.appendChild(host);
    return true;
  }

  function setMarks(sideCol, mainCol) {
    if (markedSide && markedSide !== sideCol) {
      markedSide.removeAttribute(SIDE_ATTR);
      markedSide = null;
    }
    if (markedMain && markedMain !== mainCol) {
      markedMain.removeAttribute(MAIN_ATTR);
      markedMain = null;
    }
    if (sideCol) {
      if (sideCol.getAttribute(SIDE_ATTR) !== "1") sideCol.setAttribute(SIDE_ATTR, "1");
      markedSide = sideCol;
    }
    if (mainCol) {
      if (mainCol.getAttribute(MAIN_ATTR) !== "1") mainCol.setAttribute(MAIN_ATTR, "1");
      markedMain = mainCol;
    }
  }

  function applyWidth(px) {
    var root = document.documentElement;
    if (!root) return;
    if (root.style && typeof root.style.setProperty === "function") {
      root.style.setProperty("--wr-side-width", Math.round(px) + "px");
    }
    root.setAttribute(RESIZED_ATTR, "on");
  }

  function clearAppliedWidth() {
    var root = document.documentElement;
    if (!root) return;
    root.removeAttribute(RESIZED_ATTR);
    if (root.style && typeof root.style.removeProperty === "function") {
      root.style.removeProperty("--wr-side-width");
    }
  }

  function positionHandle(l) {
    if (!host) return;
    if (!l) {
      host.hidden = true;
      return;
    }
    var sr = rectOf(l.sideCol);
    if (!sr || sr.width <= 0 || sr.height <= 0) {
      host.hidden = true;
      return;
    }
    var seamX = l.rtl ? sr.left : sr.right;
    if (!dragging && isObstructed(seamX, sr.top + sr.height / 2)) {
      host.hidden = true;
      return;
    }
    var left = l.rtl ? seamX - (HANDLE_W - 1) : seamX - 1;
    host.hidden = false;
    host.style.left = Math.round(left) + "px";
    host.style.top = Math.round(sr.top) + "px";
    host.style.height = Math.round(sr.height) + "px";
    if (host.dataset) host.dataset.rtl = l.rtl ? "true" : "false";
    host.setAttribute("data-rtl", l.rtl ? "true" : "false");
  }

  function observeLayout(l) {
    if (!resizeObserver) return;
    var nextContainer = l ? l.container : null;
    var nextSide = l ? l.sideCol : null;
    if (nextContainer === observedContainer && nextSide === observedSide) return;
    resizeObserver.disconnect();
    observedContainer = nextContainer;
    observedSide = nextSide;
    if (nextContainer) resizeObserver.observe(nextContainer);
    if (nextSide && nextSide !== nextContainer) resizeObserver.observe(nextSide);
  }

  function sync() {
    if (dragging) return;
    if (!document.documentElement || !document.body) return;
    ensureStyle();
    ensureHost();
    updateLabels();
    layout = findLayout();
    observeLayout(layout);
    if (!layout) {
      setMarks(null, null);
      clearAppliedWidth();
      positionHandle(null);
      if (observer && typeof observer.takeRecords === "function") observer.takeRecords();
      return;
    }
    setMarks(layout.sideCol, layout.mainCol);
    var b = bounds(layout);
    if (!b) {
      // Narrow window or open drawer leaves too little room: pause override
      // without discarding the user's saved preference.
      clearAppliedWidth();
      positionHandle(null);
      if (observer && typeof observer.takeRecords === "function") observer.takeRecords();
      return;
    }
    if (preferredWidth != null) {
      applyWidth(clamp(preferredWidth, b.min, b.max));
    } else {
      clearAppliedWidth();
    }
    positionHandle(layout);
    if (observer && typeof observer.takeRecords === "function") observer.takeRecords();
  }

  function scheduleSync() {
    if (dragging || syncTimer) return;
    syncTimer = setTimeout(function () {
      syncTimer = 0;
      sync();
    }, 100);
  }

  function onPointerDown(e) {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    var l = findLayout();
    var b = bounds(l);
    if (!l || !b) return;
    layout = l;
    setMarks(l.sideCol, l.mainCol);
    if (typeof e.preventDefault === "function") e.preventDefault();
    if (typeof e.stopPropagation === "function") e.stopPropagation();

    dragging = true;
    dragMoved = false;
    dragStartX = e.clientX;
    dragStartWidth = Math.round(rectOf(l.sideCol).width);
    dragPrevPreferred = preferredWidth;
    dragPointerId = e.pointerId != null ? e.pointerId : null;
    dragRtl = l.rtl;

    try {
      if (handle && typeof handle.setPointerCapture === "function" && dragPointerId != null) {
        handle.setPointerCapture(dragPointerId);
      }
    } catch (err) {}

    document.documentElement.setAttribute(DRAGGING_ATTR, "on");
    if (host) {
      if (host.dataset) host.dataset.dragging = "true";
      host.setAttribute("data-dragging", "true");
    }

    window.addEventListener("pointermove", onPointerMove, true);
    window.addEventListener("pointerup", onPointerUp, true);
    window.addEventListener("pointercancel", onPointerUp, true);
    window.addEventListener("keydown", onDragKeyDown, true);
    window.addEventListener("blur", onDragBlur);
  }

  function onPointerMove(e) {
    if (!dragging || !layout) return;
    if (dragPointerId != null && e.pointerId != null && e.pointerId !== dragPointerId) return;
    var rawDelta = dragRtl ? dragStartX - e.clientX : e.clientX - dragStartX;
    if (!dragMoved && Math.abs(rawDelta) < 2) return;
    var b = bounds(layout);
    if (!b) return;
    dragMoved = true;
    var next = clamp(Math.round(dragStartWidth + rawDelta), b.min, b.max);
    preferredWidth = next;
    applyWidth(next);
    positionHandle(layout);
  }

  function finishDrag(commit) {
    if (!dragging) return;
    dragging = false;
    window.removeEventListener("pointermove", onPointerMove, true);
    window.removeEventListener("pointerup", onPointerUp, true);
    window.removeEventListener("pointercancel", onPointerUp, true);
    window.removeEventListener("keydown", onDragKeyDown, true);
    window.removeEventListener("blur", onDragBlur);

    try {
      if (handle && typeof handle.releasePointerCapture === "function" && dragPointerId != null) {
        handle.releasePointerCapture(dragPointerId);
      }
    } catch (err) {}

    if (document.documentElement) document.documentElement.removeAttribute(DRAGGING_ATTR);
    if (host) {
      if (host.dataset) delete host.dataset.dragging;
      host.removeAttribute("data-dragging");
    }

    if (commit) {
      if (dragMoved && preferredWidth != null) saveWidth(preferredWidth);
    } else {
      preferredWidth = dragPrevPreferred;
      if (preferredWidth == null) clearAppliedWidth();
    }
    dragPointerId = null;
    dragMoved = false;
    sync();
  }

  function onPointerUp(e) {
    if (dragPointerId != null && e && e.pointerId != null && e.pointerId !== dragPointerId) return;
    finishDrag(true);
  }

  function onDragBlur() {
    finishDrag(true);
  }

  function onDragKeyDown(e) {
    if (e && e.key === "Escape") {
      if (typeof e.preventDefault === "function") e.preventDefault();
      if (typeof e.stopPropagation === "function") e.stopPropagation();
      finishDrag(false);
    }
  }

  function reset() {
    preferredWidth = null;
    saveWidth(null);
    clearAppliedWidth();
    sync();
  }

  function onDoubleClick(e) {
    if (typeof e.preventDefault === "function") e.preventDefault();
    if (typeof e.stopPropagation === "function") e.stopPropagation();
    reset();
  }

  function setWidth(px) {
    if (px == null) {
      reset();
      return;
    }
    var n = Math.round(Number(px));
    if (!isFinite(n) || n < MIN_SIDE_PX) return;
    preferredWidth = n;
    saveWidth(n);
    sync();
  }

  function cleanup() {
    if (syncTimer) {
      clearTimeout(syncTimer);
      syncTimer = 0;
    }
    if (dragging) finishDrag(false);
    if (observer) observer.disconnect();
    if (resizeObserver) resizeObserver.disconnect();
    window.removeEventListener("resize", scheduleSync);
  }

  function start() {
    if (!document.documentElement || !document.body) return;
    var MO = typeof MutationObserver === "function" ? MutationObserver : window.MutationObserver;
    if (typeof MO === "function") {
      observer = new MO(function (records) {
        for (var i = 0; i < records.length; i++) {
          var t = records[i].target;
          if (!host || (t !== host && !(typeof host.contains === "function" && host.contains(t)))) {
            scheduleSync();
            return;
          }
        }
      });
      observer.observe(document.body, { childList: true, subtree: true });
    }
    var RO = typeof ResizeObserver === "function" ? ResizeObserver : window.ResizeObserver;
    if (typeof RO === "function") {
      resizeObserver = new RO(scheduleSync);
    }
    window.addEventListener("resize", scheduleSync);
    window.addEventListener("pagehide", cleanup);
    sync();
  }

  // Chain onto integration.js's __wrRelang so live language changes refresh
  // the divider's tooltip/aria-label without replacing existing handlers.
  var prevRelang = window.__wrRelang;
  window.__wrRelang = function () {
    if (typeof prevRelang === "function") prevRelang();
    updateLabels();
  };

  window.__whatrustSidebarResize = {
    sync: sync,
    reset: reset,
    getWidth: function () { return preferredWidth; },
    setWidth: setWidth
  };

  if (document.documentElement && document.body) start();
  else document.addEventListener("DOMContentLoaded", start, { once: true });
})();
