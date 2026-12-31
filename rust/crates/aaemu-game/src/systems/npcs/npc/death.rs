//! `Npc.DoDie(killer, killReason)` (`Models/Game/NPChar/Npc.cs`). The common `Unit.DoDie`
//! part (`base.DoDie`: interrupt skills, death events, buffs, `SCUnitDeathPacket`, loot, target
//! cleanup) is the skills subsystem's `combat::do_die`, which calls the two NPC halves here
//! through `NpcSkillHooks::npc_before_death` / `npc_after_death`:
//!
//! 1. [`before_death`] (before `base.DoDie`): `DeadTime`, the players with tagging rights
//!    (`CharacterTagging`: the tagging team's members within `MaxLootingRange`, else the
//!    tagger), experience with the 1.2 raid / full-party / group / level-difference modifiers
//!    (`quests.add_exp` -> `Character.AddExp`), monster-hunt quest events
//!    (`quests.on_npc_killed`), and the `TagShareEnabled` quest fan-out to every damage
//!    contributor and their team mates in range;
//! 2. [`generate_loot`] (`LootingContainer.GenerateLoot(killer)` inside `base.DoDie`, economy);
//! 3. [`after_death`] (after `base.DoDie`): `ClearAllAggroTargetsAndCheckCombatState`,
//!    `CharacterTagging.ClearAllTaggers()`, `CurrentAggroTarget = null`,
//!    `Spawner?.DoDespawn(this)` (`spawn_manager::on_npc_died`). `Ai?.GoToDead()` is the AI's.
//!
//! Not ported here: mate experience (`MateManager.GetActiveMates`, owned by the mates
//! subsystem).

use crate::data::formulas::{level_difference, FormulaManager};
use crate::server::GameServer;
use crate::systems::skills::combat::MAX_LOOTING_RANGE;
use crate::systems::skills::geometry::{distance_to, Target};
use crate::systems::skills::progress::{grant_honor, HonorSource};
use crate::systems::skills::relation::credited_player;
use crate::systems::social::achievement::char_record_kind;
use crate::systems::social::achievement_hooks::{
    lowest_party_level, AchievementInput, RecordMatch,
};
use crate::world::{NpcRef, PlayerRef, WorldObject};

/// The 1.2 player experience modifier (`plMod`) for `eligible` players with tagging rights.
pub fn player_exp_modifier(eligible: usize, is_raid: bool, is_full_team: bool) -> f32 {
    if is_raid {
        0.33
    } else if is_full_team {
        0.66
    } else {
        match eligible {
            2 => 0.90,
            3 => 0.875,
            _ => 1.0,
        }
    }
}

/// `(int)(KillExp * plMod * levDif)` for one eligible player using authored formula 53
/// (`LevelDifferenceRules.Evaluate`), `None` when the player out-levels the NPC by 10 or more
/// (no experience; lower levels still get the capped bonus for stronger NPCs).
pub fn kill_exp_for(
    formulas: &FormulaManager,
    kill_exp: i32,
    pl_mod: f32,
    player_level: u8,
    npc_level: u8,
) -> Option<i32> {
    let pl = i32::from(player_level);
    let lv = i32::from(npc_level);
    if pl >= lv.saturating_add(10) {
        return None;
    }
    let lev_dif = level_difference::evaluate(formulas, lv, pl) as f32;
    Some((kill_exp as f32 * pl_mod * lev_dif) as i32)
}

/// [`kill_exp_for`] with the group modifier of `eligible` players outside a team.
pub fn kill_exp_share(
    formulas: &FormulaManager,
    kill_exp: i32,
    eligible: usize,
    player_level: u8,
    npc_level: u8,
) -> Option<i32> {
    kill_exp_for(
        formulas,
        kill_exp,
        player_exp_modifier(eligible, false, false),
        player_level,
        npc_level,
    )
}

/// `GetDistanceTo(npc, true) <= LootingContainer.MaxLootingRange`.
fn in_looting_range(server: &GameServer, p: &PlayerRef, npc: &WorldObject) -> bool {
    distance_to(
        server,
        &Target::Obj(WorldObject::from(p)),
        &Target::Obj(npc.clone()),
        true,
    ) <= MAX_LOOTING_RANGE
}

/// The tagging state of an NPC: (tag team, tagger obj id, damage dealers in first-hit order).
/// The skills subsystem's `CharacterTagging` is authoritative; the `Npc` mirror fields are
/// used when it is empty (NPCs whose tagging was set directly).
fn tagging_of(npc: &NpcRef) -> (u32, u32, Vec<u32>) {
    let n = npc.data();
    let t = &n.unit.skill_state.tagging;
    let team = if t.tag_team != 0 {
        t.tag_team
    } else {
        n.tag_team
    };
    let tagger = if t.tagger != 0 {
        t.tagger
    } else {
        n.tagger_obj_id
    };
    (team, tagger, t.taggers.iter().map(|(id, _)| *id).collect())
}

/// The players a kill credits with quest progress: the tagging-rights holders (their party in
/// looting range, else the tagger) and the Tag Share contributors when enabled. The killer is
/// the only credit when nobody holds tagging rights.
struct KillCredits {
    eligible: Vec<PlayerRef>,
    tag_share_extra: Vec<PlayerRef>,
    tag_team: u32,
    team: Option<crate::systems::social::team::Team>,
}

/// The `CharacterTagging` eligibility of [`before_death`], shared with the scripted-removal
/// kill event ([`credit_scripted_kill`]).
fn kill_credits(
    server: &GameServer,
    me: &WorldObject,
    npc: &NpcRef,
    killer_player: Option<&PlayerRef>,
) -> KillCredits {
    let (tag_team, tagger_id, dealers) = tagging_of(npc);
    let teams = &server.systems.social.teams;

    // Eligible players (CharacterTagging).
    let mut eligible: Vec<PlayerRef> = Vec::new();
    let tagger = (tagger_id != 0)
        .then(|| server.world.character_by_obj_id(tagger_id))
        .flatten();
    let team = teams.active_team(tag_team);
    if tag_team != 0 {
        match &team {
            // Just to check the team is still a valid team.
            Some(team) => {
                for m in team.members.iter().flatten() {
                    if in_looting_range(server, &m.character, me)
                        && !eligible.iter().any(|e| e.obj_id == m.character.obj_id)
                    {
                        eligible.push(m.character.clone());
                    }
                }
            }
            // A player has tag rights, but the team is not valid.
            None => eligible.extend(tagger.clone()),
        }
    } else if let Some(t) = &tagger {
        // A player has tag rights
        eligible.push(t.clone());
    }

    // Tag Share contributors: quest progress (not XP / loot) for every damage contributor and
    // their party / raid mates in range, on top of the eligible players (or the killer when
    // nobody is eligible).
    let mut tag_share_extra: Vec<PlayerRef> = Vec::new();
    if server.config.world.tag_share_enabled {
        let mut credited: Vec<u32> = eligible.iter().map(|p| p.obj_id).collect();
        if eligible.is_empty() {
            if let Some(ck) = killer_player {
                credited.push(ck.obj_id);
            }
        }
        for contributor in all_contributors(server, me, &dealers) {
            if !credited.contains(&contributor.obj_id) {
                credited.push(contributor.obj_id);
                tag_share_extra.push(contributor);
            }
        }
    }

    KillCredits {
        eligible,
        tag_share_extra,
        tag_team,
        team,
    }
}

/// Claims the scripted removal of this NPC life (`KillNpcWithoutCorpseEffect`) under the NPC's
/// data lock. False when the NPC is already dead, its normal death is being processed, or the
/// removal was claimed before. The flag is final for the life (damage does not clear it), so no
/// other path can kill or credit the NPC between the claim and the removal. A respawned NPC is
/// a new object and starts unclaimed.
pub fn claim_scripted_removal(npc: &NpcRef) -> bool {
    let mut n = npc.data();
    if n.unit.scripted_removed || n.unit.death_processed || n.unit.is_dead() {
        return false;
    }
    n.unit.scripted_removed = true;
    true
}

/// Undoes [`claim_scripted_removal`] when the removal could not happen, so the NPC stays
/// killable.
pub fn unclaim_scripted_removal(npc: &NpcRef) {
    npc.data().unit.scripted_removed = false;
}

/// The monster-hunt quest credit of a scripted removal (`KillNpcWithoutCorpseEffect`; C# 10.x
/// PR #1792): the players a normal death credits (the tag / loot-rights holders and their party,
/// plus the Tag Share contributors), with `fallback` credited when nobody holds tagging rights.
/// No experience, loot or honor is granted, and no other kill listener runs: C# #1792 only calls
/// `QuestManager.DoOnMonsterHuntEvents`, so the KILL_NPC achievement, the attacker's `OnKill`,
/// the instance `OnUnitKilled` and `GuardNpcDied` are not raised.
///
/// The caller owns the life through [`claim_scripted_removal`] and calls this after the NPC
/// was actually removed.
pub fn credit_scripted_kill(server: &GameServer, npc: &NpcRef, fallback: Option<&PlayerRef>) {
    let me = WorldObject::from(npc);
    let credits = kill_credits(server, &me, npc, fallback);
    let mut credited = credits.eligible;
    if credited.is_empty() {
        credited.extend(fallback.cloned());
    }
    credited.extend(credits.tag_share_extra);

    // Everyone who gets a direct kill event below (same guard as `before_death`).
    {
        let now_ms = chrono::Utc::now().timestamp_millis();
        for p in &credited {
            p.data()
                .skill_char
                .note_direct_kill_credit(npc.obj_id, now_ms);
        }
    }
    if let Some(q) = server.systems.npcs.hooks.quests.get() {
        for p in &credited {
            q.on_npc_scripted_kill(server, p, npc);
        }
    }
    // `CharacterTagging.ClearAllTaggers()` after the credit (C# #1792).
    let mut n = npc.data();
    n.unit.skill_state.tagging = Default::default();
    n.tag_team = 0;
    n.tagger_obj_id = 0;
}

/// `Npc.DoDie` before `base.DoDie`: kill experience and monster-hunt quest events.
pub fn before_death(server: &GameServer, npc: &NpcRef, killer: Option<&WorldObject>) {
    let me = WorldObject::from(npc);
    let gd = &server.game_data;
    let (npc_level, kill_exp, honor_point) = {
        let mut n = npc.data();
        n.dead_time_ms = chrono::Utc::now().timestamp_millis();
        let kill_exp = super::stats::npc_stats(gd, &n).map_or(0, |s| s.kill_exp);
        // `npcs.honor_point`: honor for the kill-exp-eligible players (INFERRED from the
        // column name and its 54 boss rows; the C# never read it).
        let honor_point = gd
            .systems
            .npcs
            .npc
            .template(n.unit.template_id)
            .map_or(0, |t| t.honor_point);
        (n.unit.level, kill_exp, honor_point)
    };
    let honor_rate = server.config.get().world.honor_rate;
    let grant_npc_kill_honor = |p: &PlayerRef| {
        if honor_point > 0 {
            let base = (honor_rate * f64::from(honor_point)).round_ties_even() as i32;
            grant_honor(server, p, HonorSource::NpcKill, base);
        }
    };
    // A gimmick's kill (a thrown bomb, a rolling rock) is credited to the character it acts for.
    let killer_player = killer.and_then(|k| credited_player(server, k));
    let quests = server.systems.npcs.hooks.quests.get();
    let KillCredits {
        eligible,
        tag_share_extra,
        tag_team,
        team,
    } = kill_credits(server, &me, npc, killer_player.as_ref());

    // Everyone who gets a direct kill event below. Marked before the first event is raised so a
    // team-shared ObjZoneKill of one of them cannot count the kill a second time for another.
    {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let direct = eligible
            .iter()
            .chain(killer_player.iter().filter(|_| eligible.is_empty()))
            .chain(tag_share_extra.iter());
        for p in direct {
            p.data()
                .skill_char
                .note_direct_kill_credit(npc.obj_id, now_ms);
        }
    }

    if eligible.is_empty() {
        if let Some(ck) = &killer_player {
            if let Some(q) = &quests {
                q.on_npc_killed_by(server, ck, npc, killer);
            }
            let level = ck.data().unit.level;
            if let Some(exp) =
                kill_exp_for(&server.game_data.formulas, kill_exp, 1.0, level, npc_level)
            {
                if let Some(q) = &quests {
                    q.add_exp(server, ck, exp, npc.obj_id);
                }
                // The killer is the only kill-exp credit when nobody holds tagging rights.
                grant_npc_kill_honor(ck);
                // The killer's active mates (vehicles subsystem).
                crate::systems::vehicles::mates::reward_kill_exp(server, ck, exp);
            }
            report_kill(server, ck, npc);
        }
    } else {
        let (is_raid, is_full_team) = match (tag_team != 0, &team) {
            (true, Some(t)) if !t.is_party => (true, false),
            (true, Some(t)) => (false, t.members_count() > 3),
            _ => (false, false),
        };
        let pl_mod = player_exp_modifier(eligible.len(), is_raid, is_full_team);
        for pl in &eligible {
            let level = pl.data().unit.level;
            if let Some(exp) = kill_exp_for(
                &server.game_data.formulas,
                kill_exp,
                pl_mod,
                level,
                npc_level,
            ) {
                if let Some(q) = &quests {
                    q.add_exp(server, pl, exp, npc.obj_id);
                }
                // Same eligibility as the kill exp: no party split (UNKNOWN, see PORTING.md).
                grant_npc_kill_honor(pl);
            }
            // mateKillXp: mateMod is 0.66 in a raid, else plMod.
            let mate_mod = if is_raid { 0.66 } else { pl_mod };
            if let Some(mate_exp) = kill_exp_for(
                &server.game_data.formulas,
                kill_exp,
                mate_mod,
                level,
                npc_level,
            ) {
                crate::systems::vehicles::mates::reward_kill_exp(server, pl, mate_exp);
            }
            if let Some(q) = &quests {
                q.on_npc_killed_by(server, pl, npc, killer);
            }
            report_kill(server, pl, npc);
        }
    }

    // Tag Share: quest progress for the contributors after both branches above.
    for contributor in &tag_share_extra {
        if let Some(q) = &quests {
            q.on_npc_killed_by(server, contributor, npc, killer);
        }
        report_kill(server, contributor, npc);
    }
}

/// `KILL_NPC` achievement credit for one player who shares the kill (same eligibility as the
/// monster-hunt quest event). The record's party-level cap is matched against the lowest level in
/// the player's party / raid.
fn report_kill(server: &GameServer, player: &PlayerRef, npc: &NpcRef) {
    let template_id = npc.data().unit.template_id;
    crate::systems::report_achievement(
        server,
        player,
        AchievementInput::Increment {
            kind_id: char_record_kind::KILL_NPC,
            amount: 1,
            matcher: RecordMatch::NpcKill {
                template_id,
                lowest_party_level: Some(lowest_party_level(server, player)),
            },
        },
    );
}

/// `Tagging.GetAllContributors(MaxLootingRange)`: every online damage dealer in range plus
/// their online team members in range (each team resolved once).
pub fn all_contributors(server: &GameServer, npc: &WorldObject, dealers: &[u32]) -> Vec<PlayerRef> {
    let teams = &server.systems.social.teams;
    let mut out: Vec<PlayerRef> = Vec::new();
    let mut visited: Vec<u32> = Vec::new();
    let add = |out: &mut Vec<PlayerRef>, p: PlayerRef| {
        if !out.iter().any(|o| o.obj_id == p.obj_id) {
            out.push(p);
        }
    };
    for &id in dealers {
        let Some(dealer) = server.world.character_by_obj_id(id) else {
            continue;
        };
        let (online, in_party) = {
            let c = dealer.data();
            (c.is_online, c.in_party)
        };
        if !online || !in_looting_range(server, &dealer, npc) {
            continue;
        }
        add(&mut out, dealer.clone());
        if !in_party {
            continue;
        }
        let Some(team) = teams.team_by_obj_id(dealer.obj_id) else {
            continue;
        };
        if visited.contains(&team.id) {
            continue;
        }
        visited.push(team.id);
        for m in team.members.iter().flatten() {
            if m.character.data().is_online && in_looting_range(server, &m.character, npc) {
                add(&mut out, m.character.clone());
            }
        }
    }
    out
}

/// `LootingContainer.GenerateLoot(killer, lootPlayer)` (inside `base.DoDie`, economy): sets
/// `HasLootLeft`.
pub fn generate_loot(server: &GameServer, npc: &NpcRef, killer: Option<&WorldObject>) {
    generate_loot_with_credit(server, npc, killer, None);
}

pub fn generate_loot_with_credit(
    server: &GameServer,
    npc: &NpcRef,
    killer: Option<&WorldObject>,
    credited: Option<&PlayerRef>,
) {
    let killer_player = credited
        .cloned()
        .or_else(|| killer.and_then(|k| credited_player(server, k)));
    if let Some(e) = server.systems.npcs.hooks.economy.get() {
        let has_loot = e.on_npc_loot(server, npc, killer_player.as_ref());
        npc.data().unit.has_loot_left = has_loot;
    }
}

/// `Npc.DoDie` after `base.DoDie`.
pub fn after_death(server: &GameServer, npc: &NpcRef, _killer: Option<&WorldObject>) {
    let me = WorldObject::from(npc);
    // ClearAllAggroTargetsAndCheckCombatState
    crate::systems::ai::combat::clear_all_aggro_targets_and_check_combat_state(server, &me);
    let owner_id = {
        // CharacterTagging.ClearAllTaggers(); CurrentAggroTarget = null
        let mut n = npc.data();
        n.unit.skill_state.tagging = Default::default();
        n.tag_team = 0;
        n.tagger_obj_id = 0;
        n.current_aggro_target = 0;
        n.unit.owner_id
    };
    if owner_id != 0 {
        if let Some(owner) = server.world.character_by_id(owner_id) {
            let cleared = {
                let mut c = owner.data();
                if c.unit.current_target == npc.obj_id {
                    c.unit.current_target = 0;
                    true
                } else {
                    false
                }
            };
            if cleared {
                crate::systems::skills::broadcast(
                    server,
                    &WorldObject::from(&owner),
                    &crate::packets::world_objects::SCTargetChangedPacket {
                        obj_id: owner.obj_id,
                        target_obj_id: 0,
                    },
                    true,
                );
            }
        }
    }
    if let Some(quests) = server.systems.npcs.hooks.quests.get() {
        quests.on_npc_died(server, npc);
    }
    super::super::spawn_manager::on_npc_died(server, npc);
    // ClearAllAggroTargetsAndCheckCombatState() + Ai?.GoToDead() (systems::ai)
    if let Some(ai) = server.systems.hooks.ai.get() {
        ai.npc_died(server, npc);
    }
}

/// `Npc.DoDie(killer, killReason)`: the whole death through the skills subsystem's
/// `Unit.DoDie` (which calls [`before_death`], [`generate_loot`] and [`after_death`]).
pub fn do_die(server: &GameServer, npc: &NpcRef, killer: Option<&WorldObject>, kill_reason: u8) {
    use crate::systems::skills::types::KillReason;
    let reason = KillReason::from_raw(i64::from(kill_reason)).unwrap_or(KillReason::Damage);
    crate::systems::skills::combat::do_die(server, &WorldObject::from(npc), killer, reason);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opcodes::sc;
    use crate::systems::npcs::hooks::QuestsBridge;
    use crate::test_support::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);
    impl QuestsBridge for Recorder {
        fn on_npc_killed(&self, _s: &GameServer, p: &PlayerRef, n: &NpcRef) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(format!("kill {} {}", p.obj_id, n.obj_id));
        }
        fn add_exp(&self, _s: &GameServer, p: &PlayerRef, exp: i32, target: u32) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(format!("exp {} {exp} {target}", p.obj_id));
        }
    }

    #[tokio::test]
    async fn player_kills_npc() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let rec = Arc::new(Recorder::default());
        server.systems.npcs.hooks.quests.install(rec.clone());
        let mut a = TestClient::new(&server, 1, 1001);
        let mut ch = test_character(1, "Alpha", 100.0, 100.0);
        ch.unit.level = 50;
        let pa = spawn_player(&server, &a, ch, 0x100);
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        let world = server.world.world(0).unwrap();
        world.spawn(&npc, &server.view_ctx());
        a.drain_untagged();
        npc.data().unit.current_target = 0x100;
        npc.data().current_aggro_target = 0x100;
        pa.data().unit.current_target = 0x200;
        pa.data().unit.is_in_battle = true;
        npc.data().unit.hp = 0;

        let killer = WorldObject::from(&pa);
        do_die(
            &server,
            &npc,
            Some(&killer),
            super::super::packets::kill_reason::DAMAGE,
        );

        // KillExp of a level 50 grade 1 NPC: (50*5 + 90) * 1 * 1.0 + 0 = 340
        assert_eq!(
            *rec.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec!["kill 256 512".to_string(), "exp 256 340 512".to_string()]
        );
        let ops = a.drain_untagged_ops();
        assert_eq!(
            ops,
            vec![
                // broadcast from the killer: around (nobody else) + self
                sc::SCUnitDeathPacket,
                // killerUnit.IsInBattle = false
                sc::SCCombatClearedPacket,
                sc::SCTargetChangedPacket,
            ]
        );
        assert!(npc.data().dead_time_ms > 0);
        assert_eq!(npc.data().current_aggro_target, 0);
        assert_eq!(pa.data().unit.current_target, 0);
        assert!(!pa.data().unit.is_in_battle);

        // With a tagger, the tagger gets the experience share instead.
        rec.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        pa.data().unit.level = 10;
        let npc2 = super::super::manager::create(&server, 0x201, 200).unwrap();
        npc2.data().tagger_obj_id = 0x100;
        before_death(&server, &npc2, None);
        after_death(&server, &npc2, None);
        // level 10 player vs level 10 NPC: (10*5 + 90) * 1 * 1.0 = 140, full share
        assert_eq!(
            *rec.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec!["exp 256 140 513".to_string(), "kill 256 513".to_string()]
        );
        assert_eq!(npc2.data().tagger_obj_id, 0);
    }

    /// A gimmick (a thrown bomb) spawned by `spawner` (`Gimmick.SpawnerUnitId`), in the world.
    fn gimmick_of(server: &GameServer, obj_id: u32, spawner: u32) -> crate::world::GimmickRef {
        let mut g = crate::models::gimmick::Gimmick::new(900);
        g.spawner_unit_id = spawner;
        g.unit.transform.set_xyz(105.0, 100.0, 100.0);
        let g = crate::world::Entity::new(obj_id, g);
        server.world.world(0).unwrap().spawn(&g, &server.view_ctx());
        g
    }

    /// An NPC killed by a gimmick credits the player the gimmick acts for (kill experience and
    /// the monster-hunt event when nobody holds tagging rights), as a kill by the player would;
    /// the death packet still names the gimmick. A gimmick with no owning character credits
    /// nobody.
    #[tokio::test]
    async fn a_gimmick_kill_is_credited_to_the_player_it_acts_for() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let rec = Arc::new(Recorder::default());
        server.systems.npcs.hooks.quests.install(rec.clone());
        let a = TestClient::new(&server, 1, 1001);
        let mut ch = test_character(1, "Alpha", 100.0, 100.0);
        ch.unit.level = 50;
        let pa = spawn_player(&server, &a, ch, 0x100);
        let world = server.world.world(0).unwrap();
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        world.spawn(&npc, &server.view_ctx());
        npc.data().unit.hp = 0;
        let bomb = gimmick_of(&server, 0x300, pa.obj_id);
        do_die(
            &server,
            &npc,
            Some(&WorldObject::from(&bomb)),
            super::super::packets::kill_reason::DAMAGE,
        );
        // KillExp of a level 50 grade 1 NPC: (50*5 + 90) * 1 * 1.0 + 0 = 340
        assert_eq!(
            *rec.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec!["kill 256 512".to_string(), "exp 256 340 512".to_string()]
        );

        // A gimmick of a spawner that is no character credits nobody.
        rec.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        let npc2 = super::super::manager::create(&server, 0x201, 100).unwrap();
        npc2.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        world.spawn(&npc2, &server.view_ctx());
        npc2.data().unit.hp = 0;
        let orphan = gimmick_of(&server, 0x301, 0x7777);
        do_die(
            &server,
            &npc2,
            Some(&WorldObject::from(&orphan)),
            super::super::packets::kill_reason::DAMAGE,
        );
        assert!(rec
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty());
    }

    /// A hit that does not kill tags the NPC for the player the gimmick acts for, so the later
    /// kill pays that player.
    #[tokio::test]
    async fn gimmick_damage_tags_the_player_it_acts_for() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let a = TestClient::new(&server, 1, 1001);
        let pa = spawn_player(&server, &a, test_character(1, "Alpha", 100.0, 100.0), 0x100);
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&npc, &server.view_ctx());
        let bomb = gimmick_of(&server, 0x300, pa.obj_id);
        crate::systems::skills::combat::add_damage_aggro(
            &server,
            &WorldObject::from(&npc),
            &WorldObject::from(&bomb),
            10,
            10,
        );
        let d = npc.data();
        assert_eq!(d.unit.skill_state.tagging.tagger, pa.obj_id);
        assert_eq!(d.unit.skill_state.tagging.taggers, vec![(pa.obj_id, 10)]);
    }

    /// `Npc.ClearAllAggroTargetsAndCheckCombatState`: `player.IsInBattle = false` uses the setter,
    /// which broadcasts `SCCombatClearedPacket`. A player still on another NPC's aggro list stays
    /// in combat.
    #[tokio::test]
    async fn npc_death_sends_combat_cleared_to_every_freed_aggro_player() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let mut a = TestClient::new(&server, 1, 1001);
        let mut b = TestClient::new(&server, 2, 1002);
        let mut c = TestClient::new(&server, 3, 1003);
        let pa = spawn_player(&server, &a, test_character(1, "Alpha", 100.0, 100.0), 0x100);
        let pb = spawn_player(&server, &b, test_character(2, "Beta", 101.0, 100.0), 0x101);
        let pc = spawn_player(&server, &c, test_character(3, "Gamma", 102.0, 100.0), 0x102);
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        let other = super::super::manager::create(&server, 0x201, 100).unwrap();
        let world = server.world.world(0).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        other.data().unit.transform.set_xyz(106.0, 100.0, 100.0);
        world.spawn(&npc, &server.view_ctx());
        world.spawn(&other, &server.view_ctx());
        let npc_obj = WorldObject::from(&npc);
        let other_obj = WorldObject::from(&other);
        for p in [&pa, &pb, &pc] {
            crate::systems::skills::combat::add_damage_aggro(
                &server,
                &npc_obj,
                &WorldObject::from(p),
                10,
                10,
            );
            p.data().unit.is_in_battle = true;
        }
        // Gamma is also on another NPC's aggro list.
        crate::systems::skills::combat::add_damage_aggro(
            &server,
            &other_obj,
            &WorldObject::from(&pc),
            10,
            10,
        );
        assert!(!pc.data().skill_char.is_in_aggro_list_of.is_empty());
        // The victim has no target of its own: the killer's clear block in `do_die_base` is skipped.
        npc.data().unit.current_target = 0;
        npc.data().unit.hp = 0;
        npc.data().unit.is_in_battle = true;
        a.drain_untagged();
        b.drain_untagged();
        c.drain_untagged();

        let killer = WorldObject::from(&pa);
        do_die(
            &server,
            &npc,
            Some(&killer),
            super::super::packets::kill_reason::DAMAGE,
        );

        // Nearby clients also see the others' packets: count the one naming `obj_id`.
        let cleared = |frames: &[(u16, Vec<u8>)], obj_id: u32| {
            let mut s = aaemu_commons::PacketStream::new();
            s.write_bc(obj_id);
            frames
                .iter()
                .filter(|f| f.0 == sc::SCCombatClearedPacket && f.1 == s.as_bytes())
                .count()
        };
        let empty_aggro = |frames: &[(u16, Vec<u8>)], npc_id: u32| {
            frames
                .iter()
                .filter(|f| f.0 == sc::SCAiAggroPacket)
                .filter(|f| {
                    let mut s = aaemu_commons::PacketStream::from_bytes(f.1.clone());
                    s.read_bc() == Ok(npc_id) && s.read_i32() == Ok(0) && s.remaining() == 0
                })
                .count()
        };
        assert!(!npc.data().unit.is_in_battle);
        assert!(!pa.data().unit.is_in_battle);
        assert!(!pb.data().unit.is_in_battle);
        let fa = a.drain_untagged();
        let fb = b.drain_untagged();
        let fc = c.drain_untagged();
        assert_eq!(empty_aggro(&fa, npc.obj_id), 1, "killer sees aggro reset");
        assert_eq!(
            empty_aggro(&fb, npc.obj_id),
            1,
            "bystander sees aggro reset"
        );
        assert_eq!(
            empty_aggro(&fc, npc.obj_id),
            1,
            "other attacker sees aggro reset"
        );
        assert_eq!(cleared(&fa, 0x100), 1, "killer");
        assert_eq!(cleared(&fb, 0x101), 1, "non-killer on the aggro table");
        assert_eq!(cleared(&fa, npc.obj_id), 1, "dead NPC leaves combat");
        assert_eq!(cleared(&fb, npc.obj_id), 1, "dead NPC leaves combat");
        assert!(pc.data().unit.is_in_battle, "still on another NPC's list");
        assert_eq!(cleared(&fc, 0x102), 0);
    }

    fn spawn_test_mate(
        server: &GameServer,
        owner: &PlayerRef,
        obj_id: u32,
        in_battle: bool,
    ) -> crate::world::MateRef {
        let mut m = crate::models::mate::Mate::new(100, 1);
        m.owner_obj_id = owner.obj_id;
        m.unit.hp = 1000;
        m.unit.max_hp = 1000;
        m.unit.is_in_battle = in_battle;
        m.unit.transform.set_xyz(104.0, 100.0, 100.0);
        let mate = crate::world::Entity::new(obj_id, m);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&mate, &server.view_ctx());
        server
            .systems
            .vehicles
            .mates
            .get(0)
            .insert_active_for_test(owner.character_id, mate.clone());
        mate
    }

    #[tokio::test]
    async fn npc_death_resolves_mate_aggro_to_owner_and_clears_combat() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let mut a = TestClient::new(&server, 1, 1001);
        let pa = spawn_player(&server, &a, test_character(1, "Rider", 100.0, 100.0), 0x100);
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        let world = server.world.world(0).unwrap();
        world.spawn(&npc, &server.view_ctx());
        let mate = spawn_test_mate(&server, &pa, 0x300, true);
        let npc_obj = WorldObject::from(&npc);
        let mate_obj = WorldObject::from(&mate);
        crate::systems::skills::combat::add_damage_aggro(&server, &npc_obj, &mate_obj, 10, 10);
        pa.data().unit.is_in_battle = true;
        npc.data().unit.is_in_battle = true;
        npc.data().unit.hp = 0;
        npc.data().unit.current_target = 0;
        a.drain_untagged();

        let killer = WorldObject::from(&pa);
        do_die(
            &server,
            &npc,
            Some(&killer),
            super::super::packets::kill_reason::DAMAGE,
        );
        assert!(!mate.data().unit.is_in_battle);
        assert!(!pa.data().unit.is_in_battle);
        assert!(!npc.data().unit.is_in_battle);
        let frames = a.drain_untagged();
        let cleared = |obj_id: u32| {
            let mut s = aaemu_commons::PacketStream::new();
            s.write_bc(obj_id);
            frames
                .iter()
                .filter(|f| f.0 == sc::SCCombatClearedPacket && f.1 == s.as_bytes())
                .count()
        };
        assert_eq!(cleared(mate.obj_id), 1, "mate leaves combat");
        assert_eq!(cleared(pa.obj_id), 1, "owner is freed with the mate");
        assert_eq!(cleared(npc.obj_id), 1, "dead NPC leaves combat");
        assert!(frames.iter().any(|f| {
            f.0 == sc::SCAiAggroPacket && {
                let mut s = aaemu_commons::PacketStream::from_bytes(f.1.clone());
                s.read_bc() == Ok(npc.obj_id) && s.read_i32() == Ok(0) && s.remaining() == 0
            }
        }));
    }

    #[tokio::test]
    async fn npc_death_keeps_owner_in_battle_while_an_active_mate_is_in_battle() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let mut a = TestClient::new(&server, 1, 1001);
        let pa = spawn_player(&server, &a, test_character(1, "Rider", 100.0, 100.0), 0x100);
        let mate = spawn_test_mate(&server, &pa, 0x300, true);
        let world = server.world.world(0).unwrap();
        let make_victim = |obj_id: u32| {
            let npc = super::super::manager::create(&server, obj_id, 100).unwrap();
            npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
            npc.data().unit.hp = 100;
            npc.data().unit.current_target = 0;
            world.spawn(&npc, &server.view_ctx());
            npc
        };
        let npc1 = make_victim(0x201);
        let pa_obj = WorldObject::from(&pa);
        crate::systems::skills::combat::add_damage_aggro(
            &server,
            &WorldObject::from(&npc1),
            &pa_obj,
            10,
            10,
        );
        npc1.data().unit.hp = 0;
        pa.data().unit.is_in_battle = true;
        a.drain_untagged();
        do_die(
            &server,
            &npc1,
            Some(&pa_obj),
            super::super::packets::kill_reason::DAMAGE,
        );
        assert!(
            pa.data().unit.is_in_battle,
            "an alive mate in battle keeps the owner in combat"
        );
        let mut s = aaemu_commons::PacketStream::new();
        s.write_bc(pa.obj_id);
        assert!(!a
            .drain_untagged()
            .iter()
            .any(|f| f.0 == sc::SCCombatClearedPacket && f.1 == s.as_bytes()));

        // A dead mate no longer counts, so the next NPC death frees the owner.
        mate.data().unit.hp = 0;
        let npc2 = make_victim(0x202);
        crate::systems::skills::combat::add_damage_aggro(
            &server,
            &WorldObject::from(&npc2),
            &pa_obj,
            10,
            10,
        );
        npc2.data().unit.hp = 0;
        assert!(pa.data().unit.is_in_battle);
        a.drain_untagged();
        do_die(
            &server,
            &npc2,
            Some(&pa_obj),
            super::super::packets::kill_reason::DAMAGE,
        );
        assert!(!pa.data().unit.is_in_battle);
        let frames = a.drain_untagged();
        assert_eq!(
            frames
                .iter()
                .filter(|f| f.0 == sc::SCCombatClearedPacket && f.1 == s.as_bytes())
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn npc_death_ignores_dead_claimed_and_missing_aggro_holders() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let mut a = TestClient::new(&server, 1, 1001);
        let pa = spawn_player(&server, &a, test_character(1, "Alpha", 100.0, 100.0), 0x100);
        let world = server.world.world(0).unwrap();
        let npc = super::super::manager::create(&server, 0x200, 100).unwrap();
        npc.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        world.spawn(&npc, &server.view_ctx());
        // A holder whose death was already claimed (HasDied/Hp>0) and a missing object id.
        let claimed = super::super::manager::create(&server, 0x201, 100).unwrap();
        claimed.data().unit.transform.set_xyz(106.0, 100.0, 100.0);
        world.spawn(&claimed, &server.view_ctx());
        claimed.data().unit.death_processed = true;
        let pa_obj = WorldObject::from(&pa);
        crate::systems::skills::combat::add_damage_aggro(
            &server,
            &WorldObject::from(&npc),
            &pa_obj,
            10,
            10,
        );
        {
            let mut p = pa.data();
            p.skill_char.is_in_aggro_list_of.push(claimed.obj_id);
            p.skill_char.is_in_aggro_list_of.push(0xDEAD);
            p.unit.is_in_battle = true;
        }
        npc.data().unit.hp = 0;
        npc.data().unit.current_target = 0;
        a.drain_untagged();
        do_die(
            &server,
            &npc,
            Some(&pa_obj),
            super::super::packets::kill_reason::DAMAGE,
        );
        assert!(!pa.data().unit.is_in_battle);
        let mut s = aaemu_commons::PacketStream::new();
        s.write_bc(pa.obj_id);
        assert_eq!(
            a.drain_untagged()
                .iter()
                .filter(|f| f.0 == sc::SCCombatClearedPacket && f.1 == s.as_bytes())
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a_tagged_kill_progresses_the_kill_npc_achievement() {
        use crate::systems::social::achievement::char_record_kind;
        use crate::systems::social::achievement_flow_tests::{
            achievement_ops, one_achievement, player_of,
        };
        // Killing npc template 200 twice completes the achievement.
        let mut gd = super::super::manager::tests::npc_game_data();
        gd.systems.social.achievements =
            one_achievement(1, 2, 0, 10, char_record_kind::KILL_NPC, 200, 0);
        let server = Arc::new(test_server_with(gd));
        server.set_self();
        crate::systems::npcs::install_hooks(&server);
        crate::systems::social::install_hooks(&server);
        let (mut client, _player) = player_of(&server);

        let kill = |obj_id| {
            let npc = super::super::manager::create(&server, obj_id, 200).unwrap();
            npc.data().tagger_obj_id = 0x100;
            before_death(&server, &npc, None);
        };
        kill(0x201);
        assert_eq!(
            achievement_ops(client.drain_untagged_ops()),
            [sc::SCAchievementChangedPacket]
        );
        kill(0x202);
        assert_eq!(
            achievement_ops(client.drain_untagged_ops()),
            [
                sc::SCAchievementChangedPacket,
                sc::SCAchievementCompletedPacket
            ]
        );
    }

    #[tokio::test]
    async fn owned_npc_death_clears_owners_target() {
        let server = test_server_with(super::super::manager::tests::npc_game_data());
        crate::systems::npcs::install_hooks(&server);
        let mut a = TestClient::new(&server, 1, 1001);
        let pa = spawn_player(&server, &a, test_character(1, "Alpha", 100.0, 100.0), 0x100);
        let npc = super::super::manager::create(&server, 0x205, 100).unwrap();
        npc.data().unit.owner_id = pa.character_id;
        npc.data().unit.transform.set_xyz(102.0, 100.0, 100.0);
        let world = server.world.world(0).unwrap();
        world.spawn(&npc, &server.view_ctx());
        pa.data().unit.current_target = npc.obj_id;
        a.drain_untagged();

        after_death(&server, &npc, None);

        assert_eq!(pa.data().unit.current_target, 0);
        assert!(a.drain_untagged_ops().contains(&sc::SCTargetChangedPacket));
    }

    #[test]
    fn exp_share_modifiers() {
        let formulas = FormulaManager::empty();
        let exp_for = |pl_mod: f32, player_level: u8, npc_level: u8| {
            kill_exp_for(&formulas, 1000, pl_mod, player_level, npc_level)
        };
        let expected = |pl_mod: f32, player_level: u8, npc_level: u8| {
            let lev_dif = level_difference::evaluate(
                &formulas,
                i32::from(npc_level),
                i32::from(player_level),
            ) as f32;
            Some((1000f32 * pl_mod * lev_dif) as i32)
        };
        assert_eq!(kill_exp_share(&formulas, 1000, 1, 20, 20), Some(1000));
        assert_eq!(kill_exp_share(&formulas, 1000, 2, 20, 20), Some(900));
        assert_eq!(kill_exp_share(&formulas, 1000, 3, 20, 20), Some(875));
        assert_eq!(kill_exp_share(&formulas, 1000, 4, 20, 20), Some(1000));
        // raid / full party
        assert_eq!(
            exp_for(player_exp_modifier(2, true, false), 20, 20),
            Some((1000f32 * 0.33) as i32)
        );
        assert_eq!(
            exp_for(player_exp_modifier(4, false, true), 20, 20),
            Some(660)
        );
        // Authored formula 53 fallback: stronger mobs give +9%/level, over-levelled players
        // lose 6%/level; only 10+ levels above the NPC yield no experience.
        assert_eq!(
            kill_exp_share(&formulas, 1000, 1, 23, 20),
            expected(1.0, 23, 20)
        );
        assert_eq!(
            kill_exp_share(&formulas, 1000, 1, 17, 20),
            expected(1.0, 17, 20)
        );
        assert_eq!(kill_exp_share(&formulas, 1000, 1, 30, 20), None);
        assert_eq!(
            kill_exp_share(&formulas, 1000, 1, 29, 20),
            expected(1.0, 29, 20)
        );
        // Way below the NPC level: no lower cutoff any more, capped at 3.5x.
        assert_eq!(kill_exp_share(&formulas, 1000, 1, 10, 20), Some(1900));
        // Formula 53 overrides the fallback.
        let mut custom = FormulaManager::empty();
        custom.insert_formula(level_difference::FORMULA_ID, "1 + level_diff * 0.02");
        assert_eq!(kill_exp_share(&custom, 1000, 1, 17, 20), Some(1060));
    }
}
