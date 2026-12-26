// whatRust: hide WhatsApp's Meta AI buttons (opt-in).
// "Meta AI" is a brand name, so the button carries it in every language: as an
// accessible label on the side bar button ("Meta AI"), as plain text on the tile
// shown when no chat is open ("Ask Meta AI"). A stylesheet hides the first kind;
// CSS cannot match text, so an observer marks the second kind with an attribute.
// Chats, messages and list rows are never matched, and nothing is removed from
// WhatsApp's DOM. If WhatsApp drops the name, the button simply shows again.
(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__whatrustMetaAi) return;
  window.__whatrustMetaAi = true;

  var STYLE_ID = "__whatrust_hide_meta_ai";
  var MARK = "data-wr-meta-ai";
  var BUTTON = 'button,[role="button"]';
  // An open chat, the chat list, and rows of any other list (channels, contacts).
  var KEEP = '#main,#pane-side,[role="listitem"],[role="row"]';
  // A tile's caption is short; longer text is content that mentions Meta AI.
  var MAX_TEXT = 40;

  var NAMED = ':is([aria-label*="Meta AI"],[title*="Meta AI"])';
  var CSS = ":is(" + BUTTON + "):is([" + MARK + "]," + NAMED + ",:has(" + NAMED + "))" +
    ":not(:is(" + KEEP + ") *){display:none!important}";

  function addStyle() {
    var parent = document.head || document.documentElement;
    if (!parent || document.getElementById(STYLE_ID)) return;
    var style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = CSS;
    parent.appendChild(style);
  }

  // Re-checked when the text changes, so a reused button is shown again.
  function check(button) {
    var text = (button.textContent || "").trim();
    var hide = text.length <= MAX_TEXT && text.indexOf("Meta AI") !== -1;
    if (hide === button.hasAttribute(MARK)) return;
    if (hide) button.setAttribute(MARK, "");
    else button.removeAttribute(MARK);
  }

  function visit(node) {
    var el = node.nodeType === 1 ? node : node.parentElement;
    if (!el || el.closest(KEEP)) return;
    var around = el.closest(BUTTON);
    if (around) check(around);
    if (node.nodeType === 1) node.querySelectorAll(BUTTON).forEach(check);
  }

  function start() {
    addStyle();
    if (document.documentElement) visit(document.documentElement);
  }

  start();
  new MutationObserver(function (records) {
    records.forEach(function (r) {
      if (r.type === "characterData") visit(r.target);
      else {
        // Text swapped inside a button is reported on its parent.
        var around = r.target.nodeType === 1 && r.target.closest(BUTTON);
        if (around) check(around);
        r.addedNodes.forEach(visit);
      }
    });
  }).observe(document, { subtree: true, childList: true, characterData: true });
  // The script runs before the page is parsed: add the style again if it was dropped.
  document.addEventListener("DOMContentLoaded", start);
})();
