// whatRust: transcribe a voice message with the program chosen in Settings.
// Opt-in; not injected otherwise. WhatsApp decrypts a voice message in the page
// and plays it from a blob: URL, so playing one is what offers the button. The
// message menu gets an entry too: it presses WhatsApp's own Download and keeps
// the file instead of saving it. The
// audio is decoded here to a 16 kHz mono WAV, because WebViews already have the
// Opus decoder the transcription programs lack, and goes to Rust (voice.rs).
// The card lives in a shadow root outside #app, away from WhatsApp's markup.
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
  var MENU_WAIT = 1500;
  var DOWNLOAD_WAIT = 30000;
  var AUDIO_FILE = /\.(ogg|oga|opus|mp3|m4a|aac|mp4|wav)$/i;
  var ICON = "M4 5h16v2H4zM4 9h16v2H4zM4 13h10v2H4zM4 17h7v2H4z";
  var TEXT = {
    "pt-BR": { menu: "Transcrever", offer: "Transcrever mensagem de voz", busy: "Transcrevendo…", empty: "Nenhuma fala reconhecida.", copy: "Copiar", copied: "Copiado", close: "Fechar", decode: "Não foi possível ler este áudio.", long: "O áudio passa de 15 minutos." },
    en: { menu: "Transcribe", offer: "Transcribe voice message", busy: "Transcribing…", empty: "No speech recognised.", copy: "Copy", copied: "Copied", close: "Close", decode: "This audio could not be read.", long: "The audio is longer than 15 minutes." },
    es: { menu: "Transcribir", offer: "Transcribir mensaje de voz", busy: "Transcribiendo…", empty: "No se reconoció voz.", copy: "Copiar", copied: "Copiado", close: "Cerrar", decode: "No se pudo leer este audio.", long: "El audio dura más de 15 minutos." },
    ar: { menu: "تحويل إلى نص", offer: "تحويل الرسالة الصوتية إلى نص", busy: "جارٍ التحويل…", empty: "لم يتم التعرف على كلام.", copy: "نسخ", copied: "تم النسخ", close: "إغلاق", decode: "تعذرت قراءة هذا المقطع الصوتي.", long: "المقطع الصوتي أطول من 15 دقيقة." },
    id: { menu: "Transkripsikan", offer: "Transkripsikan pesan suara", busy: "Mentranskripsikan…", empty: "Tidak ada ucapan yang dikenali.", copy: "Salin", copied: "Disalin", close: "Tutup", decode: "Audio ini tidak dapat dibaca.", long: "Audio lebih dari 15 menit." },
    tr: { menu: "Yazıya dök", offer: "Sesli mesajı yazıya dök", busy: "Yazıya dökülüyor…", empty: "Konuşma algılanmadı.", copy: "Kopyala", copied: "Kopyalandı", close: "Kapat", decode: "Bu ses okunamadı.", long: "Ses 15 dakikadan uzun." }
  };
  var CSS = [
    ":host{all:initial}",
    ".card{position:fixed;right:24px;bottom:84px;z-index:2147483646;box-sizing:border-box;max-width:min(420px,calc(100vw - 48px));padding:8px;border-radius:12px;background:#233138;color:#e9edef;box-shadow:0 4px 18px rgba(0,0,0,.35);font:14px/1.45 system-ui,-apple-system,'Segoe UI',Roboto,Ubuntu,sans-serif}",
    ".text{margin:0;padding:6px 8px;max-height:40vh;overflow-y:auto;white-space:pre-wrap;overflow-wrap:anywhere;user-select:text;-webkit-user-select:text}",
    ".failed .text{color:#f15c6d}",
    ".actions{display:flex;justify-content:flex-end;gap:4px}",
    "button{all:unset;cursor:pointer;padding:6px 8px;border-radius:6px;color:#21c063;font-weight:600}",
    "button:hover,button:focus-visible{background:rgba(255,255,255,.08)}",
    "button.close{color:#aebac1;font-weight:400}"
  ].join("");

  var host = null;
  var root = null;
  var message = null;
  var busy = false;
  var keepDownload = null;
  var menuObserver = null;
  var menuTimer = 0;

  function label(key) {
    return (TEXT[window.__WR_LANG] || TEXT.en)[key];
  }

  function failure(key) {
    var error = new Error(key);
    error.label = key;
    return error;
  }

  function mount() {
    if (host && host.isConnected) return true;
    if (!document.body) return false;
    if (!host) {
      host = document.createElement("div");
      host.setAttribute("data-whatrust", "voice");
      root = host.attachShadow({ mode: "closed" });
    }
    document.body.appendChild(host);
    return true;
  }

  function button(text, className, onClick) {
    var el = document.createElement("button");
    el.type = "button";
    el.className = className;
    el.textContent = text;
    el.addEventListener("click", onClick);
    return el;
  }

  function hide() {
    message = null;
    if (host) host.remove();
  }

  function render(text, buttons, failed) {
    if (!mount()) return;
    var style = document.createElement("style");
    style.textContent = CSS;
    var card = document.createElement("div");
    card.className = failed ? "card failed" : "card";
    card.setAttribute("role", "status");
    if (text) {
      var body = document.createElement("p");
      body.className = "text";
      body.dir = "auto";
      body.textContent = text;
      card.appendChild(body);
    }
    var actions = document.createElement("div");
    actions.className = "actions";
    buttons.forEach(function (el) { actions.appendChild(el); });
    if (!busy) actions.appendChild(button(label("close"), "close", hide));
    card.appendChild(actions);
    root.replaceChildren(style, card);
    place(card);
  }

  function place(card) {
    var chat = document.querySelector("#main");
    var box = chat && chat.getBoundingClientRect();
    if (!box || !box.width) return;
    card.style.right = "auto";
    card.style.left = box.left + EDGE + "px";
    card.style.maxWidth = Math.min(MAX_WIDTH, box.width - EDGE * 2) + "px";
  }

  function follow() {
    var card = host && host.isConnected && root.querySelector(".card");
    if (card) place(card);
  }

  function offer() {
    render("", [button(label("offer"), "offer", transcribe)]);
  }

  function showText(text) {
    if (!text) return render(label("empty"), []);
    var copy = button(label("copy"), "copy", function () {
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

  function transcribe() {
    if (busy || !message) return Promise.resolve();
    busy = true;
    render(label("busy"), []);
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
        render(error && error.label ? label(error.label) : String(error), [button(label("offer"), "offer", transcribe)], true);
      });
  }

  function played(el) {
    if (busy || !(el instanceof HTMLAudioElement)) return;
    var url = el.src || el.currentSrc;
    if (!/^blob:/.test(url) || (message && message.url === url)) return;
    message = { url: url, audio: read(url) };
    offer();
  }

  function read(url) {
    var audio = fetch(url).then(function (response) { return response.blob(); }).catch(function () { throw failure("decode"); });
    audio.catch(function () {});
    return audio;
  }

  function iconMatches(scope, pattern) {
    return Array.from(scope.querySelectorAll("[data-icon],svg > title")).filter(function (el) {
      return pattern.test(el.getAttribute("data-icon") || el.textContent);
    });
  }

  function voiceRow(target) {
    var row = target && target.closest && target.closest('[data-id],[role="row"]');
    if (!row || !row.querySelector('[role="slider"]')) return null;
    return iconMatches(row, /audio|ptt|mic|play|pause/i).length ? row : null;
  }

  function downloadEntry(row) {
    var icons = iconMatches(document, /download/i);
    for (var i = 0; i < icons.length; i++) {
      if (row.contains(icons[i])) continue;
      var entry = icons[i].closest('[role="menuitem"],[role="menu"] li,[role="menu"] button,[role="application"] li,[role="application"] [role="button"]');
      if (entry) return entry;
    }
    return null;
  }

  function relabel(entry, text) {
    var walker = document.createTreeWalker(entry, NodeFilter.SHOW_TEXT);
    var node;
    while ((node = walker.nextNode())) {
      if (node.parentElement.closest("svg") || !node.data.trim()) continue;
      node.data = text;
      text = "";
    }
    entry.setAttribute("aria-label", label("offer"));
    var svg = entry.querySelector("svg");
    if (!svg) return;
    var path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", ICON);
    path.setAttribute("fill", "currentColor");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.replaceChildren(path);
  }

  function addMenuEntry(download) {
    var entry = download.cloneNode(true);
    entry.removeAttribute("id");
    entry.setAttribute("data-whatrust", "transcribe");
    relabel(entry, label("menu"));
    entry.addEventListener("click", function (event) {
      event.preventDefault();
      event.stopPropagation();
      if (busy) return;
      message = { url: "", audio: takeDownload(download) };
      transcribe();
    });
    download.after(entry);
  }

  function takeDownload(download) {
    var audio = new Promise(function (resolve, reject) {
      var timer = setTimeout(function () {
        keepDownload = null;
        reject(failure("decode"));
      }, DOWNLOAD_WAIT);
      keepDownload = function (url) {
        clearTimeout(timer);
        keepDownload = null;
        resolve(read(url));
      };
    });
    audio.catch(function () {});
    download.click();
    return audio;
  }

  function kept(anchor) {
    if (!keepDownload || !AUDIO_FILE.test(anchor.download) || !/^blob:/.test(anchor.href)) return false;
    keepDownload(anchor.href);
    return true;
  }

  function stopWatchingMenu() {
    clearTimeout(menuTimer);
    if (menuObserver) menuObserver.disconnect();
    menuObserver = null;
  }

  function watchMenu(event) {
    var row = voiceRow(event.target);
    if (!row) return;
    stopWatchingMenu();
    function look() {
      var download = downloadEntry(row);
      if (!download) return;
      stopWatchingMenu();
      if (!document.querySelector('[data-whatrust="transcribe"]')) addMenuEntry(download);
    }
    menuObserver = new MutationObserver(look);
    menuObserver.observe(document.body, { childList: true, subtree: true });
    menuTimer = setTimeout(stopWatchingMenu, MENU_WAIT);
  }

  window.addEventListener("resize", follow);
  document.addEventListener("contextmenu", watchMenu, true);
  document.addEventListener("click", watchMenu, true);

  var nativeClick = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function () {
    if (!kept(this)) nativeClick.apply(this, arguments);
  };
  var nativeDispatch = HTMLAnchorElement.prototype.dispatchEvent;
  HTMLAnchorElement.prototype.dispatchEvent = function (event) {
    return event.type === "click" && kept(this) ? true : nativeDispatch.apply(this, arguments);
  };

  var nativePlay = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    try { played(this); } catch (e) {}
    return nativePlay.apply(this, arguments);
  };

  window.__whatrustVoice = true;
})();
