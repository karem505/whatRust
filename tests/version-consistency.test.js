"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

test("Cargo.toml [package] version and tauri.conf.json version match", () => {
  const cargo = read("src-tauri/Cargo.toml");
  const version = cargo.match(/^version = "([^"]+)"/m)[1];
  assert.equal(JSON.parse(read("src-tauri/tauri.conf.json")).version, version);
});

test("AppStream releases are semantic versions and include the current version", () => {
  const meta = read("flatpak/io.github.karem505.whatRust.metainfo.xml");
  const releases = [
    ...meta.matchAll(/<release\b[^>]*\bversion="([^"]+)"/g),
  ].map((match) => match[1]);
  assert.ok(releases.length > 0, "metainfo has no <release version=...> entries");
  for (const version of releases) {
    assert.match(version, SEMVER, `AppStream release version is not semver: ${version}`);
  }
  const cargo = read("src-tauri/Cargo.toml").match(/^version = "([^"]+)"/m)[1];
  assert.ok(
    releases.includes(cargo),
    `AppStream releases do not include the current version ${cargo}`,
  );
});

test("the version consistency script is wired into CI", () => {
  for (const workflow of [
    ".github/workflows/check.yml",
    ".github/workflows/release.yml",
    ".github/workflows/flatpak.yml",
  ]) {
    assert.match(
      read(workflow),
      /check-version-consistency\.py/,
      `${workflow} does not run the version consistency script`,
    );
  }
  assert.ok(
    fs.statSync(path.join(root, "scripts", "check-version-consistency.py")).isFile(),
  );
});
