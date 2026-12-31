#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.3 (skills / combat / buffs / death).

Scans public method declarations of the C# oracle (`AAC3500/AAEmu.Game`) in the skills,
units and character combat surface, and checks that every one is either:

  * directly present in `aaemu-game/src` (the method name or its snake_case spelling appears), or
  * documented in [`MERGED`] as implemented under a different Rust name / module.

Usage:
    python Scripts/skills_parity_audit.py [--check]

Exit status 0 when no unclassified C# methods remain, 1 otherwise, 2 on missing sources.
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
    CS_ROOT / "Models/Game/Skills",
    CS_ROOT / "Models/Game/Units",
    CS_ROOT / "Models/Game/Quests/Acts",
]
CS_FILES = [
    CS_ROOT / "Models/Game/Char/Character.cs",
    CS_ROOT / "Models/Game/Char/CharacterQuests.cs",
    CS_ROOT / "Models/Game/Char/CharacterActability.cs",
]
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

# C# method names implemented in Rust under a different name or merged into a shared
# subsystem; the value records the Rust location for auditability.
MERGED: dict[str, str] = {
    "ReleaseOccupancy": "systems/npcs/doodad/occupancy.rs (begin_skill/end_skill/delayed effect)",
    "ShouldCancel": "systems/skills/skill/casting.rs (casting_cancelable / stop_casting_by_turn)",
    "BullsEyeReduction": "systems/skills/skill/apply.rs (formula 24)",
    "FlexibilityReduction": "systems/skills/skill/apply.rs (formula 25)",
    "FlexibilityBonus": "systems/skills/skill/apply.rs (formula 26)",
    "ApplyActability": "systems/skills/effects/combat.rs (actability_step/add/mul)",
    "PercentageOfPool": "systems/skills/effects/combat.rs + heal/mana/redeem paths",
    "RollPercentageOfPool": "systems/skills/effects/combat.rs (percent damage / heal)",
    "HasSpecialEffects": "systems/skills/data/plots.rs (effects/next_events vectors)",
    "CancellationRequested": "systems/skills/plots.rs (PlotStateInner cancellation flags)",
    "ChannelingFinishRequested": "systems/skills/plots.rs (channeling finish gate)",
    "RequestCancellation": "systems/skills/handlers.rs + systems/skills/plots.rs",
    "UpdateSource": "systems/skills/plots.rs (target_update_method_id source branch)",
    "UpdateTargets": "systems/skills/plots.rs (filter_targets / target_update_method)",
    "IsIgnoredPeaceZoneForbid": "systems/skills/buff_reqs.rs (peace zone check)",
    "IsRowForbidding": "systems/skills/buff_reqs.rs (requirement row scan)",
    "WithDirectLinkPolarity": "systems/skills/buff_reqs.rs (linked requirement polarity)",
    "ApplyBuffModifers": "models/unit.rs (ModifierCache::apply)",
    "RemoveTaggedApplications": "systems/skills/buffs.rs (tagged buff removal)",
    "RaiseDeath": "systems/skills/combat/death.rs (DoDie event dispatch)",
    "WriteHeirSkill": "packets/world.rs (HeirSkill::write)",
    "CheckFields": "data/formulas.rs (formula validation)",
    "BuildSkillList": "systems/npcs/doodad/interactions.rs (world interaction skill list)",
    "StopUpdateXp": "systems/vehicles/mates.rs (mate XP state)",
    "LoopAuto": "systems/ai/behaviors/patrol.rs",
    "PauseAuto": "systems/ai/behaviors/patrol.rs",
    "DriverSide": "systems/vehicles/slaves/combat_side.rs",
    "IsWithinPlacementRange": "systems/npcs/portal/mod.rs (2D placement range)",
    "HasExtendedPortalLifetime": "systems/npcs/portal/mod.rs (PORTAL_LIFETIME_EXTENDED)",
    "ClearCrimePoints": "systems/social/crime.rs (crime points reset)",
    "SetHostileActivity": "systems/social/crime.rs (hostile activity timer)",
    "SetJuryPoint": "systems/social/trial.rs (jury point grant)",
    "SetPirate": "systems/social/crime.rs (pirate faction conversion)",
    "PushSubscriber": "world/session.rs (zone/time subscriptions)",
    "SaveOptionDirectly": "systems/services/ui_data.rs",
    "SendAllOptions": "world/session.rs (SCResponseUIData packet burst)",
    "SendOption": "systems/services/character_packets.rs (SCResponseUIDataPacket)",
    "ReportAbilityLevels": "systems/skills/progress.rs (ability level char record)",
    "ReportAuctionBought": "systems/economy/auction.rs (AUCTION_BUY char record)",
    "ReportAuctionSold": "systems/economy/auction.rs (AUCTION_SOLD char record)",
    "ReportCrafted": "systems/economy/craft.rs (MAKE_ITEM_TYPE/IMPL char record)",
    "ReportDeathByNpc": "systems/skills/combat/death.rs (DEAD_BY_NPC char record)",
    "ReportDeathByPvp": "systems/skills/combat/pvp.rs (DEAD_BY_PVP char record)",
    "ReportDuelWon": "systems/social/duel.rs (WIN_DUEL char record)",
    "ReportEnchant": "systems/economy/item_enchant.rs (ENCHANT_ITEM char record)",
    "ParseMoveClient": "systems/ai/route/simulation.rs",
    "PosInRange": "systems/ai/route/simulation.rs",
    "RegisterAiRoute": "systems/ai/route/simulation.rs",
    "SyncFromAiPath": "systems/ai/route/simulation.rs",
    "NavPath": "systems/ai/physics/navigation.rs",
    "TickTensionTearAndGetHullRecoilDeltaV": "systems/vehicles/harpoon.rs",
    "CanStartQuest": "systems/quests/engine/character_quests.rs (start_refusal / can_start_quest)",
    "GetQuestStartError": "systems/quests/engine/character_quests.rs (StartRefusal -> quest_error)",
    "CountCompletedQuestsInCategory": "systems/quests/engine/character_quests.rs (completed flags)",
    "OnTalkNpcGroupMade": "systems/quests/events.rs (QuestEvent::TalkNpcGroupMade)",
    "TryProcessNpcKill": "systems/quests/acts.rs (ObjAggro kill matching)",
    "GetBuffsRequiring": "models/buff.rs (Buffs effects scan)",
    "GetEffectByTemplate": "models/buff.rs (Buffs::effect_from_template)",
    "GetEffectsByType": "models/buff.rs (Buffs::effects_of_kind)",
    "GetModifiersForBuffId": "models/unit.rs (ModifierCache::by_buff_id)",
    "GetModifiersForSkillId": "models/unit.rs (SkillModifiersCache)",
    "GetModifiersForTagId": "models/unit.rs (ModifierCache::by_tag_id)",
    "IsPassengerSeat": "systems/vehicles/transfers.rs (seat kind check)",
    "IsUnboard": "systems/vehicles/transfers.rs (unboard rules)",
    "SetBodyNormalMapId": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetBodyNormalMapWeight": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetDefaultHairColor": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetFace": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetFixedDecalAsset": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetHairColorId": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetHornColorId": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetModelId": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetSkinColorId": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetTwoToneFirstWidth": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetTwoToneHair": "models/unit_model.rs (UnitCustomModelParams field)",
    "SetTwoToneSecondWidth": "models/unit_model.rs (UnitCustomModelParams field)",
}

# C# constructors and compiler-generated names are not callable public methods.
def cs_files() -> list[Path]:
    files = list(CS_FILES)
    for d in CS_DIRS:
        if d.exists():
            files.extend(sorted(d.rglob("*.cs")))
    return [f for f in files if f.exists()]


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
        # Skip C# constructors (same name as file stem) and attributes/interfaces.
        stem = f.stem.split(".")[0]
        for name in METHOD_RE.findall(text):
            if name == stem or name.endswith("Attribute"):
                continue
            methods.add(name)
    direct = sorted(m for m in methods if m.lower() in rust_text or snake(m) in rust_text)
    merged = sorted(m for m in methods if m not in direct and m in MERGED)
    unclassified = sorted(m for m in methods if m not in direct and m not in MERGED)
    return {
        "files": len(cs_files()),
        "methods": len(methods),
        "direct": direct,
        "merged": merged,
        "unclassified": unclassified,
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="fail if unclassified methods exist")
    args = ap.parse_args(argv)
    if not CS_ROOT.exists() or not RUST_ROOT.exists():
        print("skills_parity_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    r = audit()
    print(
        f"C# files: {r['files']}; public methods: {r['methods']}; "
        f"direct Rust match: {len(r['direct'])}; documented merged: {len(r['merged'])}; "
        f"unclassified: {len(r['unclassified'])}"
    )
    if r["unclassified"]:
        print("unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
        return 1 if args.check else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
