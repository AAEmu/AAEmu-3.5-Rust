#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.6 (houses / vehicles / mates / transfers).

Scans public method declarations of `AAC3500/AAEmu.Game` housing, mate, slave, shipyard and
transfer models and checks that every one is directly present in `aaemu-game/src` or documented
in [`MERGED`].

Usage:
    python Scripts/housing_parity_audit.py [--check]
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CS_ROOT = ROOT.parent / "AAC3500/AAEmu.Game"
RUST_ROOT = ROOT / "rust/crates/aaemu-game/src"
CS_DIRS = [
    CS_ROOT / "Models/Game/Housing",
    CS_ROOT / "Models/Game/Mate",
    CS_ROOT / "Models/Game/Slaves",
    CS_ROOT / "Models/Game/Shipyard",
    CS_ROOT / "Models/Game/Transfers",
]
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

MERGED: dict[str, str] = {
    "RestoreHp": "systems/housing/health.rs::restore_hp (documented loader deviation)",
}


def snake(name: str) -> str:
    s1 = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s1).lower()


def audit() -> dict:
    rust_text = "\n".join(
        p.read_text(encoding="utf-8", errors="ignore") for p in RUST_ROOT.rglob("*.rs")
    ).lower()
    files = [f for d in CS_DIRS if d.exists() for f in sorted(d.rglob("*.cs"))]
    methods: set[str] = set()
    for f in files:
        text = f.read_text(encoding="utf-8-sig", errors="ignore")
        stem = f.stem.split(".")[0]
        for name in METHOD_RE.findall(text):
            if name == stem or name.endswith("Attribute"):
                continue
            methods.add(name)
    direct = sorted(m for m in methods if m.lower() in rust_text or snake(m) in rust_text)
    merged = sorted(m for m in methods if m not in direct and m in MERGED)
    unclassified = sorted(m for m in methods if m not in direct and m not in MERGED)
    return {"files": len(files), "methods": len(methods), "direct": direct, "merged": merged, "unclassified": unclassified}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="fail if unclassified methods exist")
    args = ap.parse_args(argv)
    if not CS_ROOT.exists() or not RUST_ROOT.exists():
        print("housing_parity_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    r = audit()
    print(
        f"C# housing/mate/slave files: {r['files']}; public methods: {r['methods']}; "
        f"direct Rust match: {len(r['direct'])}; documented merged: {len(r['merged'])}; "
        f"unclassified: {len(r['unclassified'])}"
    )
    if r["unclassified"]:
        print("unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
        return 1 if args.check else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
