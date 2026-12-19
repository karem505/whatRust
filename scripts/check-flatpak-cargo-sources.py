#!/usr/bin/env python3
"""Verify flatpak/cargo-sources.json matches src-tauri/Cargo.lock.

The Flatpak build runs with CARGO_NET_OFFLINE=true and materializes its
vendored dependency tree from flatpak/cargo-sources.json. When Cargo.lock
gains a crate or bumps a version without regenerating that file, the offline
build fails only after flatpak-builder has spent a long time in the sandbox.
Comparing the two files here surfaces the drift in a few seconds.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCK_PATH = ROOT / "src-tauri" / "Cargo.lock"
SOURCES_PATH = ROOT / "flatpak" / "cargo-sources.json"

CRATE_URL_RE = re.compile(
    r"^https://static\.crates\.io/crates/(?P<name>[^/]+)/(?P<file>[^/]+)\.crate$"
)
REGENERATE = (
    "Regenerate it with the pinned flatpak-cargo-generator (see "
    "flatpak/README.md) and commit the result."
)


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    raise SystemExit(1)


def parse_lock(path: Path) -> dict[tuple[str, str], str]:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"cannot read {path.relative_to(ROOT)}: {exc}")

    packages: dict[tuple[str, str], str] = {}
    # Cargo.lock is a sequence of [[package]] tables. Splitting on the table
    # header avoids needing a TOML parser (the CI image may not ship one).
    for block in re.split(r"(?m)^\[\[package\]\]\s*$", text)[1:]:
        name = re.search(r'(?m)^name = "([^"]+)"$', block)
        version = re.search(r'(?m)^version = "([^"]+)"$', block)
        source = re.search(r'(?m)^source = "([^"]+)"$', block)
        checksum = re.search(r'(?m)^checksum = "([^"]+)"$', block)
        if not (name and version and source):
            continue
        if not source.group(1).startswith("registry+"):
            continue
        if not checksum:
            fail(f"{name.group(1)} {version.group(1)} has no checksum in Cargo.lock")
        packages[(name.group(1), version.group(1))] = checksum.group(1)
    return packages


def parse_sources(
    path: Path,
) -> tuple[dict[tuple[str, str], tuple[str, str]], dict[str, str], bool]:
    try:
        entries = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        fail(f"cannot read {path.relative_to(ROOT)}: {exc}")
    if not isinstance(entries, list):
        fail(f"{path.relative_to(ROOT)} is not a JSON array")

    archives: dict[tuple[str, str], tuple[str, str]] = {}
    inline: dict[str, str] = {}
    vendored_config = False

    for entry in entries:
        if not isinstance(entry, dict):
            continue
        dest = entry.get("dest", "")
        if entry.get("type") == "archive":
            url = entry.get("url", "")
            match = CRATE_URL_RE.match(url)
            if not match:
                fail(f"unsupported archive source in {path.name}: {url}")
            name = match.group("name")
            filename = match.group("file")
            prefix = name + "-"
            if not filename.startswith(prefix):
                fail(f"archive filename does not match crate name: {url}")
            version = filename[len(prefix) :]
            sha256 = entry.get("sha256")
            if not sha256:
                fail(f"archive for {name} {version} has no sha256")
            key = (name, version)
            if key in archives:
                fail(f"duplicate archive for {name} {version}")
            archives[key] = (sha256, dest)
        elif (
            entry.get("type") == "inline"
            and entry.get("dest-filename") == ".cargo-checksum.json"
        ):
            try:
                contents = json.loads(entry.get("contents", ""))
            except json.JSONDecodeError:
                fail(f"invalid .cargo-checksum.json for {dest}")
            inline[dest] = contents.get("package", "")
        elif (
            entry.get("type") == "inline"
            and entry.get("dest") == "cargo"
            and entry.get("dest-filename") == "config"
        ):
            vendored_config = 'directory = "cargo/vendor"' in entry.get("contents", "")

    return archives, inline, vendored_config


def main() -> None:
    lock_packages = parse_lock(LOCK_PATH)
    archives, inline, vendored_config = parse_sources(SOURCES_PATH)

    missing = sorted(set(lock_packages) - set(archives))
    stale = sorted(set(archives) - set(lock_packages))
    mismatched = sorted(
        key
        for key in set(lock_packages) & set(archives)
        if lock_packages[key] != archives[key][0]
    )

    if missing:
        print("error: Cargo.lock crates missing from cargo-sources.json:", file=sys.stderr)
        for name, version in missing:
            print(f"  {name} {version}", file=sys.stderr)
    if stale:
        print("error: cargo-sources.json crates no longer in Cargo.lock:", file=sys.stderr)
        for name, version in stale:
            print(f"  {name} {version}", file=sys.stderr)
    if mismatched:
        print("error: crate checksums differ between Cargo.lock and sources:", file=sys.stderr)
        for name, version in mismatched:
            print(
                f"  {name} {version}: lock {lock_packages[(name, version)]} "
                f"!= sources {archives[(name, version)][0]}",
                file=sys.stderr,
            )

    missing_inline = sorted(
        f"{name} {version}"
        for (name, version), (sha256, dest) in archives.items()
        if inline.get(dest) != sha256
    )
    if missing_inline:
        print(
            "error: vendored crates without a matching .cargo-checksum.json:",
            file=sys.stderr,
        )
        for item in missing_inline:
            print(f"  {item}", file=sys.stderr)
    if not vendored_config:
        print(
            "error: cargo-sources.json does not configure cargo/vendor as a "
            "vendored source",
            file=sys.stderr,
        )

    if missing or stale or mismatched or missing_inline or not vendored_config:
        print(f"\n{REGENERATE}", file=sys.stderr)
        raise SystemExit(1)

    print(
        f"Flatpak cargo sources: {len(archives)} registry crates match "
        f"src-tauri/Cargo.lock"
    )


if __name__ == "__main__":
    main()
