// Zero-dependency behavioral tests for settings-ui/panel.js + main.js
// dirty-state tracking across languages and instant-save controls (Refs #138).
// Run: node settings-ui/panel.test.mjs
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import assert from "node:assert/strict";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const realI18n = require("./i18n.js");
const hotkeySrc = readFileSync(join(here, "hotkey.js"), "utf8");
const mainSrc = readFileSync(join(here, "main.js"), "utf8");
const panelSrc = readFileSync(join(here, "panel.js"), "utf8");

const flush = () => new Promise((r) => setTimeout(r, 0));

function createHarness(opts = {}) {
  const winListeners = new Map();
  const docListeners = new Map();
  const elements = new Map();
  const intervals = [];
  const timeouts = [];
  const invokeCalls = [];
  const confirmCalls = [];

  let currentLang = opts.initialLang || "en";
  let storedSettings = {
    platform: "windows",
    language: currentLang,
    zoom: 1,
    theme: "system",
    title_bar: "auto",
    rendering: "auto",
    close_to_tray: true,
    start_minimized: false,
    autostart: false,
    notifications: true,
    notification_sound: true,
    notification_volume: 100,
    call_volume: 80,
    suppress_web_notification_sounds: false,
    hotkey_enabled: true,
    hotkey: "CmdOrCtrl+Shift+W",
    blur_hotkey_enabled: true,
    blur_hotkey: "CmdOrCtrl+Shift+B",
    menu_bar_icon: true,
    menubar_only: false,
    menubar_supported: false,
    hide_dock_icon: false,
    notify_when_focused: false,
    notify_active_chat: false,
    respect_muted: true,
    quiet_hours: false,
    quiet_start: "22:00",
    quiet_end: "08:00",
    single_window: false,
    single_window_supported: false,
    single_window_active: false,
    auto_update_check: true,
    auto_update_install: false,
    hide_app_banner: false,
    page_overlays: true,
    sidebar_resize: false,
    idb_probe_workaround: false,
    show_unread_counts: true,
    show_profile_picker: false,
    sleep_idle_hours: 0,
    download_dir: null,
    custom_icon: false,
    proxy_mode: "off",
    proxy_host: "",
    proxy_port: 0,
    proxy_supported: true,
    proxy_in_use: "",
  };

  function translateText(s) {
    const key = realI18n.norm(s);
    const table = { en: realI18n.EN, es: realI18n.ES, ar: realI18n.AR, id: realI18n.ID }[currentLang];
    if (!table) return s;
    if (Object.prototype.hasOwnProperty.call(table, key)) return table[key];
    if (Object.prototype.hasOwnProperty.call(realI18n.EN, key)) return realI18n.EN[key];
    return s;
  }

  function addListener(map, type, fn) {
    if (!map.has(type)) map.set(type, []);
    map.get(type).push(fn);
  }
  function dispatchMap(map, event) {
    const list = map.get(event.type) || [];
    for (const fn of [...list]) fn.call(null, event);
  }

  class FakeEl {
    constructor(id, tag = "DIV") {
      this.id = id;
      this.tagName = tag;
      this.listeners = new Map();
      this.children = [];
      this.options = [];
      this.dataset = {};
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this._value = "";
      this._textContent = "";
      this.title = "";
      this.scrollTop = 0;
      this.parent = null;
    }
    get value() { return this._value; }
    set value(v) { this._value = String(v); }
    get textContent() { return this._textContent; }
    set textContent(v) {
      // Simulate i18n.js MutationObserver translating text written to the DOM.
      this._textContent = this.id === "note" ? translateText(String(v)) : String(v);
    }
    addEventListener(type, fn) { addListener(this.listeners, type, fn); }
    dispatchEvent(event) {
      if (!event.target) event.target = this;
      dispatchMap(this.listeners, event);
      if (this.parent) this.parent.dispatchEvent(event);
    }
    appendChild(c) { c.parent = this; this.children.push(c); return c; }
    append(...nodes) { for (const n of nodes) this.appendChild(n); }
    replaceChildren() { this.children = []; }
    insertBefore(node, ref) {
      const idx = ref ? this.options.indexOf(ref) : -1;
      if (idx >= 0) this.options.splice(idx, 0, node);
      else this.options.push(node);
    }
    remove() {}
    setAttribute() {}
    closest() {
      const lbl = new FakeEl("", "LABEL");
      const title = new FakeEl("", "SPAN");
      const sub = new FakeEl("", "SPAN");
      lbl.querySelector = (sel) => (sel === ".row-title" ? title : sub);
      return lbl;
    }
    querySelector() { return null; }
  }

  const prefsEl = new FakeEl("prefs", "MAIN");
  const getEl = (id) => {
    if (!elements.has(id)) {
      const el = new FakeEl(id);
      if (["close_to_tray", "language", "zoom", "theme", "title_bar", "rendering", "sleep_idle_hours", "quiet_hours", "quiet_start", "quiet_end", "proxy_mode", "proxy_host", "proxy_port", "hotkey", "blur_hotkey", "notification_sound", "notification_volume", "call_volume", "auto_update_check", "auto_update_install"].includes(id)) {
        el.parent = prefsEl;
      }
      if (id === "zoom") {
        const opt = new FakeEl("", "OPTION");
        opt.value = "1";
        el.options.push(opt);
      }
      elements.set(id, el);
    }
    return elements.get(id);
  };

  const ctx = {
    Event: class Event {
      constructor(type, init = {}) {
        this.type = type;
        this.bubbles = !!init.bubbles;
        this.defaultPrevented = false;
        this.target = null;
      }
      preventDefault() { this.defaultPrevented = true; }
    },
    navigator: { platform: "Win32", userAgent: "Windows" },
    location: { hash: "" },
    history: { replaceState() {} },
    setTimeout: (fn, ms) => {
      const id = setTimeout(fn, opts.fastTimers ? 0 : ms);
      timeouts.push(id);
      return id;
    },
    clearTimeout,
    setInterval: (fn, ms) => {
      const id = { fn, ms };
      intervals.push(id);
      return id;
    },
    clearInterval: () => {},
    I18n: {
      lang: () => currentLang,
      locale: () => (currentLang === "id" ? "id" : currentLang),
      setLang: (next) => { currentLang = next; },
    },
    t: (s, args) => {
      let out = translateText(s);
      if (args) {
        for (let i = 0; i < args.length; i++) out = out.split("{" + i + "}").join(String(args[i]));
      }
      return out;
    },
    Dlg: {
      confirm: async (message, o) => {
        confirmCalls.push({ message, opts: o });
        return opts.confirmResult ?? false;
      },
      alert: async () => {},
      prompt: async () => null,
    },
    __TAURI__: {
      core: {
        invoke: async (cmd, payload) => {
          invokeCalls.push({ cmd, payload });
          if (cmd === "get_settings") return { ...storedSettings };
          if (cmd === "set_settings") {
            if (opts.onSetSettings) return await opts.onSetSettings(payload.settings, storedSettings);
            storedSettings = { ...payload.settings };
            return opts.saveWarning ?? null;
          }
          if (cmd === "list_accounts") return [];
          if (cmd === "get_lock_status") return { enabled: false };
          if (cmd === "notification_diagnostics") return { accounts: [], adapters: {}, recent: [], native: {}, recording: true, version: "0.7.1" };
          return null;
        },
      },
    },
    document: {
      readyState: "complete",
      hidden: true,
      activeElement: null,
      documentElement: { lang: currentLang, dir: "ltr", dataset: {} },
      getElementById: getEl,
      querySelector: (sel) => (sel === ".prefs" ? prefsEl : null),
      querySelectorAll: () => [],
      createElement: (tag) => new FakeEl("", tag.toUpperCase()),
      createElementNS: () => new FakeEl("", "SVG"),
      addEventListener: (type, fn) => addListener(docListeners, type, fn),
    },
    addEventListener: (type, fn) => addListener(winListeners, type, fn),
    removeEventListener: () => {},
    dispatchEvent: (ev) => dispatchMap(winListeners, ev),
  };
  ctx.window = ctx;
  ctx.globalThis = ctx;

  vm.createContext(ctx);
  vm.runInContext(hotkeySrc, ctx);
  vm.runInContext(mainSrc, ctx);
  dispatchMap(winListeners, new ctx.Event("DOMContentLoaded"));
  vm.runInContext(panelSrc, ctx);

  return {
    ctx,
    getEl,
    invokeCalls,
    confirmCalls,
    cleanup: () => { for (const id of timeouts) clearTimeout(id); },
    async fireInput(id, value) {
      const el = getEl(id);
      if (value !== undefined) el.value = value;
      el.dispatchEvent(new ctx.Event("input", { bubbles: true }));
    },
    async changeControl(id, value) {
      const el = getEl(id);
      if (typeof value === "boolean") el.checked = value;
      else if (value !== undefined) el.value = value;
      el.dispatchEvent(new ctx.Event("input", { bubbles: true }));
      el.dispatchEvent(new ctx.Event("change", { bubbles: true }));
      await flush();
    },
    async clickSave() {
      const btn = getEl("save");
      btn.dispatchEvent(new ctx.Event("click"));
      await flush();
      // Give the legacy 400ms timer a chance to run if present.
      await new Promise((r) => setTimeout(r, 420));
    },
    async clickBack() {
      await getEl("back-to-chat").onclick();
    },
  };
}

let failures = 0;
async function check(name, fn) {
  try {
    await fn();
    console.log("  ok  " + name);
  } catch (e) {
    failures++;
    console.error("  FAIL " + name + "\n       " + (e && e.stack ? e.stack : e));
  }
}

for (const lang of ["id", "es", "ar", "tr", "en", "pt-BR"]) {
  await check(`saving after switching language to ${lang} clears dirty so Back does not prompt`, async () => {
    const h = createHarness({ initialLang: "en" });
    try {
      await flush();
      await h.changeControl("language", lang);
      await h.clickSave();
      await h.clickBack();
      assert.equal(h.confirmCalls.length, 0, "expected no 'Leave without saving?' prompt");
      assert.ok(h.invokeCalls.some((c) => c.cmd === "close_app_panel"), "expected panel to close");
    } finally {
      h.cleanup();
    }
  });
}

await check("instant-save control (language) clears dirty without clicking Save button", async () => {
  const h = createHarness({ initialLang: "en" });
  try {
    await flush();
    await h.changeControl("language", "id");
    await h.clickBack();
    assert.equal(h.confirmCalls.length, 0, "expected no prompt after instant-save");
    assert.ok(h.invokeCalls.some((c) => c.cmd === "close_app_panel"));
  } finally {
    h.cleanup();
  }
});

await check("save returning a warning still clears dirty", async () => {
  const h = createHarness({ initialLang: "id", saveWarning: "restart needed" });
  try {
    await flush();
    await h.fireInput("close_to_tray");
    await h.clickSave();
    await h.clickBack();
    assert.equal(h.confirmCalls.length, 0);
    assert.ok(h.invokeCalls.some((c) => c.cmd === "close_app_panel"));
  } finally {
    h.cleanup();
  }
});

await check("the volume slider shows its value, saves on release and follows the sound switch", async () => {
  const h = createHarness({ initialLang: "en" });
  try {
    await flush();
    const slider = h.getEl("notification_volume");
    assert.equal(slider.value, "100");
    assert.equal(slider.disabled, false);
    await h.fireInput("notification_volume", "35");
    assert.equal(h.getEl("notification_volume_value").textContent, "35%");
    assert.ok(!h.invokeCalls.some((c) => c.cmd === "set_settings"), "dragging does not save");
    await h.changeControl("notification_volume", "0");
    const saved = h.invokeCalls.filter((c) => c.cmd === "set_settings").pop();
    assert.equal(saved.payload.settings.notification_volume, 0, "0 is kept, not read as unset");
    await h.clickBack();
    assert.equal(h.confirmCalls.length, 0, "saved on release, so Back does not prompt");
    await h.changeControl("notification_sound", false);
    assert.equal(slider.disabled, true);

    const calls = h.getEl("call_volume");
    assert.equal(calls.value, "80");
    assert.ok(!calls.disabled, "calls ring whatever the notification sound switch says");
    await h.changeControl("call_volume", "20");
    assert.equal(h.getEl("call_volume_value").textContent, "20%");
    const both = h.invokeCalls.filter((c) => c.cmd === "set_settings").pop().payload.settings;
    assert.equal(both.call_volume, 20);
    assert.equal(both.notification_volume, 0, "the two volumes are independent");
  } finally {
    h.cleanup();
  }
});

await check("failed save keeps dirty true and prompts before leaving", async () => {
  const h = createHarness({
    initialLang: "id",
    onSetSettings: async () => { throw new Error("invalid proxy"); },
  });
  try {
    await flush();
    await h.fireInput("proxy_port", "bad");
    await h.clickSave();
    await h.clickBack();
    assert.equal(h.confirmCalls.length, 1, "expected confirm prompt when save failed");
    assert.ok(!h.invokeCalls.some((c) => c.cmd === "close_app_panel"));
  } finally {
    h.cleanup();
  }
});

await check("unsaved edit prompts before closing panel", async () => {
  const h = createHarness({ initialLang: "id" });
  try {
    await flush();
    await h.fireInput("close_to_tray");
    await h.clickBack();
    assert.equal(h.confirmCalls.length, 1, "expected confirm prompt for unsaved edit");
    assert.ok(!h.invokeCalls.some((c) => c.cmd === "close_app_panel"));
  } finally {
    h.cleanup();
  }
});

if (failures) process.exit(1);

// Every settings section in the sidebar needs an icon: a missing one leaves a blank gap (seen with Issues).
{
  const fs = await import("node:fs");
  const html = fs.readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const js = fs.readFileSync(new URL("./panel.js", import.meta.url), "utf8");
  const nav = html.slice(html.indexOf('class="settings-nav"'), html.indexOf("</nav>"));
  const icons = js.slice(js.indexOf("const paths={"), js.indexOf("function showSection"));
  const keys = [...nav.matchAll(/href="#sec-([a-z]+)"/g)].map((m) => m[1]);
  if (keys.length < 9) throw new Error("sidebar links not found");
  for (const key of keys) if (!icons.includes(`${key}:'M`)) throw new Error(`no sidebar icon for ${key}`);
  console.log("ok - every settings section has an icon");
}
