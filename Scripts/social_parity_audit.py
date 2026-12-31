#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.7 (social / family / expedition /
duel / crime / trial).

Scans public method declarations of the C# oracle in the duel, crime, expedition, team,
faction and character models plus the social managers and checks that every one is either
directly present in `aaemu-game/src` or documented in [`MERGED`].

Usage:
    python Scripts/social_parity_audit.py [--check]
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
    CS_ROOT / "Models/Game/Duels",
    CS_ROOT / "Models/Game/Crime",
    CS_ROOT / "Models/Game/Expeditions",
    CS_ROOT / "Models/Game/Team",
    CS_ROOT / "Models/Game/Faction",
    CS_ROOT / "Models/Game/Char",
]
MANAGER_KEYS = (
    "Family", "Expedition", "Duel", "Crime", "Trial", "Friend", "Blocked",
    "Team", "Faction", "Social", "Nation", "Jury",
)
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

# All entries below are implemented in Rust under a different name, idiom, or stat-index
# representation; each records the Rust module for auditability.
MERGED: dict[str, str] = {
    "AddFaction": "data/world_data.rs (system_factions map)",
    "AddRelation": "data/world_data.rs (faction_relations map)",
    "RemoveFaction": "data/world_data.rs (system_factions map)",
    "ApplyExpeditionBuff": "systems/social/expedition/mod.rs (expedition buffs)",
    "RemoveExpeditionBuffs": "systems/social/expedition/mod.rs (expedition buffs)",
    "CanRequest": "systems/social/duel.rs (DUEL_REQUEST_RANGE / challenge gates)",
    "CanStartQuest": "systems/quests/engine/character_quests.rs (start_refusal)",
    "GetQuestStartError": "systems/quests/engine/character_quests.rs (StartRefusal)",
    "CountCompletedQuestsInCategory": "systems/quests/engine/character_quests.rs (completed flags)",
    "ClampLostExp": "systems/skills/combat/pvp.rs (evaluate_death_exp / level floor)",
    "ClearCrimePoints": "systems/social/crime.rs (crime points reset)",
    "CreateExpeditionSolo": "systems/social/expedition/creation.rs",
    "GetNationForExpedition": "systems/social/expedition/mod.rs (nation selection)",
    "DuelDistanceСheck": "systems/social/duel.rs (DUEL_REQUEST_RANGE, Cyrillic С in C# name)",
    "SendPacketChallenged": "systems/social/duel.rs (SCDuelState/SCDuelEnded)",
    "SendPacketChallenger": "systems/social/duel.rs (SCDuelState/SCDuelEnded)",
    "FromMapPosition": "systems/social/team/mod.rs (CSSetPingPos / SCTeamPingPosPacket)",
    "WithUpdate": "systems/social/team/mod.rs (ping slot update)",
    "GetNextEligibleLooter": "systems/economy/looting.rs (looter eligibility)",
    "IncreaseMemberLimit": "systems/social/family.rs (family member limit)",
    "SaveAllFamilies": "systems/social/family.rs (family save queue)",
    "PushSubscriber": "world/session.rs (zone/time subscriptions)",
    "RefreshWireMirror": "systems/skills/ability_sets.rs (wire mirror refresh)",
    "SendSlotCount": "systems/skills/ability_sets.rs (SCAbilitySlotCount)",
    "SetPendingActivationSlot": "systems/skills/ability_sets.rs (ability_set_pending_slot)",
    "SaveOptionDirectly": "systems/services/ui_data.rs",
    "SendAllOptions": "world/session.rs (SCResponseUIData burst)",
    "SendOption": "systems/services/character_packets.rs (SCResponseUIDataPacket)",
    "SetHostileActivity": "systems/social/crime.rs (hostile activity timer)",
    "SetPirate": "systems/social/crime.rs (pirate faction conversion)",
    "StatAt": "systems/skills/bless_uthstin.rs (0..4 stat indices instead of UnitAttribute 22..26)",
}


def cs_files() -> list[Path]:
    files: list[Path] = []
    for d in CS_DIRS:
        if d.exists():
            files.extend(f for f in d.rglob("*.cs"))
    mgr = CS_ROOT / "Core/Managers"
    if mgr.exists():
        files.extend(
            f for f in mgr.glob("*.cs")
            if any(k in f.name for k in MANAGER_KEYS)
        )
    return sorted(files)


def snake(name: str) -> str:
    s1 = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s1).lower()


def audit() -> dict:
    rust_text = "\n".join(
        p.read_text(encoding="utf-8", errors="ignore") for p in RUST_ROOT.rglob("*.rs")
    ).lower()
    methods: set[str] = set()
    for f in cs_files():
        text = f.read_text(encoding="utf-8-sig", errors="ignore")
        stem = f.stem.split(".")[0]
        for name in METHOD_RE.findall(text):
            if name == stem or name.endswith("Attribute"):
                continue
            methods.add(name)
    direct = sorted(m for m in methods if m.lower() in rust_text or snake(m) in rust_text)
    merged = sorted(m for m in methods if m not in direct and m in MERGED)
    unclassified = sorted(m for m in methods if m not in direct and m not in MERGED)
    return {"files": len(cs_files()), "methods": len(methods), "direct": direct, "merged": merged, "unclassified": unclassified}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="fail if unclassified methods exist")
    args = ap.parse_args(argv)
    if not CS_ROOT.exists() or not RUST_ROOT.exists():
        print("social_parity_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    r = audit()
    print(
        f"C# social files: {r['files']}; public methods: {r['methods']}; "
        f"direct Rust match: {len(r['direct'])}; documented merged: {len(r['merged'])}; "
        f"unclassified: {len(r['unclassified'])}"
    )
    if r["unclassified"]:
        print("unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
        return 1 if args.check else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
