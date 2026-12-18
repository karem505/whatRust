"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

test("Windows PE VERSIONINFO has complete product metadata", () => {
  const config = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.equal(config.bundle.publisher, "karem505");
  assert.match(config.bundle.copyright, /karem505/);
  assert.equal(config.bundle.category, "SocialNetworking");
  assert.ok(config.bundle.shortDescription, "shortDescription is set");
  assert.ok(config.bundle.longDescription, "longDescription is set");
  assert.equal(config.bundle.homepage, "https://github.com/karem505/whatRust");
  assert.equal(config.bundle.license, "MIT");

  const cargo = read("src-tauri/Cargo.toml");
  assert.match(cargo, /^\[package\.metadata\.tauri-winres\]$/m);
  for (const key of [
    "OriginalFilename",
    "InternalName",
    "Comments",
    "LegalTrademarks",
  ]) {
    assert.match(
      cargo,
      new RegExp(`^${key} = ".+"$`, "m"),
      `${key} must be embedded in VERSIONINFO`,
    );
  }
});

test("NSIS installer embeds version information", () => {
  const nsi = read("src-tauri/windows/installer.nsi");
  assert.match(nsi, /^VIProductVersion "\$\{VERSIONWITHBUILD\}"$/m);
  for (const key of [
    "ProductName",
    "FileDescription",
    "LegalCopyright",
    "FileVersion",
    "ProductVersion",
  ]) {
    assert.match(nsi, new RegExp(`^VIAddVersionKey "${key}"`, "m"));
  }
});

test("MSI upgrade code is pinned across releases", () => {
  const config = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.match(
    config.bundle.windows.wix.upgradeCode,
    /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/,
  );
});

test("release CI signs Windows binaries with Authenticode when configured", () => {
  const workflow = read(".github/workflows/release.yml");
  for (const secret of [
    "AZURE_TENANT_ID",
    "AZURE_CLIENT_ID",
    "AZURE_CLIENT_SECRET",
    "AZURE_CODE_SIGNING_ENDPOINT",
    "AZURE_CODE_SIGNING_ACCOUNT",
    "AZURE_CODE_SIGNING_PROFILE",
  ]) {
    assert.match(workflow, new RegExp(`secrets\\.${secret}`));
  }
  assert.match(workflow, /cargo install trusted-signing-cli/);
  assert.match(workflow, /"signCommand"/);
  assert.match(workflow, /"digestAlgorithm": "sha256"/);
  assert.match(workflow, /"timestampUrl":/);
  assert.match(workflow, /Get-AuthenticodeSignature/);
  assert.match(workflow, /TAURI_SIGN_ARGS/);
});

test("updater locks Windows updates to the installed installer flavor", () => {
  const updater = read("src-tauri/src/updater.rs");
  assert.match(updater, /enum Flavor/);
  assert.match(updater, /fn windows_flavor\b/);
  assert.match(updater, /fn windows_flavor_of_path\b/);
  assert.match(updater, /windows_updates_are_locked_to_the_installed_package_flavor/);
  assert.match(updater, /a_windows_installer_cannot_be_applied_as_the_other_flavor/);
});
