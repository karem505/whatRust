#!/usr/bin/env python3
"""Check a release binary against the doctor size budget (issue #227, item 15).

The budget constant lives in src-tauri/src/doctor.rs
(`const BINARY_BUDGET_BYTES: u64 = N;`). Reading it from there keeps the
CI gate and the `--doctor` report in sync.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCTOR_RS = ROOT / "src-tauri" / "src" / "doctor.rs"


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    raise SystemExit(1)


def main() -> None:
    if len(sys.argv) != 2:
        fail(f"usage: {sys.argv[0]} <binary>")
    binary = Path(sys.argv[1])
    try:
        text = DOCTOR_RS.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"cannot read {DOCTOR_RS.relative_to(ROOT)}: {exc}")

    match = re.search(r"const BINARY_BUDGET_BYTES:\s*u64\s*=\s*(.+?);", text)
    if not match:
        fail(f"cannot find BINARY_BUDGET_BYTES in {DOCTOR_RS.relative_to(ROOT)}")
    budget = 1
    for number in re.findall(r"\d+", match.group(1)):
        budget *= int(number)

    if not binary.is_file():
        fail(f"binary not found: {binary}")
    size = binary.stat().st_size
    mib = size / (1024.0 * 1024.0)
    budget_mib = budget / (1024.0 * 1024.0)
    print(f"release binary: {mib:.1} MiB (budget {budget_mib:.0f} MiB)")
    if size > budget:
        fail(f"{binary}: {size} bytes exceeds the {budget} byte budget")


if __name__ == "__main__":
    main()
