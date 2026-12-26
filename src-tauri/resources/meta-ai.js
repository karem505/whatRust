// whatRust: hide WhatsApp's Meta AI buttons (opt-in).
// "Meta AI" is a brand name, so the accessible label carries it in every
// language ("Meta AI", "Ask Meta AI"...). Only buttons are matched, and never
// inside the chat list or an open chat, so chats and messages stay as they are.
// A stylesheet keeps React's DOM untouched; if WhatsApp renames the label the
// button simply shows again.
(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  var STYLE_ID = "__whatrust_hide_meta_ai";
  var NAMED = ':is([aria-label*="Meta AI"],[title*="Meta AI"])';
  var CSS = ":is(button,[role=\"button\"]):is(" + NAMED + ",:has(" + NAMED + "))" +
    ":not(#main *,#pane-side *){display:none!important}";
  function add() {
    var parent = document.head || document.documentElement;
    if (!parent || document.getElementById(STYLE_ID)) return;
    var style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = CSS;
    parent.appendChild(style);
  }
  add();
  // The script runs before the page is parsed: add it again if it was dropped.
  document.addEventListener("DOMContentLoaded", add);
})();
