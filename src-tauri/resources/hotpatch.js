(function () {
  "use strict";
  if (window.location.origin !== "https://web.whatsapp.com") return;
  if (window.__whatrustHotpatchInstalled) return;
  window.__whatrustHotpatchInstalled = true;

  var STYLE_ID = "__whatrust_hotpatch_style";
  var state = { revision: 0, selectors: {}, css: "" };

  function normalize(m) {
    var selectors = {};
    if (m && typeof m === "object" && m.selectors && typeof m.selectors === "object") {
      Object.keys(m.selectors).forEach(function (key) {
        var list = m.selectors[key];
        if (!Array.isArray(list)) return;
        selectors[key] = list.filter(function (s) {
          return typeof s === "string" && s.length > 0;
        });
      });
    }
    return {
      revision: m && typeof m.revision === "number" ? m.revision : 0,
      selectors: selectors,
      css: m && typeof m.css === "string" ? m.css : ""
    };
  }

  function applyCss(css) {
    var root = document.head || document.documentElement;
    if (!root) return false;
    var style = document.getElementById(STYLE_ID);
    if (!css) {
      if (style && style.parentNode) style.parentNode.removeChild(style);
      return true;
    }
    if (!style) {
      style = document.createElement("style");
      style.id = STYLE_ID;
      (document.head || root).appendChild(style);
    }
    style.textContent = css;
    return true;
  }

  function installCss() {
    if (applyCss(state.css)) return;
    document.addEventListener("DOMContentLoaded", function () {
      applyCss(state.css);
    }, { once: true });
  }

  function selectorList(key, fallback) {
    var base = Array.isArray(fallback) ? fallback : [];
    var extra = state.selectors && state.selectors[key];
    if (!Array.isArray(extra) || !extra.length) return base.slice();
    return extra.concat(base);
  }

  function apply(manifest, options) {
    state = normalize(manifest);
    installCss();
    window.__whatrustHotpatch = {
      version: state.revision,
      revision: state.revision,
      selectors: state.selectors,
      css: state.css,
      selector: selectorList,
      apply: apply
    };
    if (!(options && options.silent)) {
      try {
        if (typeof window.__whatrustPrivacyRefresh === "function") {
          window.__whatrustPrivacyRefresh();
        }
      } catch (e) {}
    }
    return window.__whatrustHotpatch;
  }

  apply(window.__WR_HOTPATCH__, { silent: true });
  window.__whatrustHotpatchApply = function (manifest) {
    return apply(manifest);
  };
})();
