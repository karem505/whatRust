#!/usr/bin/env python3
"""Verify the version strings in the manifests stay in sync.

Cargo.toml ([package] version), tauri.conf.json (version) and the
flatpak/io.github.karem505.whatRust.metainfo.xml releases must all carry
the same semantic version, otherwise a release tag, Tauri bundle version
and AppStream release metadata can drift apart. The Flatpak manifest has
no version of its own (the app version comes from the crate it builds).
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO_TOML = ROOT / "src-tauri" / "Cargo.toml"
TAURI_CONFIG = ROOT / "src-tauri" / "tauri.conf.json"
FLATPAK_MANIFEST = ROOT / "io.github.karem505.whatRust.yml"
META_XML = ROOT / "flatpak" / "io.github.karem505.whatRust.metainfo.xml"

SEMVER_RE = re.compile(
    r"^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)"
    r"(?:-(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*)?"
    r"(?:\+[0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*)?$"
)
RELEASE_VERSION_RE = re.compile(r'<release\b[^>]*\bversion="([^"]+)"')
TOP_LEVEL_VERSION_RE = re.compile(r'^version\s*=\s*"([^"]+)"')


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    raise SystemExit(1)


def read(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"cannot read {path.relative_to(ROOT)}: {exc}")


def cargo_version() -> str:
    text = read(CARGO_TOML)
    # Split on table headers to avoid needing a TOML parser (the CI image
    # may not ship one). Only the [package] version is the crate version.
    in_package = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_package = stripped == "[package]"
            continue
        if in_package:
            match = re.match(r'^version\s*=\s*"([^"]+)"$', stripped)
            if match:
                return match.group(1)
    fail(f"{CARGO_TOML.relative_to(ROOT)} has no [package] version")


def tauri_version() -> str:
    try:
        config = json.loads(read(TAURI_CONFIG))
    except json.JSONDecodeError as exc:
        fail(f"{TAURI_CONFIG.relative_to(ROOT)} is not valid JSON: {exc}")
    if not isinstance(config, dict) or not isinstance(config.get("version"), str):
        fail(f"{TAURI_CONFIG.relative_to(ROOT)} has no version string")
    return config["version"]


def metainfo_versions() -> list[str]:
    text = read(META_XML)
    return RELEASE_VERSION_RE.findall(text)


def flatpak_manifest_version() -> str | None:
    # The Flatpak manifest takes the app version from the crate it builds,
    # so a top-level version key must not disagree with it.
    for line in read(FLATPAK_MANIFEST).splitlines():
        if not line.startswith((" ", "\t")) and line.strip() and not line.lstrip().startswith("#"):
            match = TOP_LEVEL_VERSION_RE.match(line.strip())
            if match:
                return match.group(1)
    return None


def require_semver(version: str, source: str) -> None:
    if not SEMVER_RE.match(version):
        fail(f"{source} is not a semantic version: {version!r}")


def main() -> None:
    cargo = cargo_version()
    tauri = tauri_version()
    require_semver(cargo, f"{CARGO_TOML.relative_to(ROOT)} version")
    require_semver(tauri, f"{TAURI_CONFIG.relative_to(ROOT)} version")

    if cargo != tauri:
        fail(
            f"version mismatch: {CARGO_TOML.relative_to(ROOT)} says {cargo}, "
            f"{TAURI_CONFIG.relative_to(ROOT)} says {tauri}"
        )

    versions = metainfo_versions()
    if not versions:
        fail(f"{META_XML.relative_to(ROOT)} has no <release version=...> entries")
    for version in versions:
        require_semver(version, f"{META_XML.relative_to(ROOT)} release version")
    if cargo not in versions:
        fail(
            f"{META_XML.relative_to(ROOT)} releases do not include the current "
            f"version {cargo} (found: {', '.join(versions)})"
        )

    manifest_version = flatpak_manifest_version()
    if manifest_version is not None:
        require_semver(manifest_version, f"{FLATPAK_MANIFEST.relative_to(ROOT)} version")
        if manifest_version != cargo:
            fail(
                f"version mismatch: {FLATPAK_MANIFEST.relative_to(ROOT)} says "
                f"{manifest_version}, {cargo} in {CARGO_TOML.relative_to(ROOT)}"
            )

    print(f"version consistency OK: {cargo}")


if __name__ == "__main__":
    main()
