use crate::models::unit::{SkillAttribute, UnitCooldowns};
use crate::server::GameServer;
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::super::data::SkillTemplate;
use super::super::packets::{SCCooldownsPacket, SCSkillCooldownResetPacket};
use super::super::relation::owner_character;
use super::super::state::{SkillRef, SkillRun};
use super::super::stats::{stat, StatKind};
use super::super::types::SkillCaster;
use super::{apply_skill_modifiers, RECALL_SKILL};

/// 3.5 `SkillGcdRules.NpcDefaultGcd` / `PlayerDefaultGcd`.
pub(super) const NPC_DEFAULT_GCD: i32 = 1500;
pub(super) const PLAYER_DEFAULT_GCD: i32 = 1000;

/// 3.5 `SkillGcdRules.Enabled` (`AAEMU_GCD_RULES != "0"`).
fn gcd_rules_enabled() -> bool {
    std::env::var("AAEMU_GCD_RULES").map_or(true, |v| v != "0")
}

/// 3.5 `SkillGcdRules.ResolveSharedGcd`: a positive `custom_gcd` wins over `default_gcd`; an
/// equipped weapon speed scales it (none is wired in the 3.5 compact data), otherwise the
/// caster's server default applies.
pub(super) fn resolve_shared_gcd(
    custom_gcd: i32,
    default_gcd: bool,
    weapon_gcd_speed: i32,
    is_npc: bool,
) -> i32 {
    let fallback = if is_npc {
        NPC_DEFAULT_GCD
    } else {
        PLAYER_DEFAULT_GCD
    };
    if custom_gcd > 0 {
        if weapon_gcd_speed <= 0 {
            return custom_gcd;
        }
        return (f64::from(custom_gcd) * f64::from(weapon_gcd_speed) / f64::from(PLAYER_DEFAULT_GCD))
            .round() as i32;
    }
    if default_gcd {
        if weapon_gcd_speed > 0 {
            return weapon_gcd_speed;
        }
        return fallback;
    }
    if weapon_gcd_speed > 0 {
        return weapon_gcd_speed;
    }
    fallback
}

/// Sets the caster's global cooldown from the skill template (`default_gcd` / `custom_gcd`
/// scaled by the caster's `GlobalCooldownMul`). Skipped when the skill bypasses the GCD.
///
/// `cast` starts it, except for a player's timed cast, which `use_skill` starts at acceptance
/// because the 1.2 client counts the GCD from the cast start (also when the cast is cancelled).
pub(super) fn start_global_cooldown(
    server: &GameServer,
    skill: &SkillRef,
    caster: &WorldObject,
    now: i64,
) {
    if skill.state().bypass_gcd {
        return;
    }
    let t = &skill.template;
    let is_npc = caster.as_npc().is_some();
    let gcd = if gcd_rules_enabled() {
        // 3.5 has no `weapon_gcd_id` column in the compact data.
        resolve_shared_gcd(t.custom_gcd, t.default_gcd, 0, is_npc)
    } else {
        let mut gcd = t.custom_gcd;
        if t.default_gcd {
            gcd = if is_npc {
                NPC_DEFAULT_GCD
            } else {
                PLAYER_DEFAULT_GCD
            };
        }
        gcd
    };
    let mul = stat(server, caster, StatKind::GlobalCooldownMul) as f32;
    let ms = (gcd as f32 * (mul / 100.0)) as i64;
    caster.with_unit(|u| {
        let end = &mut u.unit_mut().global_cooldown_ms;
        let start = if caster.as_player().is_some() && !t.ignore_global_cooldown {
            (*end).max(now)
        } else {
            now
        };
        *end = start.saturating_add(ms);
    });
}

/// Positive authored cooldown tags of a skill (`cooldown_tag_id`,
/// `second_cooldown_tag_id`, `third_cooldown_tag_id`), in that order and deduplicated.
pub(super) fn cooldown_tag_ids(template: &SkillTemplate) -> Vec<u32> {
    let mut tags = Vec::new();
    for tag in [
        template.cooldown_tag_id,
        template.second_cooldown_tag_id,
        template.third_cooldown_tag_id,
    ] {
        if tag > 0 {
            let tag = tag as u32;
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
    }
    tags
}

/// A gimmick (a thrown bomb, a rolling rock) is a projectile: `owner_character` maps it to the
/// character that threw it for the PvP and credit rules, but it is not a unit that character
/// controls, so it has no skill cooldowns of its own (a contact gimmick that keeps rolling hits
/// every unit it touches, whatever the skill's `cooldown_time`).
pub(super) fn cooldown_exempt(caster: &WorldObject) -> bool {
    caster.as_gimmick().is_some()
}

fn cooldown_ignored(server: &GameServer, caster: &WorldObject) -> bool {
    caster
        .as_player()
        .cloned()
        .or_else(|| owner_character(server, caster))
        .is_some_and(|owner| owner.data().skill_char.ignore_skill_cooldowns)
}

pub(super) fn on_skill_cooldown(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    _caster_caster: SkillCaster,
    now: i64,
) -> bool {
    if cooldown_exempt(caster) {
        return false;
    }
    // Preserve the existing server-controlled NPC policy: only a character or its
    // controlled unit is subject to skill cooldown admission, on that unit's own store.
    let owner = caster
        .as_player()
        .cloned()
        .or_else(|| owner_character(server, caster));
    let Some(owner) = owner else {
        return false;
    };
    if owner.data().skill_char.ignore_skill_cooldowns {
        return false;
    }
    let template = &skill.template;
    let tag_ids = cooldown_tag_ids(template);
    let player_caster = caster.as_player().is_some();
    let skill_tags = server.game_data.systems.skills.skill_tags(template.id);
    caster
        .with_unit(|u| {
            let cooldowns = &mut u.unit_mut().cooldowns;
            if player_caster {
                // Rust keeps the cooldown check on server-bypassed casts (bypass_gcd skips
                // GCD/throttle only) and uses the character's native skill+tag store.
                cooldowns.check_player_skill_cooldown_with_tag_ids(
                    template.id,
                    &tag_ids,
                    skill_tags,
                    now,
                )
            } else {
                cooldowns.check_skill_cooldown_with_tag_ids(template.id, &tag_ids, skill_tags, now)
            }
        })
        .unwrap_or(false)
}

pub(super) fn start_skill_cooldown(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    caster_caster: SkillCaster,
    now: i64,
) {
    if cooldown_exempt(caster) || cooldown_ignored(server, caster) {
        return;
    }
    let template = &skill.template;
    let tag_ids = cooldown_tag_ids(template);
    let player_caster = caster.as_player().is_some();
    let use_player_cooldown =
        player_caster && skill.should_use_player_cooldown(caster, caster_caster);
    // Native 1.2 `3989A360` -> `3989F900`, attribute 1: modify the started skill's
    // own cooldown, not each member's authored duration. Never cast a signed duration to u32.
    let modified_duration = apply_skill_modifiers(
        server,
        skill,
        caster,
        SkillAttribute::Cooldown,
        f64::from(template.cooldown_time),
    )
    .clamp(0.0, f64::from(u32::MAX)) as u32;
    // 3.5 `Skill.RecordCooldown`: when `UsesPlayerCooldown` is false the else branch takes
    // the raw authored cooldown (`Math.Max(CooldownTime, 0)`), without modifiers or tags.
    let duration = if player_caster && !use_player_cooldown {
        template.cooldown_time.max(0) as u32
    } else {
        modified_duration
    };
    if duration == 0 {
        return;
    }
    // Native `3939b010` (OnSkillFired) starts the client-side cooldown itself when the packet's
    // f bit0 (`+0x154`, DEC 750636) and trailing flag bit1 (`+0x160`, DEC 750694) are 0 and the
    // template has `toggle_buff_id == 0` (`+0x1c0`, compared with the zero-initialised
    // DAT_3a17770c) and `timing_id != 0` (`+0x1bc`). Toggle skills' cooldown is started by
    // `OnBuffRemoved` (`39389b70` -> `39368f90`). A `plot_only` cast with a plot never sends
    // `SCSkillFired`, so the client cannot start it and the server must send the update.
    // Sending an entry the client already appended would duplicate it: `39899d40` does not
    // de-duplicate and drops additions once the list holds 150.
    let fires = !(template.plot_only && template.plot_id.is_some());
    let client_starts_cooldown = fires && (template.toggle_buff_id != 0 || template.timing_id != 0);
    let packet = caster.with_unit(|u| {
        let cooldowns = &mut u.unit_mut().cooldowns;
        if player_caster {
            if use_player_cooldown {
                cooldowns.start_player_skill_cooldown_with_tag_ids(
                    template.id,
                    &tag_ids,
                    duration,
                    now,
                );
            } else {
                cooldowns.add_cooldown(template.id, duration, now);
            }
        } else {
            cooldowns.add_cooldown(template.id, duration, now);
            for &tag in &tag_ids {
                cooldowns.add_tag_cooldown(tag, duration, now);
            }
        }
        // Native 1.2 397B2350 keeps these lists separate; 3989A290 takes
        // max(individual, tag). Never manufacture individual entries for other members.
        // A client-started skill needs no packet at all: `39899f90` writes the individual entry
        // or the tag entry from the client's own template, so sending either one duplicates it.
        let mut affected = UnitCooldowns::default();
        if !client_starts_cooldown {
            affected
                .cooldowns
                .insert(template.id, cooldowns.cooldowns[&template.id]);
            for tag in &tag_ids {
                if let Some(&end) = cooldowns.tag_cooldowns.get(tag) {
                    affected.tag_cooldowns.insert(*tag, end);
                }
            }
        }
        SCCooldownsPacket::from_cooldowns_with_data(
            &affected,
            now,
            Some(&server.game_data.systems.skills),
        )
    });
    if let Some(packet) = packet.filter(|p| !p.is_empty()) {
        // OnCooldowns (native 391D43C0) addresses the local character's manager;
        // unlike SkillCooldownReset, the packet has no subject object ID. A mate's
        // shared timers must not populate its owner's character cooldown store.
        if let Some(player) = caster.as_player() {
            player.send(packet);
        }
    }
}

/// Replaces the client-side Recall timer after a teleport using the remaining server duration.
pub(crate) fn send_recall_cooldown(player: &PlayerRef) {
    let mut cooldowns = UnitCooldowns::default();
    if let Some(entry) = player
        .data()
        .unit
        .cooldowns
        .cooldowns
        .get(&RECALL_SKILL)
        .copied()
    {
        cooldowns.cooldowns.insert(RECALL_SKILL, entry);
    }
    let packet = SCCooldownsPacket::from_cooldowns(&cooldowns, now_ms());
    if !packet.is_empty() {
        player.send(SCSkillCooldownResetPacket {
            obj_id: player.obj_id,
            skill_id: RECALL_SKILL,
            tag_id: 0,
            gcd: false,
            rstc: false,
            rtsc: false,
            rtstc: false,
        });
        player.send(packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_gcd_rules_resolve_custom_default_and_caster_fallback() {
        // Positive custom_gcd wins over default_gcd (3.5 skills 13282, 18131, 10501).
        assert_eq!(resolve_shared_gcd(700, true, 0, false), 700);
        assert_eq!(resolve_shared_gcd(700, false, 0, true), 700);
        // A supplied weapon speed scales a custom length (round away from zero).
        assert_eq!(resolve_shared_gcd(500, false, 1200, false), 600);
        assert_eq!(resolve_shared_gcd(3, false, 500, false), 2);
        // default_gcd alone uses the caster's fallback; a weapon speed replaces it.
        assert_eq!(resolve_shared_gcd(0, true, 0, false), 1000);
        assert_eq!(resolve_shared_gcd(0, true, 0, true), 1500);
        assert_eq!(resolve_shared_gcd(0, true, 1400, false), 1400);
        // Neither authored field still uses the caster's server default (not zero).
        assert_eq!(resolve_shared_gcd(0, false, 0, false), 1000);
        assert_eq!(resolve_shared_gcd(0, false, 0, true), 1500);
        assert_eq!(resolve_shared_gcd(0, false, 900, true), 900);
    }
}
