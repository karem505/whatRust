// Run: node settings-ui/i18n.test.mjs
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import assert from "node:assert/strict";

const require = createRequire(import.meta.url);
const I18n = require("./i18n.js");
const { EN, norm, t } = I18n;
const dir = new URL(".", import.meta.url);
const read = (f) => readFileSync(new URL(f, dir), "utf8");

let failures = 0;
function check(name, fn) {
  try { fn(); console.log("  ok  " + name); }
  catch (e) { failures++; console.log("  FAIL " + name + "\n       " + e.message.split("\n").join("\n       ")); }
}

// Text that is the same in both languages, or a proper name.
const SAME = new Set(["whatRust", "WhatsApp", "OK", "Português (Brasil)", "English", "Español", "العربية", "Bahasa Indonesia", "Türkçe", "⇄", "⋮", "⚙",
  "CmdOrCtrl+Shift+W", "CmdOrCtrl+Shift+B", "Cmd/Ctrl+Shift+W", "Cmd/Ctrl+Shift+B", "whatrust --toggle", "Esc", "SOCKS5", "HTTP", "127.0.0.1", "1080"]);

function visibleTexts(html) {
  html = html.replace(/<script[\s\S]*?<\/script>/g, "").replace(/<style[\s\S]*?<\/style>/g, "")
    .replace(/<!--[\s\S]*?-->/g, "").replace(/<code>[\s\S]*?<\/code>/g, "<code></code>");
  const out = [];
  for (const m of html.matchAll(/>([^<>]+)</g)) {
    const s = norm(m[1].replace(/&[a-z]+;/g, " "));
    if (s) out.push(s);
  }
  for (const m of html.matchAll(/\b(?:aria-label|title|placeholder)="([^"]+)"/g)) out.push(norm(m[1]));
  return out;
}

check("English is the identity for Portuguese and translates known keys", () => {
  assert.equal(t("Salvar"), "Salvar"); // default language is pt-BR
  assert.equal(t("Abrir {0}", ["Ana"]), "Abrir Ana");
});

check("app name replaces whatRust in visible text and keeps technical ids", () => {
  try {
    I18n.setAppName("  WhatsApp  ");
    assert.equal(I18n.appName(), "WhatsApp");
    assert.equal(t("Configurações do whatRust"), "Configurações do WhatsApp");
    assert.equal(t("whatrust --toggle"), "whatrust --toggle");
    I18n.setLang("en");
    assert.equal(t("whatRust — Configurações"), "WhatsApp — Settings");
    assert.equal(t("whatRust settings"), "WhatsApp settings");
    I18n.setAppName("   ");
    assert.equal(I18n.appName(), "whatRust");
    I18n.setAppName("whatRust Pro");
    assert.equal(t("whatRust settings"), "whatRust Pro settings");
    assert.equal(t("whatRust Pro settings"), "whatRust Pro settings");
    I18n.setAppName("XwhatRustY");
    assert.equal(t("whatRust settings"), "XwhatRustY settings");
    assert.equal(t("XwhatRustY settings"), "XwhatRustY settings");
  } finally {
    I18n.setLang("pt-BR");
    I18n.setAppName("whatRust");
  }
});

check("placeholders match between Portuguese and English", () => {
  for (const [pt, en] of Object.entries(EN)) {
    for (let i = 0; i < 4; i++) {
      assert.equal(pt.includes(`{${i}}`), en.includes(`{${i}}`), `placeholder {${i}} in "${pt}"`);
    }
  }
});

check("every static string in the HTML pages has an English entry", () => {
  const missing = [];
  for (const f of ["index.html", "lock.html", "shell.html"]) {
    for (const s of visibleTexts(read(f))) {
      if (!(s in EN) && !SAME.has(s)) missing.push(`${f}: ${s}`);
    }
  }
  assert.deepEqual(missing, []);
});

check("every t(\"…\") literal in the scripts has an English entry", () => {
  const missing = [];
  for (const f of ["main.js", "panel.js", "lock.js", "shell.js", "dialog.js", "hotkey.js", "updates.js"]) {
    for (const m of read(f).matchAll(/\bt\(\s*(["'])((?:\\.|(?!\1).)*)\1/g)) {
      const s = norm(m[2].replace(/\\(.)/g, "$1"));
      if (!(s in EN)) missing.push(`${f}: ${s}`);
    }
  }
  assert.deepEqual(missing, []);
});

check("strings assigned to the page by the scripts have an English entry", () => {
  // textContent = "…" / Dlg.*("…", {title: "…", okLabel: "…"}) literals.
  const missing = [];
  const re = /(?:textContent\s*=\s*|title\s*:\s*|okLabel\s*:\s*|requiredMessage\s*:\s*|Dlg\.(?:alert|confirm|prompt)\(\s*)(["'])((?:\\.|(?!\1).)*[A-Za-zÀ-ú](?:\\.|(?!\1).)*)\1/g;
  for (const f of ["main.js", "lock.js", "panel.js", "updates.js"]) {
    for (const m of read(f).matchAll(re)) {
      const s = norm(m[2].replace(/\\(.)/g, "$1"));
      if (!/[À-ú]|\s/.test(s) && !(s in EN)) {
        // single-word ASCII strings (ids, "Mac") are not UI text unless in EN already
        continue;
      }
      if (!(s in EN) && !SAME.has(s)) missing.push(`${f}: ${s}`);
    }
  }
  assert.deepEqual(missing, []);
});

check("every language option is offered", () => {
  const html = read("index.html");
  assert.match(html, /<option value="pt-BR">/);
  assert.match(html, /<option value="en">/);
  assert.match(html, /<option value="es">/);
  assert.match(html, /<option value="ar">/);
  assert.match(html, /<option value="id">/);
  assert.match(html, /<option value="tr">/);
});

// English is mandatory; the other languages may lag behind (a missing key falls
// back to English) but must not carry stale keys or broken placeholders.
for (const [name, table] of [["Spanish", I18n.ES], ["Arabic", I18n.AR], ["Indonesian", I18n.ID], ["Turkish", I18n.TR]]) {
  check(`${name} has no stale keys and keeps the placeholders`, () => {
    const extra = Object.keys(table).filter((k) => !(k in EN));
    assert.deepEqual(extra, [], `${name} entry with no English one`);
    for (const [pt, text] of Object.entries(table)) {
      for (let i = 0; i < 4; i++) {
        assert.equal(pt.includes(`{${i}}`), text.includes(`{${i}}`), `placeholder {${i}} in "${pt}"`);
      }
    }
  });
}

check("Arabic, Indonesian and Turkish are present, translate and fall back to English", () => {
  const { AR, ID, TR } = I18n;
  assert.ok(Object.keys(AR).length > 200 && Object.keys(ID).length > 200);
  assert.equal(Object.keys(TR).length, Object.keys(EN).length);
  assert.equal(AR["Cancelar"], "إلغاء");
  assert.equal(ID["Cancelar"], "Batal");
  assert.equal(TR["Cancelar"], "İptal");
  assert.equal(AR["Configurações"], "الإعدادات");
  assert.equal(TR["Configurações"], "Ayarlar");
});

check("only Arabic is right to left", () => {
  const html = read("i18n.js");
  assert.match(html, /function dir\(c\) \{ return c === "ar" \? "rtl" : "ltr"; \}/);
  assert.match(html, /document\.documentElement\.dir = dir\(lang\)/);
  assert.equal(I18n.dir(), "ltr");
});

check("the stylesheets use logical properties for left/right", () => {
  for (const f of ["style.css", "dialog.css"]) {
    const css = read(f);
    assert.doesNotMatch(css, /text-align:\s*(left|right)/, f);
    assert.doesNotMatch(css, /\b(margin|padding|border)-(left|right)\b/, f);
  }
});

if (failures) { console.log(`\n${failures} i18n test(s) failed`); process.exit(1); }
console.log("\nall i18n tests passed");
