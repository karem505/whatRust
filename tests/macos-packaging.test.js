"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

test("entitlements grant microphone, camera and WKWebView JIT access", () => {
  const plist = read("src-tauri/Entitlements.plist");
  for (const key of [
    "com.apple.security.device.audio-input",
    "com.apple.security.device.camera",
    "com.apple.security.cs.allow-jit",
    "com.apple.security.cs.allow-unsigned-executable-memory",
  ]) {
    assert.match(
      plist,
      new RegExp(`<key>${key.replace(/\./g, "\\.")}</key>\\s*<true/>`),
      `${key} must be enabled`,
    );
  }
});

test("Tauri uses the entitlements file with the hardened runtime", () => {
  const config = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.equal(config.bundle.macOS.entitlements, "Entitlements.plist");
  assert.equal(config.bundle.macOS.hardenedRuntime, true);
  assert.ok(config.bundle.targets.includes("dmg"));
});

test("release CI builds a single universal macOS app", () => {
  const workflow = read(".github/workflows/release.yml");
  assert.match(workflow, /target: universal-apple-darwin/);
  assert.match(workflow, /args: --target universal-apple-darwin/);
  assert.match(workflow, /aarch64-apple-darwin,x86_64-apple-darwin/);
  const macEntries = workflow.match(/platform: macos-latest/g) || [];
  assert.equal(macEntries.length, 1, "only one macOS matrix entry is needed");
  assert.doesNotMatch(workflow, /target: x86_64-apple-darwin/);
});

test("release CI signs and notarizes when Apple credentials are set", () => {
  const workflow = read(".github/workflows/release.yml");
  for (const secret of [
    "APPLE_CERTIFICATE",
    "APPLE_CERTIFICATE_PASSWORD",
    "APPLE_SIGNING_IDENTITY",
    "APPLE_ID",
    "APPLE_PASSWORD",
    "APPLE_TEAM_ID",
  ]) {
    assert.match(workflow, new RegExp(`${secret}: \\$\\{\\{ secrets\\.${secret} \\}\\}`));
  }
  assert.match(workflow, /codesign --verify/);
  assert.match(workflow, /spctl --assess/);
  assert.match(workflow, /lipo -archs/);
});

test("release assets expect the universal DMG and app archive", () => {
  const workflow = read(".github/workflows/release.yml");
  assert.match(workflow, /'\*_universal\.dmg'/);
  assert.match(workflow, /'\*_universal\.app\.tar\.gz'/);
  assert.doesNotMatch(workflow, /'\*_aarch64\.dmg'/);
  assert.doesNotMatch(workflow, /'\*_x64\.dmg'/);
});

test("install.sh prefers the universal DMG", () => {
  const script = read("install.sh");
  assert.ok(script.includes("pick 'universal.*\\.dmg$'"));
});

test("README documents checksum verification for unsigned downloads", () => {
  const readme = read("README.md");
  assert.match(readme, /SHA256SUMS/);
  assert.match(readme, /shasum -a 256/);
});
