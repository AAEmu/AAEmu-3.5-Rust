//! 3.5 `Buffs.FormPassives`: form buffs grant special-ability passives
//! (`buff_passive_buffs`) and release or hand them over when the form ends.

use crate::models::buff::{effect_state, Buff};
use crate::server::GameServer;
use crate::world::{now_ms, WorldObject};

use super::super::special_ability;
use super::super::types::SkillCaster;
use super::{add_buff, new_buff};

/// `Buffs.ApplyFormPassives(form)`: add one passive grant per `buff_passive_buffs` row whose
/// special ability is learned to the row's `passive_buffs.level`.
pub fn apply_form_passives(server: &GameServer, owner: &WorldObject, form: &Buff) {
    if form.form_passive_source.is_some() {
        return;
    }
    let Some(player) = owner.as_player() else {
        return;
    };
    let Some(passive_ids) = server
        .game_data
        .skills
        .granted_passives(form.template.id)
        .map(<[u32]>::to_vec)
    else {
        return;
    };
    for passive_id in passive_ids {
        let Some(passive) = server.game_data.skills.passive_buff(passive_id).copied() else {
            continue;
        };
        if !special_ability::is_special_ability(passive.ability_id) {
            continue;
        }
        let level = {
            let c = player.data();
            special_ability::learned_level(server, &c, passive.ability_id)
        };
        if level == 0 || level < i32::from(passive.level) {
            continue;
        }
        let Some(template) = server
            .game_data
            .systems
            .skills
            .buff(passive.buff_id)
            .cloned()
        else {
            continue;
        };
        let mut grant = new_buff(
            server,
            &template,
            Some(owner),
            &SkillCaster::Unit(owner.obj_id()),
            None,
            now_ms(),
        );
        grant.passive = true;
        grant.ab_level = level as u32;
        grant.form_passive_id = passive_id;
        grant.form_passive_source = Some((form.index, form.instance_id));
        add_buff(server, owner, grant, 0, 0);
    }
}

/// `Buffs.DetachFormPassives(source)`: hand a grant over to another live form that grants the
/// same passive id, otherwise end it (`ACTING -> FINISHING`, then removal). Returns whether any
/// grant was removed so the caller can dispatch its queued events.
pub(super) fn detach_form_passives(
    server: &GameServer,
    owner: &WorldObject,
    source: &Buff,
) -> bool {
    let source_key = (source.index, source.instance_id);
    let grants: Vec<Buff> = owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .filter(|e| e.form_passive_source == Some(source_key))
            .cloned()
            .collect()
    });
    let mut removed = false;
    for grant in grants {
        if grant.is_ended() {
            continue;
        }
        let replacement = owner.with_base_unit(|b| {
            b.buffs()
                .effects
                .iter()
                .find(|other| {
                    other.index != grant.index
                        && !other.is_ended()
                        && server
                            .game_data
                            .skills
                            .granted_passives(other.template.id)
                            .is_some_and(|ids| ids.contains(&grant.form_passive_id))
                })
                .map(|other| (other.index, other.instance_id))
        });
        if let Some(replacement) = replacement {
            owner.with_base_unit(|b| {
                if let Some(live) = b
                    .buffs_mut()
                    .effects
                    .iter_mut()
                    .find(|e| e.index == grant.index && e.instance_id == grant.instance_id)
                {
                    live.form_passive_source = Some(replacement);
                }
            });
            continue;
        }
        let marked = owner.with_base_unit(|b| {
            let Some(live) = b
                .buffs_mut()
                .effects
                .iter_mut()
                .find(|e| e.index == grant.index && e.instance_id == grant.instance_id)
            else {
                return false;
            };
            if live.state != effect_state::ACTING {
                return false;
            }
            live.state = effect_state::FINISHING;
            live.in_use = false;
            true
        });
        if marked {
            owner.with_base_unit(|b| b.buffs_mut().remove_effect_by_index(grant.index));
            removed = true;
        }
    }
    removed
}
