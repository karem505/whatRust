#!/usr/bin/env python3
"""Verify the [profile.release] strip/LTO settings (issue #227, item 15).

The release binary must keep `strip = true` and `lto = "thin"`; a lost
setting (e.g. a profile merge or a dependency bump that rewrites the
manifest) silently inflates the release binary and changes download
sizes. The check reads src-tauri/Cargo.toml directly (no TOML parser,
so it runs on the CI images' Python 3.10).
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO_TOML = ROOT / "src-tauri" / "Cargo.toml"


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    raise SystemExit(1)


def main() -> None:
    try:
        text = CARGO_TOML.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"cannot read {CARGO_TOML.relative_to(ROOT)}: {exc}")

    # Locate the [profile.release] table without a TOML parser.
    in_release = False
    saw_release = False
    settings: dict[str, str] = {}
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_release = stripped == "[profile.release]"
            if in_release:
                saw_release = True
            continue
        if not in_release or not stripped or stripped.startswith("#"):
            continue
        match = re.match(r"^([a-z-]+)\s*=\s*(.+)$", stripped)
        if match:
            settings[match.group(1)] = match.group(2).strip().strip('"')

    if not saw_release:
        fail(f"{CARGO_TOML.relative_to(ROOT)} has no [profile.release] table")

    if settings.get("strip") != "true":
        fail("src-tauri/Cargo.toml [profile.release] must set strip = true")
    if settings.get("lto") != "thin":
        fail('src-tauri/Cargo.toml [profile.release] must set lto = "thin"')


if __name__ == "__main__":
    main()
