#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.8–M5.10.

Scans public method declarations of `AAC3500/AAEmu.Game` in the instance/arena,
achievement/ranking/schedule and GM/WebApi surfaces and checks that every one is either
directly present in `aaemu-game/src` or documented in [`MERGED`].

Usage:
    python Scripts/milestones_5_8_10_audit.py --area all --check
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CS_ROOT = ROOT.parent / "AAC3500/AAEmu.Game"
RUST_ROOT = ROOT / "rust/crates/aaemu-game/src"

AREAS: dict[str, list[Path]] = {
    "m5.8": [
        CS_ROOT / "Models/Game/Indun",
        CS_ROOT / "Models/Game/InstantGame",
        CS_ROOT / "Models/Game/TowerDefs",
        CS_ROOT / "Models/Game/Gimmicks",
    ],
    "m5.9": [
        CS_ROOT / "Models/Game/Achievement",
        CS_ROOT / "Models/Game/Ranking",
        CS_ROOT / "Models/Game/Schedules",
        CS_ROOT / "Models/Game/Premium",
        CS_ROOT / "Models/Game/Features",
    ],
    "m5.10": [
        CS_ROOT / "Scripts/Commands",
        CS_ROOT / "Scripts/SubCommands",
        CS_ROOT / "Services/WebApi",
    ],
}
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

MERGED: dict[str, str] = {
    "GetDungeonWorldId": "systems/instances/dungeon.rs (dungeon world resolution)",
    "ClampMessage": "systems/services/schedule_events.rs (0x7f banner clamp)",
    "FindScope": "systems/social/ranking_manager.rs (rank scope lookup)",
    "GoesToMail": "systems/social/achievement.rs (reward bag/mail decision)",
    "ToDayOfWeek": "systems/social/ranking_manager.rs (rank definition weekday)",
    "GetDominionsApi": "systems/services/webapi/controllers/dominion.rs",
}


def snake(name: str) -> str:
    s1 = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s1).lower()


def audit(area: str) -> dict:
    rust_text = "\n".join(
        p.read_text(encoding="utf-8", errors="ignore") for p in RUST_ROOT.rglob("*.rs")
    ).lower()
    dirs = AREAS[area] if area != "all" else [d for ds in AREAS.values() for d in ds]
    files = [f for d in dirs if d.exists() for f in sorted(d.rglob("*.cs"))]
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
    ap.add_argument("--area", choices=[*AREAS, "all"], default="all")
    ap.add_argument("--check", action="store_true", help="fail if unclassified methods exist")
    args = ap.parse_args(argv)
    if not CS_ROOT.exists() or not RUST_ROOT.exists():
        print("milestones_5_8_10_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    areas = list(AREAS) if args.area == "all" else [args.area]
    total_unclassified = 0
    for area in areas:
        r = audit(area)
        total_unclassified += len(r["unclassified"])
        print(
            f"{area}: files={r['files']}; methods={r['methods']}; "
            f"direct={len(r['direct'])}; documented merged={len(r['merged'])}; "
            f"unclassified={len(r['unclassified'])}"
        )
        if r["unclassified"]:
            print("  unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
    return 1 if args.check and total_unclassified else 0


if __name__ == "__main__":
    raise SystemExit(main())
