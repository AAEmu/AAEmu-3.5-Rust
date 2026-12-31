//! 3.5 special abilities (Predator 11 / Trooper 12): `CharacterAbilities.TryLearnSpecialAbility`,
//! `CanUseSpecialAbilitySkill` and `GetLearnedSpecialAbilityLevel`.

use crate::models::character::Character;
use crate::server::GameServer;
use crate::systems::skills::data::SkillTemplate;
use crate::world::PlayerRef;

pub const PREDATOR: u8 = 11;
pub const TROOPER: u8 = 12;

/// `CharacterAbilities.IsSpecialAbility`.
pub fn is_special_ability(ability_id: u8) -> bool {
    matches!(ability_id, PREDATOR | TROOPER)
}

/// `CharacterAbilities.GetLearnedSpecialAbilityLevel`: 0 until the special ability has exp.
pub fn learned_level(server: &GameServer, c: &Character, ability_id: u8) -> i32 {
    if !is_special_ability(ability_id) {
        return 0;
    }
    let exp = c
        .abilities
        .abilities
        .iter()
        .find(|a| a.id == ability_id)
        .map_or(0, |a| a.exp);
    if exp <= 0 {
        return 0;
    }
    server
        .game_data
        .experience
        .level_from_exp_any(exp, false)
        .map_or(0, |(level, _)| i32::from(level))
}

/// `CharacterAbilities.CanUseSpecialAbilitySkill`: race gate plus learned level >= max(1, level).
pub fn can_use_skill(server: &GameServer, c: &Character, template: &SkillTemplate) -> bool {
    (template.char_race_id == 0 || template.char_race_id == i32::from(c.race))
        && learned_level(server, c, template.ability_id) >= template.ability_level.max(1)
}

/// `CharacterAbilities.TryLearnSpecialAbility`: stores min(exp, level threshold) and consumes the
/// exact catalyst count with the skill-effect consumption task type.
pub fn try_learn(
    server: &GameServer,
    player: &PlayerRef,
    ability_id: u8,
    catalyst_id: u32,
    catalyst_count: i32,
) -> bool {
    if !is_special_ability(ability_id) || catalyst_id == 0 || catalyst_count <= 0 {
        return false;
    }
    let experience = {
        let c = player.data();
        let Some(ability) = c.abilities.abilities.iter().find(|a| a.id == ability_id) else {
            return false;
        };
        if ability.exp > 0 {
            return false;
        }
        let max = server
            .game_data
            .experience
            .exp_for_level(c.unit.level, false);
        c.experience.min(max)
    };
    if experience <= 0 {
        return false;
    }
    let items = server.systems.skills.ext.items();
    if items.take_item_template(server, player, catalyst_id, catalyst_count) != Some(true) {
        return false;
    }
    let mut c = player.data();
    if let Some(ability) = c.abilities.get_mut(ability_id) {
        ability.exp = experience;
        true
    } else {
        false
    }
}
