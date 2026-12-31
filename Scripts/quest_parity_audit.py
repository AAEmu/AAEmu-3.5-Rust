#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.5 (quests).

Scans public method declarations of `AAC3500/AAEmu.Game/Models/Game/Quests` and checks that
every one is either directly present in `aaemu-game/src` (exact or snake_case spelling) or
documented in [`MERGED`] as implemented under a Rust idiom.

Usage:
    python Scripts/quest_parity_audit.py [--check]
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CS_ROOT = ROOT.parent / "AAC3500/AAEmu.Game/Models/Game/Quests"
RUST_ROOT = ROOT / "rust/crates/aaemu-game/src"
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

MERGED: dict[str, str] = {
    "FinalizeComponent": "systems/quests/engine/components.rs (component exit)",
    "InitializeComponent": "systems/quests/engine/components.rs (component enter)",
    "OnAbilityLevelUp": "systems/skills/progress.rs (ABILITY_LEVEL char record)",
    "OnEffectFire": "systems/quests/acts.rs + systems/quests/events.rs (effect fire dispatch)",
    "OnItemGroupGather": "systems/economy/inventory/character.rs + systems/quests/events.rs (item gain)",
    "OnItemGroupUse": "systems/quests/events.rs (item use event)",
    "OnTalkNpcGroupMade": "systems/quests/events.rs (QuestEvent::TalkNpcGroupMade)",
    "SkipUpdatePackets": "systems/quests/engine/mod.rs + character_quests.rs (update gate)",
    "SlotForProgressComponent": "systems/quests/objective_slots.rs::slot_for_progress_component",
    "TryProcessNpcKill": "systems/quests/acts.rs (ObjAggro kill matching)",
}


def snake(name: str) -> str:
    s1 = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s1).lower()


def audit() -> dict:
    rust_text = "\n".join(
        p.read_text(encoding="utf-8", errors="ignore") for p in RUST_ROOT.rglob("*.rs")
    ).lower()
    files = sorted(CS_ROOT.rglob("*.cs")) if CS_ROOT.exists() else []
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
        print("quest_parity_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    r = audit()
    print(
        f"C# quest files: {r['files']}; public methods: {r['methods']}; "
        f"direct Rust match: {len(r['direct'])}; documented merged: {len(r['merged'])}; "
        f"unclassified: {len(r['unclassified'])}"
    )
    if r["unclassified"]:
        print("unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
        return 1 if args.check else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
