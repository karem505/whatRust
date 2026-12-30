// whatRust: transcribe a voice message with the program chosen in Settings.
// Opt-in; not injected otherwise. Standard <audio> elements are watched with a
// MutationObserver and get a Transcribe button in a Shadow DOM overlay outside
// #app, so WhatsApp's React tree is never edited. Buttons follow the geometry
// of the scroll container and the audio element, and the audio is read from
// the element's src (or a captured Blob fallback) before being decoded here to
// a 16 kHz mono WAV and handed to Rust (voice.rs).
(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__whatrustVoice) return;

  var RATE = 16000;
  var MAX_SECONDS = 15 * 60;
  var WAV_HEADER = 44;
  var COPIED_SHOWN = 700;
  var EDGE = 24;
  var MAX_WIDTH = 420;
  var Z_INDEX = 2147483646;
  var MAX_CAPTURED = 256;
  var TEXT = {
    "pt-BR": { menu: "Transcrever", busy: "Transcrevendo…", empty: "Nenhuma fala reconhecida.", copy: "Copiar", copied: "Copiado", close: "Fechar", decode: "Não foi possível ler este áudio.", long: "O áudio passa de 15 minutos." },
    en: { menu: "Transcribe", busy: "Transcribing…", empty: "No speech recognised.", copy: "Copy", copied: "Copied", close: "Close", decode: "This audio could not be read.", long: "The audio is longer than 15 minutes." },
    es: { menu: "Transcribir", busy: "Transcribiendo…", empty: "No se reconoció voz.", copy: "Copiar", copied: "Copiado", close: "Cerrar", decode: "No se pudo leer este audio.", long: "El audio dura más de 15 minutos." },
    ar: { menu: "تحويل إلى نص", busy: "جارٍ التحويل…", empty: "لم يتم التعرف على كلام.", copy: "نسخ", copied: "تم النسخ", close: "إغلاق", decode: "تعذرت قراءة هذا المقطع الصوتي.", long: "المقطع الصوتي أطول من 15 دقيقة." },
    id: { menu: "Transkripsikan", busy: "Mentranskripsikan…", empty: "Tidak ada ucapan yang dikenali.", copy: "Salin", copied: "Disalin", close: "Tutup", decode: "Audio ini tidak dapat dibaca.", long: "Audio lebih dari 15 menit." },
    tr: { menu: "Yazıya dök", busy: "Yazıya dökülüyor…", empty: "Konuşma algılanmadı.", copy: "Kopyala", copied: "Kopyalandı", close: "Kapat", decode: "Bu ses okunamadı.", long: "Ses 15 dakikadan uzun." }
  };
  var CSS = [
    ":host{all:initial;position:fixed;top:0;left:0;width:0;height:0;overflow:visible;pointer-events:none;z-index:2147483646}",
    ".transcribe{position:fixed;pointer-events:auto;box-sizing:border-box;z-index:2147483646;margin:0;padding:5px 10px;border:1px solid rgba(33,192,99,.55);border-radius:999px;background:#111b21;color:#25d366;font:600 12px/1.2 system-ui,-apple-system,'Segoe UI',Roboto,Ubuntu,sans-serif;white-space:nowrap;cursor:pointer;box-shadow:0 2px 8px rgba(0,0,0,.35)}",
    ".transcribe:hover,.transcribe:focus-visible{background:#202c33;border-color:#25d366;outline:none}",
    ".transcribe[hidden]{display:none!important}",
    ".card{position:fixed;right:24px;bottom:84px;z-index:2147483646;box-sizing:border-box;max-width:min(420px,calc(100vw - 48px));padding:8px;border-radius:12px;background:#233138;color:#e9edef;box-shadow:0 4px 18px rgba(0,0,0,.35);font:14px/1.45 system-ui,-apple-system,'Segoe UI',Roboto,Ubuntu,sans-serif;pointer-events:auto}",
    ".text{margin:0;padding:6px 8px;max-height:40vh;overflow-y:auto;white-space:pre-wrap;overflow-wrap:anywhere;user-select:text;-webkit-user-select:text}",
    ".failed .text{color:#f15c6d}",
    ".actions{display:flex;justify-content:flex-end;gap:4px}",
    ".card button{all:unset;cursor:pointer;padding:6px 8px;border-radius:6px;color:#21c063;font-weight:600;pointer-events:auto}",
    ".card button:hover,.card button:focus-visible{background:rgba(255,255,255,.08)}",
    ".card button.close{color:#aebac1;font-weight:400}"
  ].join("");

  var host = null;
  var root = null;
  var cardEl = null;
  var message = null;
  var busy = false;
  var started = false;
  var domObserver = null;
  var records = new Map();
  var containers = new Map();
  var capturedBlobs = new Map();

  function label(key) {
    return (TEXT[window.__WR_LANG] || TEXT.en)[key];
  }

  function failure(key) {
    var error = new Error(key);
    error.label = key;
    return error;
  }

  function number(value, fallback) {
    return typeof value === "number" && isFinite(value) ? value : fallback;
  }

  function connected(el) {
    if (!el) return false;
    if (typeof el.isConnected === "boolean") return el.isConnected;
    return !!(el.parentNode || el.parent);
  }

  function parentOf(el) {
    return el && (el.parentElement || el.parentNode || el.parent) || null;
  }

  function removeNode(el) {
    if (!el) return;
    if (typeof el.remove === "function") {
      try { el.remove(); return; } catch (e) {}
    }
    var parent = parentOf(el);
    if (parent && typeof parent.removeChild === "function") parent.removeChild(el);
  }

  function styleOf(el) {
    if (!el) return null;
    try {
      var fn = typeof getComputedStyle === "function" ? getComputedStyle : window.getComputedStyle;
      if (typeof fn === "function") {
        var computed = fn(el);
        if (computed) return computed;
      }
    } catch (e) {}
    return el.style || null;
  }

  function isScrollable(el) {
    if (!el) return false;
    var style = styleOf(el);
    var value = style && (style.overflowY || style.overflow);
    if (!value && el.style) value = el.style.overflowY || el.style.overflow;
    return /^(auto|scroll|overlay)$/i.test(String(value || "").trim());
  }

  function rectOf(el) {
    if (!el || typeof el.getBoundingClientRect !== "function") return null;
    var r;
    try { r = el.getBoundingClientRect(); } catch (e) { return null; }
    if (!r) return null;
    var width = number(r.width, NaN);
    var height = number(r.height, NaN);
    var left = number(r.left, NaN);
    var top = number(r.top, NaN);
    var right = number(r.right, isFinite(left) && isFinite(width) ? left + width : NaN);
    var bottom = number(r.bottom, isFinite(top) && isFinite(height) ? top + height : NaN);
    if (!isFinite(left) && isFinite(right) && isFinite(width)) left = right - width;
    if (!isFinite(top) && isFinite(bottom) && isFinite(height)) top = bottom - height;
    if (!isFinite(width) && isFinite(left) && isFinite(right)) width = right - left;
    if (!isFinite(height) && isFinite(top) && isFinite(bottom)) height = bottom - top;
    if (!isFinite(left) || !isFinite(top) || !isFinite(right) || !isFinite(bottom)) return null;
    return { left: left, top: top, right: right, bottom: bottom, width: width, height: height };
  }

  function findContainer(audio) {
    var main = null;
    try { main = typeof document.querySelector === "function" ? document.querySelector("#main") : null; } catch (e) { main = null; }
    var matchedMain = null;
    var el = parentOf(audio);
    while (el && el !== document.body && el !== document.documentElement) {
      if (isScrollable(el)) return el;
      if (main && el === main) matchedMain = main;
      el = parentOf(el);
    }
    if (isScrollable(document.documentElement)) return document.documentElement;
    if (isScrollable(document.body)) return document.body;
    if (main && (matchedMain || (typeof main.contains === "function" && main.contains(audio)))) return main;
    return null;
  }

  function installBlobCapture() {
    var api = typeof URL !== "undefined" ? URL : (window.URL || null);
    if (!api || typeof api.createObjectURL !== "function") return;
    var original = api.createObjectURL;
    try {
      api.createObjectURL = function (blob) {
        var url = original.apply(this, arguments);
        try {
          if (blob && typeof url === "string") {
            if (capturedBlobs.size >= MAX_CAPTURED) {
              capturedBlobs.delete(capturedBlobs.keys().next().value);
            }
            capturedBlobs.set(url, blob);
          }
        } catch (e) {}
        return url;
      };
    } catch (e) {}
  }

  function ensureHost() {
    if (!document.body) return false;
    if (!host) {
      host = document.createElement("div");
      host.setAttribute("data-whatrust", "voice");
      host.style.position = "fixed";
      host.style.top = "0";
      host.style.left = "0";
      host.style.width = "0";
      host.style.height = "0";
      host.style.overflow = "visible";
      host.style.pointerEvents = "none";
      host.style.zIndex = String(Z_INDEX);
      root = typeof host.attachShadow === "function" ? host.attachShadow({ mode: "closed" }) : host;
      var style = document.createElement("style");
      style.textContent = CSS;
      root.appendChild(style);
    }
    if (!connected(host)) document.body.appendChild(host);
    return true;
  }

  function makeButton(audio) {
    var el = document.createElement("button");
    el.type = "button";
    el.className = "transcribe";
    el.textContent = label("menu");
    el.title = label("menu");
    el.setAttribute("aria-label", label("menu"));
    el.setAttribute("data-whatrust", "transcribe");
    el.style.pointerEvents = "auto";
    el.addEventListener("click", function (event) {
      if (event) {
        if (typeof event.preventDefault === "function") event.preventDefault();
        if (typeof event.stopPropagation === "function") event.stopPropagation();
      }
      transcribe(audio);
    });
    return el;
  }

  function cardButton(text, className, onClick) {
    var el = document.createElement("button");
    el.type = "button";
    el.className = className;
    el.textContent = text;
    el.addEventListener("click", onClick);
    return el;
  }

  function stateFor(container) {
    var state = containers.get(container);
    if (state) return state;
    state = { resize: null, intersection: null, listened: false };
    var RO = typeof ResizeObserver === "function" ? ResizeObserver : window.ResizeObserver;
    if (typeof RO === "function") {
      try {
        state.resize = new RO(function () { layout(); });
        state.resize.observe(container);
      } catch (e) { state.resize = null; }
    }
    var IO = typeof IntersectionObserver === "function" ? IntersectionObserver : window.IntersectionObserver;
    if (typeof IO === "function") {
      try {
        state.intersection = new IO(function (entries) {
          for (var i = 0; i < entries.length; i++) {
            var entry = entries[i];
            var rec = entry && records.get(entry.target);
            if (rec) rec.inView = entry.isIntersecting !== false;
          }
          layout();
        }, { root: container, threshold: 0 });
      } catch (e) { state.intersection = null; }
    }
    if (container && typeof container.addEventListener === "function") {
      try {
        container.addEventListener("scroll", onScroll, { passive: true });
        state.listened = true;
      } catch (e) {
        try { container.addEventListener("scroll", onScroll, true); } catch (e2) {}
      }
    }
    containers.set(container, state);
    return state;
  }

  function addRecord(audio, container) {
    if (!ensureHost()) return null;
    var button = makeButton(audio);
    root.appendChild(button);
    var rec = { audio: audio, container: container, button: button, inView: true };
    records.set(audio, rec);
    var state = stateFor(container);
    if (state.intersection) {
      try { state.intersection.observe(audio); } catch (e) {}
    }
    return rec;
  }

  function moveRecord(rec, container) {
    var previous = containers.get(rec.container);
    if (previous && previous.intersection) {
      try { previous.intersection.unobserve(rec.audio); } catch (e) {}
    }
    rec.container = container;
    rec.inView = true;
    var state = stateFor(container);
    if (state.intersection) {
      try { state.intersection.observe(rec.audio); } catch (e) {}
    }
  }

  function dropRecord(rec) {
    var state = containers.get(rec.container);
    if (state && state.intersection) {
      try { state.intersection.unobserve(rec.audio); } catch (e) {}
    }
    removeNode(rec.button);
    records.delete(rec.audio);
  }

  function releaseContainers() {
    containers.forEach(function (state, container) {
      var used = false;
      records.forEach(function (rec) { if (rec.container === container) used = true; });
      if (used) return;
      if (state.resize) { try { state.resize.disconnect(); } catch (e) {} }
      if (state.intersection) { try { state.intersection.disconnect(); } catch (e) {} }
      if (state.listened && container && typeof container.removeEventListener === "function") {
        try { container.removeEventListener("scroll", onScroll, { passive: true }); } catch (e) {}
      }
      containers.delete(container);
    });
  }

  function positionRecord(rec) {
    var button = rec.button;
    var container = rec.container;
    var audio = rec.audio;
    if (!connected(audio) || !connected(container)) {
      button.hidden = true;
      return;
    }
    var audioRect = rectOf(audio);
    var containerRect = rectOf(container);
    if (!audioRect || !containerRect) {
      button.hidden = true;
      return;
    }
    var visible = rec.inView !== false && audioRect.width > 0 && audioRect.height > 0;
    if (visible && (containerRect.bottom - containerRect.top) > 0) {
      visible = audioRect.bottom > containerRect.top && audioRect.top < containerRect.bottom;
    }
    button.hidden = !visible;
    if (!visible) return;
    var chatCenterX = (containerRect.left + containerRect.right) / 2;
    var audioCenterX = (audioRect.left + audioRect.right) / 2;
    var incoming = audioCenterX < chatCenterX;
    var left = incoming ? containerRect.right - EDGE : containerRect.left + EDGE;
    var top = audioRect.top + audioRect.height / 2;
    button.style.position = "fixed";
    button.style.left = left + "px";
    button.style.top = top + "px";
    button.style.right = "auto";
    button.style.transform = incoming ? "translate(-100%,-50%)" : "translate(0,-50%)";
    button.style.pointerEvents = "auto";
    button.setAttribute("data-side", incoming ? "incoming" : "outgoing");
  }

  function layout() {
    if (cardEl) place(cardEl);
    records.forEach(function (rec) { positionRecord(rec); });
  }

  function onScroll() {
    layout();
  }

  function sync() {
    if (!document.body) return;
    var list = [];
    try {
      if (typeof document.querySelectorAll === "function") list = document.querySelectorAll("audio") || [];
    } catch (e) { list = []; }
    var seen = new Set();
    for (var i = 0; i < list.length; i++) {
      var audio = list[i];
      if (!audio || seen.has(audio) || audio.isConnected === false) continue;
      var rec = records.get(audio);
      var container = findContainer(audio);
      if (!container) {
        if (rec) dropRecord(rec);
        continue;
      }
      if (!rec) {
        rec = addRecord(audio, container);
        if (!rec) continue;
      } else if (rec.container !== container) {
        moveRecord(rec, container);
      }
      seen.add(audio);
    }
    var stale = [];
    records.forEach(function (rec, audio) {
      if (!seen.has(audio)) stale.push(rec);
    });
    stale.forEach(dropRecord);
    releaseContainers();
    layout();
    if (!records.size && !cardEl && host && connected(host)) removeNode(host);
  }

  function mountCard() {
    return ensureHost();
  }

  function hide() {
    message = null;
    if (cardEl) {
      removeNode(cardEl);
      cardEl = null;
    }
    if (!records.size && host && connected(host)) removeNode(host);
  }

  function render(text, buttons, failed) {
    if (!mountCard()) return;
    if (cardEl) {
      removeNode(cardEl);
      cardEl = null;
    }
    var card = document.createElement("div");
    card.className = failed ? "card failed" : "card";
    card.setAttribute("role", "status");
    var body = document.createElement("p");
    body.className = "text";
    body.dir = "auto";
    body.textContent = text;
    card.appendChild(body);
    var actions = document.createElement("div");
    actions.className = "actions";
    buttons.forEach(function (el) { actions.appendChild(el); });
    if (!busy) actions.appendChild(cardButton(label("close"), "close", hide));
    card.appendChild(actions);
    root.appendChild(card);
    cardEl = card;
    place(card);
  }

  function place(card) {
    var chat = typeof document.querySelector === "function" ? document.querySelector("#main") : null;
    var box = chat && typeof chat.getBoundingClientRect === "function" ? chat.getBoundingClientRect() : null;
    if (!box || !box.width) return;
    card.style.right = "auto";
    card.style.left = box.left + EDGE + "px";
    card.style.maxWidth = Math.min(MAX_WIDTH, box.width - EDGE * 2) + "px";
  }

  function showText(text) {
    if (!text) return render(label("empty"), []);
    var copy = cardButton(label("copy"), "copy", function () {
      navigator.clipboard.writeText(text).then(function () {
        copy.textContent = label("copied");
        var shown = message;
        setTimeout(function () { if (message === shown) hide(); }, COPIED_SHOWN);
      }, function () {});
    });
    render(text, [copy]);
  }

  function decode(blob) {
    return blob.arrayBuffer().then(function (bytes) {
      return new OfflineAudioContext(1, 1, RATE).decodeAudioData(bytes);
    }).catch(function () {
      throw failure("decode");
    });
  }

  function encodeWav(audio) {
    if (audio.duration > MAX_SECONDS) throw failure("long");
    var channels = [];
    for (var c = 0; c < audio.numberOfChannels; c++) channels.push(audio.getChannelData(c));
    var view = new DataView(new ArrayBuffer(WAV_HEADER + audio.length * 2));
    function ascii(at, text) {
      for (var i = 0; i < text.length; i++) view.setUint8(at + i, text.charCodeAt(i));
    }
    ascii(0, "RIFF");
    view.setUint32(4, view.byteLength - 8, true);
    ascii(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, RATE, true);
    view.setUint32(28, RATE * 2, true);
    view.setUint16(32, 2, true);
    view.setUint16(34, 16, true);
    ascii(36, "data");
    view.setUint32(40, audio.length * 2, true);
    for (var i = 0; i < audio.length; i++) {
      var sum = 0;
      for (var n = 0; n < channels.length; n++) sum += channels[n][i];
      var sample = Math.max(-1, Math.min(1, sum / channels.length));
      view.setInt16(WAV_HEADER + i * 2, Math.round(sample * 32767), true);
    }
    return view.buffer;
  }

  function toBase64(buffer) {
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onload = function () { resolve(reader.result.slice(reader.result.indexOf(",") + 1)); };
      reader.onerror = function () { reject(failure("decode")); };
      reader.readAsDataURL(new Blob([buffer]));
    });
  }

  function elementBlob(audio) {
    try {
      var object = audio && audio.srcObject;
      if (object && typeof Blob !== "undefined" && object instanceof Blob) return object;
    } catch (e) {}
    return null;
  }

  function sourceOf(audio) {
    try {
      if (audio.currentSrc) return String(audio.currentSrc);
      if (audio.src) return String(audio.src);
      if (typeof audio.getAttribute === "function") {
        var attr = audio.getAttribute("src");
        if (attr) return String(attr);
      }
      if (typeof audio.querySelector === "function") {
        var source = audio.querySelector("source");
        if (source) {
          var nested = source.src || (typeof source.getAttribute === "function" && source.getAttribute("src"));
          if (nested) return String(nested);
        }
      }
    } catch (e) {}
    return "";
  }

  function readAudio(audio) {
    var direct = elementBlob(audio);
    if (direct) return Promise.resolve(direct);
    var src = sourceOf(audio);
    if (!src) return Promise.reject(failure("decode"));
    var fallback = capturedBlobs.get(src) || null;
    var fetcher = typeof fetch === "function" ? fetch : (window.fetch || null);
    if (typeof fetcher === "function") {
      return Promise.resolve().then(function () {
        return fetcher(src);
      }).then(function (response) {
        if (!response || typeof response.blob !== "function") throw failure("decode");
        return response.blob();
      }).catch(function () {
        if (fallback) return fallback;
        throw failure("decode");
      });
    }
    if (fallback) return Promise.resolve(fallback);
    return Promise.reject(failure("decode"));
  }

  function run() {
    return message.audio
      .then(decode)
      .then(encodeWav)
      .then(toBase64)
      .then(function (wav) { return window.__TAURI__.core.invoke("transcribe_voice", { wav: wav }); })
      .then(function (text) {
        busy = false;
        showText(text);
      }, function (error) {
        busy = false;
        render(error && error.label ? label(error.label) : String(error), [
          cardButton(label("menu"), "retry", function () { transcribe(); })
        ], true);
      });
  }

  function transcribe(audio) {
    if (busy) return Promise.resolve();
    if (audio) message = { audio: readAudio(audio) };
    if (!message) return Promise.resolve();
    busy = true;
    render(label("busy"), []);
    return run();
  }

  function start() {
    if (started) return;
    started = true;
    var MO = typeof MutationObserver === "function" ? MutationObserver : window.MutationObserver;
    if (typeof MO === "function") {
      try {
        domObserver = new MO(function () { sync(); });
        var target = document.body || document.documentElement;
        if (target) domObserver.observe(target, { childList: true, subtree: true });
      } catch (e) { domObserver = null; }
    }
    if (window && typeof window.addEventListener === "function") {
      window.addEventListener("resize", layout);
      try { window.addEventListener("scroll", onScroll, { passive: true }); } catch (e) {}
    }
    if (typeof document.addEventListener === "function") {
      try { document.addEventListener("scroll", onScroll, { capture: true, passive: true }); } catch (e) {
        try { document.addEventListener("scroll", onScroll, true); } catch (e2) {}
      }
    }
    installBlobCapture();
    sync();
  }

  if (document.body) start();
  else if (typeof document.addEventListener === "function") {
    document.addEventListener("DOMContentLoaded", start, { once: true });
  }

  window.__whatrustVoice = true;
})();
