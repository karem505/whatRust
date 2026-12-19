// Offline bundling and strict CSP audit for the local settings-ui (issue #226,
// item 22). Run: node settings-ui/offline-assets.test.mjs
// Exits nonzero on failure. Zero dependencies, same standalone pattern as the
// other settings-ui tests.
//
// The local window is embedded in the Tauri binary and must render identically
// on air-gapped networks and behind strict corporate firewalls: no <link>,
// <script>, <img>, @import, url() or @font-face may point at an external URL,
// and every local asset it references must actually be present in settings-ui/.

import { readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const configFile = join(root, "src-tauri", "tauri.conf.json");

let failures = 0;
function check(name, fn) {
  try {
    fn();
    console.log("  ok  " + name);
  } catch (e) {
    failures++;
    console.log("  FAIL " + name + "\n       " + e.message.split("\n").join("\n       "));
  }
}

function walk(dir, out = []) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) walk(path, out);
    else out.push(path);
  }
  return out;
}

function stripComments(source) {
  return source
    .replace(/<!--[\s\S]*?-->/g, (m) => " ".repeat(m.length))
    .replace(/\/\*[\s\S]*?\*\//g, (m) => " ".repeat(m.length));
}

function checkAssetRef(file, raw, errors) {
  const value = String(raw).trim();
  if (!value || value.startsWith("#") || value.startsWith("data:")) return;
  if (/^(?:https?:)?\/\//i.test(value) || /:\/\//.test(value)) {
    errors.push(`${relative(root, file)}: external asset reference ${JSON.stringify(value)}`);
    return;
  }
  const scheme = value.match(/^([a-z][a-z0-9+.-]*):/i);
  if (scheme) {
    errors.push(`${relative(root, file)}: non-bundled URI scheme ${JSON.stringify(value)}`);
    return;
  }
  const clean = value.split(/[?#]/)[0];
  const target = resolve(dirname(file), clean);
  if (!existsSync(target) || !statSync(target).isFile()) {
    errors.push(`${relative(root, file)}: missing local asset ${JSON.stringify(clean)}`);
  }
}

function auditCss(file, source, errors) {
  const css = stripComments(source);
  const importPattern = /@import\s+(?:url\(\s*)?(?:"([^"]*)"|'([^']*)'|([^\s;)]+))/gi;
  for (const match of css.matchAll(importPattern)) {
    checkAssetRef(file, match[1] ?? match[2] ?? match[3] ?? "", errors);
  }
  const urlPattern = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))\s*\)/gi;
  for (const match of css.matchAll(urlPattern)) {
    checkAssetRef(file, match[1] ?? match[2] ?? match[3] ?? "", errors);
  }
}

function auditHtml(file, source, errors) {
  const html = stripComments(source);
  for (const match of html.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi)) {
    auditCss(file, match[1], errors);
  }
  const resourceAttrs = {
    link: ["href"],
    script: ["src"],
    img: ["src", "srcset"],
    source: ["src", "srcset"],
    video: ["src", "poster"],
    audio: ["src"],
    iframe: ["src"],
    embed: ["src"],
    object: ["data"],
    track: ["src"],
    input: ["src"],
  };
  const tagPattern = /<([a-z][\w-]*)\b([^>]*)>/gi;
  for (const match of html.matchAll(tagPattern)) {
    const tag = match[1].toLowerCase();
    const attrs = resourceAttrs[tag];
    if (!attrs) continue;
    const attrPattern = /([\w:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/g;
    for (const attr of match[2].matchAll(attrPattern)) {
      const name = attr[1].toLowerCase();
      const value = attr[2] ?? attr[3] ?? attr[4] ?? "";
      if (!attrs.includes(name)) continue;
      if (name === "srcset") {
        for (const candidate of value.split(",")) {
          const url = candidate.trim().split(/\s+/)[0];
          if (url) checkAssetRef(file, url, errors);
        }
      } else {
        checkAssetRef(file, value, errors);
      }
    }
  }
}

const uiFiles = walk(here);
const htmlFiles = uiFiles.filter((f) => f.endsWith(".html"));
const cssFiles = uiFiles.filter((f) => f.endsWith(".css"));

check("settings-ui has HTML and CSS pages to audit", () => {
  assert.ok(htmlFiles.length >= 3, "expected index/lock/shell HTML pages");
  assert.ok(cssFiles.length >= 3, "expected local stylesheets");
});

check("no settings-ui HTML/CSS references an external asset", () => {
  const errors = [];
  for (const file of htmlFiles) auditHtml(file, readFileSync(file, "utf8"), errors);
  for (const file of cssFiles) auditCss(file, readFileSync(file, "utf8"), errors);
  assert.deepEqual(errors, []);
});

check("every local icon/stylesheet/font reference is bundled", () => {
  const missing = [];
  for (const file of htmlFiles) {
    const html = stripComments(readFileSync(file, "utf8"));
    for (const match of html.matchAll(/<link\b[^>]*>/gi)) {
      if (/\bhref\s*=\s*["'](?:https?:)?\/\//i.test(match[0])) {
        missing.push(`${relative(root, file)}: external <link>`);
      }
    }
    for (const match of html.matchAll(/@import\s+(?:url\()?\s*["']?(?:https?:)?\/\//gi)) {
      missing.push(`${relative(root, file)}: external @import`);
    }
  }
  for (const file of cssFiles) {
    const css = stripComments(readFileSync(file, "utf8"));
    if (/@import\s+(?:url\()?\s*["']?(?:https?:)?\/\//i.test(css)) {
      missing.push(`${relative(root, file)}: external @import`);
    }
  }
  assert.deepEqual(missing, []);
});

check("the Tauri CSP is strict and allows only local IPC", () => {
  const config = JSON.parse(readFileSync(configFile, "utf8"));
  const csp = config?.app?.security?.csp;
  assert.equal(typeof csp, "string", "app.security.csp must be set");
  const directives = new Map();
  for (const part of csp.split(";")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const [name, ...sources] = trimmed.split(/\s+/);
    directives.set(name.toLowerCase(), sources);
  }
  assert.ok(directives.has("default-src"), "default-src is required");
  assert.deepEqual(directives.get("default-src"), ["'self'"]);
  assert.deepEqual(directives.get("connect-src"), ["ipc:", "http://ipc.localhost"]);
  const img = directives.get("img-src") || [];
  for (const source of img) {
    assert.ok(source === "'self'" || source === "data:", `unexpected img-src source ${source}`);
  }
  for (const [name, sources] of directives) {
    assert.ok(!sources.includes("*"), `${name} must not use a wildcard`);
    assert.ok(!sources.some((s) => /unsafe-(?:inline|eval)/.test(s)), `${name} must stay strict`);
    for (const source of sources) {
      if (source === "http://ipc.localhost" && name === "connect-src") continue;
      assert.ok(!/^https?:/i.test(source), `${name} must not allow remote source ${source}`);
    }
  }
});

if (failures) {
  console.log(`\n${failures} offline asset audit test(s) failed`);
  process.exit(1);
}
console.log("\nall offline asset audit tests passed");
