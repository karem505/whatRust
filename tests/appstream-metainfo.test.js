"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

const metaPath = "flatpak/io.github.karem505.whatRust.metainfo.xml";
const meta = read(metaPath);
const config = JSON.parse(read("src-tauri/tauri.conf.json"));

test("AppStream component id and launchable desktop entries", () => {
  assert.match(meta, /<component type="desktop-application">/);
  assert.match(meta, /<id>io\.github\.karem505\.whatRust<\/id>/);
  for (const desktop of [
    "io.github.karem505.whatRust.desktop",
    "whatRust.desktop",
    "whatrust.desktop",
  ]) {
    const escaped = desktop.replace(/\./g, "\\.");
    assert.match(
      meta,
      new RegExp(`<launchable type="desktop-id">${escaped}</launchable>`),
    );
  }
});

test("AppStream metadata carries the software-center fields", () => {
  assert.match(meta, /<developer id="io\.github\.karem505">/);
  assert.match(meta, /<screenshots>[\s\S]*<screenshot type="default">/);
  assert.match(
    meta,
    /<image type="source" width="\d+" height="\d+">https:\/\//,
  );
  assert.match(
    meta,
    /<releases>[\s\S]*<release type="stable" version="[0-9.]+" date="\d{4}-\d{2}-\d{2}">/,
  );
  assert.match(meta, /<content_rating type="oars-1\.1"\/>/);
});

test("latest AppStream release matches the crate and Tauri versions", () => {
  const cargo = read("src-tauri/Cargo.toml");
  const version = cargo.match(/^version = "([^"]+)"/m)[1];
  assert.equal(config.version, version);

  const releases = [
    ...meta.matchAll(
      /<release type="stable" version="([^"]+)" date="([^"]+)">/g,
    ),
  ];
  assert.ok(releases.length > 0, "metainfo has no <releases> entries");
  assert.equal(releases[0][1], version);
});

test("deb, rpm and AppImage bundles install the AppStream metadata", () => {
  const target =
    "/usr/share/metainfo/io.github.karem505.whatRust.metainfo.xml";
  for (const kind of ["deb", "rpm", "appimage"]) {
    assert.equal(
      config.bundle.linux[kind].files[target],
      "../flatpak/io.github.karem505.whatRust.metainfo.xml",
      `${kind} bundle does not install the AppStream metadata`,
    );
  }
});

test("Flatpak manifest installs the same AppStream metadata", () => {
  const manifest = read("io.github.karem505.whatRust.yml");
  assert.match(
    manifest,
    /install -Dm644 io\.github\.karem505\.whatRust\.metainfo\.xml \/app\/share\/metainfo\/io\.github\.karem505\.whatRust\.metainfo\.xml/,
  );
});
