#!/usr/bin/env python3
"""Reproducible C# 3.5 -> Rust parity audit for M5.4 (NPC / AI / doodad / portal / spawn).

Scans public method declarations of the C# oracle in the AI, doodad, NPC, world and spawn
managers and checks that every one is either:

  * directly present in `aaemu-game/src` (method name or snake_case spelling), or
  * classified in [`MERGED`] as implemented under a different Rust name / module, or
  * classified in [`PHYSICS_REPLACED`] as belonging to the C# `NavMeshGround` / `NpcWalker` /
    `PhysicsManager` stack replaced by the native `aaemu-physics` port (GOAL-2), or
  * classified in [`CSHARP_ONLY`] as C#-only diagnostics / the `npc_spawners.g` loader (Rust
    loads 3.5 `compact.sqlite3` + JSON instead).

Usage:
    python Scripts/ai_parity_audit.py [--check]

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
    CS_ROOT / "Models/Game/AI",
    CS_ROOT / "Models/Game/DoodadObj",
    CS_ROOT / "Models/Game/NPChar",
    CS_ROOT / "Models/Game/NpcGroup",
    CS_ROOT / "Models/Game/World",
    CS_ROOT / "Core/Managers/SpawnManagers",
    CS_ROOT / "Core/Managers/World",
]
CS_FILES = [CS_ROOT / "Core/Managers/PortalManager.cs"]
METHOD_RE = re.compile(
    r"public\s+(?:static\s+|virtual\s+|override\s+|async\s+|new\s+|sealed\s+)*"
    r"[\w<>,.?\[\] ]+?\s+([A-Z]\w*)\s*\("
)

# Implemented in Rust under a different name or merged into a shared subsystem.
MERGED: dict[str, str] = {
    "AddFaction": "data/world_data.rs (system_factions map)",
    "AddRelation": "data/world_data.rs (faction_relations map)",
    "RemoveFaction": "data/world_data.rs (system_factions map)",
    "AreNeighborsEmpty": "world/mod.rs (grid region helpers)",
    "GetObjectIdsList": "world/mod.rs (objects_in_region)",
    "GetObjectsList": "world/mod.rs (objects_in_region)",
    "ApplyWorldTransformToLocalPosition": "models/transform.rs (compose/decompose)",
    "ResetFinalizeTransform": "models/transform.rs (Transform::default / set_xyz)",
    "ClonePosition": "models/transform.rs (PositionAndRotation Copy)",
    "IsOrigin": "systems/skills/controllers.rs (Vec3::default check)",
    "SetZRotation": "models/transform.rs (rot_z)",
    "SubDistance": "systems/skills/controllers.rs::calculate_distance",
    "ToRollPitchYawDegrees": "models/transform.rs (rotation helpers)",
    "ToWorldPos": "models/transform.rs (PositionAndRotation::new)",
    "AsPositionVector": "models/transform.rs (WorldSpawnPosition)",
    "AsRotationQuaternion": "models/transform.rs (WorldSpawnPosition)",
    "GetCellWorldOffset": "world/mod.rs (REGION_SIZE / cell grid)",
    "BuildPathQueue": "systems/ai/path_handler.rs (ai_path_points_remaining)",
    "SnapPathPoint": "systems/ai/path_handler.rs (AiPathHandler step)",
    "SnapWalkTarget": "systems/ai/behaviors/roaming.rs + systems/ai/physics/navigation.rs",
    "TryPlanRoamLeg": "systems/ai/behaviors/roaming.rs::choose_roaming_position",
    "CanAnswer": "systems/ai/behaviors/help.rs (aggro-link helper gate)",
    "CellCoefficient": "data/world_templates.rs (WorldTemplate)",
    "EffectiveSpace": "systems/npcs/doodad/occupancy.rs (single-user seat)",
    "IsHoldableFunc": "systems/npcs/doodad/occupancy.rs::is_holdable_func",
    "TryTakeOccupancy": "systems/npcs/doodad/occupancy.rs::try_take",
    "ReleaseOccupancy": "systems/npcs/doodad/occupancy.rs::release_all_of",
    "EnsureFollowPathLoaded": "systems/ai/framework.rs::load_ai_path_points",
    "LoadDesignerPathPoints": "systems/ai/framework.rs::load_ai_path_points",
    "TryLoadFollowPath": "systems/ai/framework.rs::load_ai_path_points",
    "SetDefaultBehavior": "systems/ai/framework.rs (default behavior / set_current_kind)",
    "GetAllGimmicks": "world/mod.rs (objects_by_kind / region scan)",
    "GetAllMates": "world/mod.rs (objects_by_kind / region scan)",
    "GetGroupMember": "systems/ai/group.rs (group placement members)",
    "GetGroupMoveLeader": "systems/ai/group.rs (move leader selection)",
    "PickSpawnPosition": "systems/npcs/npc/spawner/placement.rs",
    "TickZonePopulationSchedule": "systems/npcs/npc/spawner/mod.rs (population tick)",
    "TryGetFormationPoint": "systems/ai/group.rs (formation offsets)",
    "SameSpawnedPack": "systems/ai/group.rs (spawner pack matching)",
    "ShouldRespawnMember": "systems/ai/group.rs (group respawn rule)",
    "KillingBlowTags": "systems/skills/combat/death.rs + systems/quests/events.rs (killer credit)",
    "RemoveAggro": "systems/skills/combat/aggro.rs (aggro table cleanup)",
    "MovementStance": "systems/ai/npc.rs (stance from speed/flags)",
    "MovementStanceAt": "systems/ai/npc.rs (stance from speed/flags)",
    "GetTopDamageAggroAbuserObjId": "systems/skills/combat/aggro.rs (taunted_by / top aggro)",
    "GetTopHealAggroAbuserObjId": "systems/skills/combat/aggro.rs (aggro ranking)",
    "GetTopTotalAggroAbuserObjId": "systems/skills/combat/aggro.rs (aggro ranking)",
    "HasClientSpawnerId": "systems/npcs/spawn_manager/mod.rs (client spawner ids)",
    "HasNpcSpawnerNear": "systems/npcs/spawn_manager/mod.rs (spawner proximity)",
    "TryRemoveNpcSpawnerNear": "systems/npcs/spawn_manager/mod.rs (spawner removal)",
    "LeashLimitMetres": "systems/ai/behaviors/roaming.rs::leash_limit",
    "LegMetresPerSecond": "systems/ai/behaviors/leg_planner.rs (chord/length helpers)",
    "PickHorizontalTarget": "systems/ai/behaviors/roaming.rs::calc_next_roaming_position",
    "GetFlyingFloorHeight": "systems/npcs/heightmap.rs (reference height for flyers)",
    "GetWorldTemplateForZoneGroup": "data/world_templates.rs (zone group -> template)",
    "GetCenter": "systems/ai/physics/water.rs (water body center)",
    "GetSpecialtySaleOffers": "systems/economy/specialty.rs",
    "GetValueOfOne": "systems/economy/specialty.rs",
    "GetSiegeItem": "systems/instances/tower_def.rs (siege item)",
    "GetSiegeSetting": "systems/instances/tower_def.rs (siege settings)",
    "GetSiegeZone": "systems/instances/tower_def.rs (siege zones)",
    "GetSiegeZones": "systems/instances/tower_def.rs (siege zones)",
    "IsPirateDesperadoZone": "world/zone_access.rs (pirate/desperado zone rule)",
    "FromSetting": "systems/instances/tower_def.rs (roster limits)",
    "GetCycle": "systems/instances/tower_def.rs (siege phase schedule)",
    "GetPhaseStart": "systems/instances/tower_def.rs (siege phase schedule)",
    "ToWirePeriod": "packets/world.rs (siege period encoding)",
    "SetPayItem": "systems/economy/ics.rs (siege schedule pay item)",
    "SiegeItemSituation": "systems/instances/tower_def.rs (siege item rules)",
    "IsEntitled": "systems/instances/tower_def.rs (siege seal entitlement)",
    "SealItemId": "systems/instances/tower_def.rs (siege seal item)",
    "StartsInConflict": "systems/social/conflict_zone.rs",
    "CanChangeNationalRate": "systems/housing/dominion/tax.rs",
    "CanChangePropertyRate": "systems/housing/dominion/tax.rs",
    "ClampPropertyRate": "systems/housing/dominion/tax.rs (rate clamp)",
    "GetPropertyRevenue": "systems/housing/dominion/tax.rs",
    "IsTaxableProperty": "systems/housing/dominion/tax.rs",
    "IsValidNationalRate": "systems/housing/dominion/tax.rs",
    "IsValidPropertyRate": "systems/housing/dominion/tax.rs",
}

# C# NavMeshGround / NpcWalker / PhysicsManager stack replaced in Rust by the native
# `aaemu-physics` crate and `systems/ai/{geodata,physics,collision}`.
PHYSICS_REPLACED: dict[str, str] = {
    "ApplyWorldStreamPosition": "systems/ai/physics/* (native world stream position)",
    "TryGetStreamSpawnHeight": "systems/ai/physics/* + systems/npcs/heightmap.rs",
    "AttachStaticGeometry": "systems/ai/physics/collision/* (static physics world)",
    "SetHelm": "systems/vehicles/ship_physics.rs / aaemu-physics (helm control)",
    "ResolveWalkHeight": "systems/ai/physics/* (ground resolution)",
    "SnapDisplacementPosition": "systems/ai/physics/* (displacement snapping)",
    "StepAlongGround": "systems/ai/physics/* (walk step)",
    "IsUnseenFloor": "systems/npcs/heightmap.rs (unseen floor footing)",
    "KeepUnseenFloor": "systems/npcs/heightmap.rs (unseen floor footing)",
    "TryBindUnseenFloor": "systems/npcs/heightmap.rs (unseen floor footing)",
    "ClipStraightReturn": "systems/ai/physics/* (straight return climb clip)",
    "IsMeshWalkable": "aaemu-physics (navmesh ground walkability)",
    "TryStructureLeg": "aaemu-physics (structure floor probe)",
    "TryGetRawHeightMapHeight": "systems/npcs/heightmap.rs / data/world_templates.rs",
    "EditorNpcXmlPath": "systems/ai/geodata/bai (editor path data)",
    "TryReadXml": "systems/ai/geodata/bai (editor XML path reader)",
}

# C#-only diagnostics or the `npc_spawners.g` loader; Rust uses 3.5 compact.sqlite3 + JSON.
CSHARP_ONLY: dict[str, str] = {
    "CaptureOneLine": "C# water debug snapshot (no Rust equivalent needed)",
    "ContainsXY": "C# npc_spawners.g triangulation (Rust: compact.sqlite3 + JSON)",
    "NpcSpawnPathRef": "C# npc_spawners.g record (Rust: compact.sqlite3 + JSON)",
    "NpcSpawnPoint": "C# npc_spawners.g record (Rust: compact.sqlite3 + JSON)",
    "PathFor": "C# npc_spawners.g path lookup (Rust: compact.sqlite3 + JSON)",
    "ReadTuple": "C# GTextFile (npc_spawners.g parser)",
    "TryGetSingle": "C# GTextFile (npc_spawners.g parser)",
    "TryGetUInt32": "C# GTextFile (npc_spawners.g parser)",
    "TryReadVector3": "C# GTextFile (npc_spawners.g parser)",
}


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
        stem = f.stem.split(".")[0]
        for name in METHOD_RE.findall(text):
            if name == stem or name.endswith("Attribute"):
                continue
            methods.add(name)
    direct = sorted(m for m in methods if m.lower() in rust_text or snake(m) in rust_text)
    remaining = [m for m in methods if m not in direct]
    classified = {
        "merged": sorted(m for m in remaining if m in MERGED),
        "physics": sorted(m for m in remaining if m in PHYSICS_REPLACED),
        "csharp_only": sorted(m for m in remaining if m in CSHARP_ONLY),
    }
    known = set().union(*(set(v) for v in classified.values()))
    unclassified = sorted(m for m in remaining if m not in known)
    return {
        "files": len(cs_files()),
        "methods": len(methods),
        "direct": direct,
        "classified": classified,
        "unclassified": unclassified,
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="fail if unclassified methods exist")
    args = ap.parse_args(argv)
    if not CS_ROOT.exists() or not RUST_ROOT.exists():
        print("ai_parity_audit: oracle or Rust sources missing", file=sys.stderr)
        return 2
    r = audit()
    c = r["classified"]
    print(
        f"C# files: {r['files']}; public methods: {r['methods']}; "
        f"direct Rust match: {len(r['direct'])}; merged: {len(c['merged'])}; "
        f"aaemu-physics replaced: {len(c['physics'])}; C#-only: {len(c['csharp_only'])}; "
        f"unclassified: {len(r['unclassified'])}"
    )
    if r["unclassified"]:
        print("unclassified:", ", ".join(r["unclassified"]), file=sys.stderr)
        return 1 if args.check else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
