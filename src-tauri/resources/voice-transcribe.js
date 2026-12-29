// whatRust: transcribe a voice message with the program chosen in Settings.
// Opt-in; not injected otherwise. WhatsApp decrypts a voice message in the page
// and plays it from a blob: URL, so playing one is what offers the button. The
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
  var TEXT = {
    "pt-BR": { offer: "Transcrever mensagem de voz", busy: "Transcrevendo…", empty: "Nenhuma fala reconhecida.", copy: "Copiar", copied: "Copiado", close: "Fechar", decode: "Não foi possível ler este áudio.", long: "O áudio passa de 15 minutos." },
    en: { offer: "Transcribe voice message", busy: "Transcribing…", empty: "No speech recognised.", copy: "Copy", copied: "Copied", close: "Close", decode: "This audio could not be read.", long: "The audio is longer than 15 minutes." },
    es: { offer: "Transcribir mensaje de voz", busy: "Transcribiendo…", empty: "No se reconoció voz.", copy: "Copiar", copied: "Copiado", close: "Cerrar", decode: "No se pudo leer este audio.", long: "El audio dura más de 15 minutos." },
    ar: { offer: "تحويل الرسالة الصوتية إلى نص", busy: "جارٍ التحويل…", empty: "لم يتم التعرف على كلام.", copy: "نسخ", copied: "تم النسخ", close: "إغلاق", decode: "تعذرت قراءة هذا المقطع الصوتي.", long: "المقطع الصوتي أطول من 15 دقيقة." },
    id: { offer: "Transkripsikan pesan suara", busy: "Mentranskripsikan…", empty: "Tidak ada ucapan yang dikenali.", copy: "Salin", copied: "Disalin", close: "Tutup", decode: "Audio ini tidak dapat dibaca.", long: "Audio lebih dari 15 menit." },
    tr: { offer: "Sesli mesajı yazıya dök", busy: "Yazıya dökülüyor…", empty: "Konuşma algılanmadı.", copy: "Kopyala", copied: "Kopyalandı", close: "Kapat", decode: "Bu ses okunamadı.", long: "Ses 15 dakikadan uzun." }
  };
  var CSS = [
    ":host{all:initial}",
    ".card{position:fixed;inset-inline-end:24px;bottom:84px;z-index:2147483646;box-sizing:border-box;max-width:min(420px,calc(100vw - 48px));padding:8px;border-radius:12px;background:#233138;color:#e9edef;box-shadow:0 4px 18px rgba(0,0,0,.35);font:14px/1.45 system-ui,-apple-system,'Segoe UI',Roboto,Ubuntu,sans-serif}",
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
  }

  function offer() {
    render("", [button(label("offer"), "offer", transcribe)]);
  }

  function showText(text) {
    if (!text) return render(label("empty"), []);
    var copy = button(label("copy"), "copy", function () {
      navigator.clipboard.writeText(text).then(function () {
        copy.textContent = label("copied");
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
    var audio = fetch(url).then(function (response) { return response.blob(); }).catch(function () { throw failure("decode"); });
    audio.catch(function () {});
    message = { url: url, audio: audio };
    offer();
  }

  var nativePlay = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    try { played(this); } catch (e) {}
    return nativePlay.apply(this, arguments);
  };

  window.__whatrustVoice = true;
})();
