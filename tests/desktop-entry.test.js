"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

const sources = [
  "src-tauri/linux/whatrust.desktop",
  "flatpak/io.github.karem505.whatRust.desktop",
];

for (const source of sources) {
  test(`${source} registers the whatsapp scheme handler`, () => {
    assert.match(read(source), /^MimeType=x-scheme-handler\/whatsapp;$/m);
  });

  test(`${source} uses the app ID as the window class`, () => {
    assert.match(read(source), /^StartupWMClass=io\.github\.karem505\.whatRust$/m);
  });
}

test("install.sh writes the same desktop metadata for AppImage installs", () => {
  const script = read("install.sh");
  assert.match(script, /^MimeType=x-scheme-handler\/whatsapp;$/m);
  assert.match(script, /^StartupWMClass=io\.github\.karem505\.whatRust$/m);
});

test("deb, rpm and AppImage all use the shared desktop template", () => {
  const config = JSON.parse(read("src-tauri/tauri.conf.json"));
  const linux = config.bundle.linux;
  assert.equal(linux.deb.desktopTemplate, "linux/whatrust.desktop");
  assert.equal(linux.rpm.desktopTemplate, "linux/whatrust.desktop");
});
