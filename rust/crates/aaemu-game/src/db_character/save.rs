use super::{cooldown_rows, join};
use crate::db::{from_unix, guid_to_dashed};
use crate::error::{GameError, Result};
use crate::models::character::Character;
use crate::server::GameServer;
use aaemu_commons::PacketStream;
use chrono::Utc;
use sqlx::mysql::MySqlPool;
use sqlx::{MySql, QueryBuilder, Transaction};

/// Rows per multi-row bulk `INSERT ... ON DUPLICATE KEY UPDATE` statement (keeps placeholder
/// counts well below MySQL's 65,535 prepared-statement parameter limit).
const BULK_CHUNK: usize = 200;

/// The `faction_id` a character save writes: the active temporary faction (duel Red / Blue
/// team, battlefield corps) is never persisted; its origin faction is written instead. A crash
/// during a duel / battlefield therefore reloads the original faction (RPA-09).
pub fn persisted_faction(c: &Character) -> u32 {
    if c.unit.faction_temporary && c.unit.origin_faction_id != 0 {
        c.unit.origin_faction_id
    } else {
        c.unit.faction_id
    }
}

/// `Character.Save(connection, transaction)`. `now` becomes `Updated`. Errors are returned so
/// `SaveDirectlyToDatabase` can roll back.
pub async fn save_character(
    tx: &mut Transaction<'_, MySql>,
    c: &mut Character,
    now: i64,
) -> Result<()> {
    let mut model = PacketStream::new();
    aaemu_commons::Marshal::write(&c.unit.model_params, &mut model);
    c.updated = now;
    // Position saving rule: inside a non-default instance the instance return point
    // (`MainWorldPosition`) is saved instead of the live transform (systems::instances).
    let save_from_instance_return = c.main_world_position.is_some()
        && c.unit.transform.instance_id != crate::models::character::DEFAULT_INSTANCE_ID;
    let pos = match c.main_world_position {
        Some(m) if save_from_instance_return => m,
        _ => c.unit.transform,
    };
    // Disconnecting while defeated inside an arena returns the character to the main world:
    // arena defeats belong to the live match and must not strand the player dead on relog (`#376`).
    let revive_on_arena_return =
        save_from_instance_return && c.unit.faction_temporary && c.unit.hp == 0;
    let save_hp = if revive_on_arena_return {
        c.unit.max_hp.max(1)
    } else {
        c.unit.hp
    };
    let save_mp = if revive_on_arena_return {
        c.unit.max_mp
    } else {
        c.unit.mp
    };
    // Use `INSERT ... ON DUPLICATE KEY UPDATE` instead of `REPLACE INTO` so InnoDB updates the
    // existing character row in place without firing `DELETE` + `ON DELETE CASCADE` on child tables.
    sqlx::query(
        "INSERT INTO `characters` \
        (`id`,`account_id`,`name`,`access_level`,`race`,`gender`,`unit_model_params`,`level`,`experience`,`heir_exp`,`recoverable_exp`,`penaltied_exp`,\
        `hp`,`mp`,`consumed_lp`,`ability1`,`ability2`,`ability3`,\
        `world_id`,`zone_id`,`x`,`y`,`z`,`roll`,`pitch`,`yaw`,\
        `faction_id`,`faction_name`,`expedition_id`,`family`,`dead_count`,`dead_time`,`rez_wait_duration`,`rez_time`,`rez_penalty_duration`,`leave_time`,`chat_restricted_until`,\
        `money`,`money2`,`honor_point`,`vocation_point`,`crime_point`,`crime_record`,`jury_point`,\
        `hostile_faction_kills`,`pvp_honor`,`died_in_pvp`,`died_in_pvp_war_zone`,\
        `delete_request_time`,`transfer_request_time`,`delete_time`,`auto_use_aapoint`,`prev_point`,`point`,`gift`,\
        `num_inv_slot`,`num_bank_slot`,`expanded_expert`,`slots`,`created_at`,`updated_at`,`return_district`,`online_time`,\
        `arrest_count`, `accept_guilty_count`, `accept_trial_count`, `not_guilty_count`, `guilty_count`, `evidence_reported_count`, `bot_reported_count`, `reported_as_bot_count`,\
        `offline_guilty_time`,`offline_guilty_region`) VALUES \
        (?,?,?,?,?,?,?,?,?,?,?, ?,?,?,?,?,?, ?,?,?,?,?,?,?,?, ?,?,?,?,?,?,?,?,?,?,?, ?,?,?,?,?,?,?, ?,?,?,?, ?,?,?,?,?,?,?, ?,?,?,?,?,?,?,?, ?,?,?,?,?,?,?,?, ?,?,?) \
        ON DUPLICATE KEY UPDATE \
        `account_id`=VALUES(`account_id`),`name`=VALUES(`name`),`access_level`=VALUES(`access_level`),`race`=VALUES(`race`),`gender`=VALUES(`gender`),\
        `unit_model_params`=VALUES(`unit_model_params`),`level`=VALUES(`level`),`experience`=VALUES(`experience`),`heir_exp`=VALUES(`heir_exp`),`recoverable_exp`=VALUES(`recoverable_exp`),`penaltied_exp`=VALUES(`penaltied_exp`),\
        `hp`=VALUES(`hp`),`mp`=VALUES(`mp`),`consumed_lp`=VALUES(`consumed_lp`),`ability1`=VALUES(`ability1`),`ability2`=VALUES(`ability2`),`ability3`=VALUES(`ability3`),\
        `world_id`=VALUES(`world_id`),`zone_id`=VALUES(`zone_id`),`x`=VALUES(`x`),`y`=VALUES(`y`),`z`=VALUES(`z`),`roll`=VALUES(`roll`),`pitch`=VALUES(`pitch`),`yaw`=VALUES(`yaw`),\
        `faction_id`=VALUES(`faction_id`),`faction_name`=VALUES(`faction_name`),`expedition_id`=VALUES(`expedition_id`),`family`=VALUES(`family`),\
        `dead_count`=VALUES(`dead_count`),`dead_time`=VALUES(`dead_time`),`rez_wait_duration`=VALUES(`rez_wait_duration`),`rez_time`=VALUES(`rez_time`),\
        `rez_penalty_duration`=VALUES(`rez_penalty_duration`),`leave_time`=VALUES(`leave_time`),`chat_restricted_until`=VALUES(`chat_restricted_until`),\
        `money`=VALUES(`money`),`money2`=VALUES(`money2`),`honor_point`=VALUES(`honor_point`),`vocation_point`=VALUES(`vocation_point`),\
        `crime_point`=VALUES(`crime_point`),`crime_record`=VALUES(`crime_record`),`jury_point`=VALUES(`jury_point`),\
        `hostile_faction_kills`=VALUES(`hostile_faction_kills`),`pvp_honor`=VALUES(`pvp_honor`),`died_in_pvp`=VALUES(`died_in_pvp`),`died_in_pvp_war_zone`=VALUES(`died_in_pvp_war_zone`),\
        `delete_request_time`=VALUES(`delete_request_time`),`transfer_request_time`=VALUES(`transfer_request_time`),`delete_time`=VALUES(`delete_time`),\
        `auto_use_aapoint`=VALUES(`auto_use_aapoint`),`prev_point`=VALUES(`prev_point`),`point`=VALUES(`point`),`gift`=VALUES(`gift`),\
        `num_inv_slot`=VALUES(`num_inv_slot`),`num_bank_slot`=VALUES(`num_bank_slot`),`expanded_expert`=VALUES(`expanded_expert`),`slots`=VALUES(`slots`),\
        `created_at`=VALUES(`created_at`),`updated_at`=VALUES(`updated_at`),`return_district`=VALUES(`return_district`),`online_time`=VALUES(`online_time`),\
        `arrest_count`=VALUES(`arrest_count`),`accept_guilty_count`=VALUES(`accept_guilty_count`),`accept_trial_count`=VALUES(`accept_trial_count`),\
        `not_guilty_count`=VALUES(`not_guilty_count`),`guilty_count`=VALUES(`guilty_count`),`evidence_reported_count`=VALUES(`evidence_reported_count`),\
        `bot_reported_count`=VALUES(`bot_reported_count`),`reported_as_bot_count`=VALUES(`reported_as_bot_count`),\
        `offline_guilty_time`=VALUES(`offline_guilty_time`),`offline_guilty_region`=VALUES(`offline_guilty_region`)",
    )
    .bind(c.id)
    .bind(c.account_id)
    .bind(crate::db::utf8_column(&c.unit.name, 128).as_ref())
    .bind(c.access_level)
    .bind(c.race)
    .bind(c.gender)
    .bind(model.into_bytes())
    .bind(c.unit.level)
    .bind(c.experience)
    .bind(c.heir_exp)
    .bind(c.recoverable_exp)
    .bind(c.last_exp_loss.max(c.recoverable_exp))
    .bind(save_hp)
    .bind(save_mp)
    .bind(c.consumed_labor_power)
    .bind(c.ability1)
    .bind(c.ability2)
    .bind(c.ability3)
    .bind(c.server_id)
    .bind(pos.zone_id)
    .bind(pos.x)
    .bind(pos.y)
    .bind(pos.z)
    .bind(pos.rot_z) // `roll` <- @yaw
    .bind(pos.rot_y)
    .bind(pos.rot_x) // `yaw` <- @roll
    .bind(persisted_faction(c))
    .bind(crate::db::utf8_column(&c.faction_name, 128).as_ref())
    .bind(c.unit.expedition_id)
    .bind(c.family)
    .bind(c.dead_count)
    .bind(from_unix(c.dead_time))
    .bind(c.rez_wait_duration)
    .bind(from_unix(c.rez_time))
    .bind(c.rez_penalty_duration)
    .bind(from_unix(c.leave_time))
    .bind(from_unix(c.chat_restricted_until))
    .bind(c.money)
    .bind(c.money2)
    .bind(c.honor_point)
    .bind(c.vocation_point)
    .bind(c.crime_point)
    .bind(c.infamy_point)
    .bind(c.jury_point)
    .bind(c.hostile_faction_kills)
    .bind(c.honor_gained_in_combat)
    .bind(c.died_in_pvp)
    .bind(c.died_in_pvp_war_zone)
    .bind(from_unix(c.delete_request_time))
    .bind(from_unix(c.transfer_request_time))
    .bind(from_unix(c.delete_time))
    .bind(c.auto_use_aa_point)
    .bind(c.prev_point)
    .bind(c.point)
    .bind(c.gift)
    .bind(c.num_inventory_slots)
    .bind(c.num_bank_slots)
    .bind(c.expanded_expert)
    .bind(c.action_slots_blob())
    .bind(from_unix(c.created))
    .bind(from_unix(c.updated))
    .bind(c.return_district_id)
    .bind(f64::from(c.online_time))
    .bind(c.arrest_count)
    .bind(c.accept_guilty_count)
    .bind(c.accept_trial_count)
    .bind(c.not_guilty_count)
    .bind(c.guilty_count)
    .bind(c.evidence_reported_count)
    .bind(c.bot_reported_count)
    .bind(c.reported_as_bot_count)
    .bind(c.offline_guilty_time)
    .bind(c.offline_guilty_region)
    .execute(&mut **tx)
    .await?;
    // `CharacterAbilitySets.Save`: the usable slot count column.
    sqlx::query("UPDATE `characters` SET `usable_abil_set_slot_count` = ? WHERE `id` = ?")
        .bind(c.ability_set_usable_slot_count)
        .bind(c.id)
        .execute(&mut **tx)
        .await?;

    // Labor is account-level (`accounts.labor`): flush the delta applied to the cached
    // `labor_power` since the last save in this transaction, so play-spent labor is persisted
    // and never double-counted (the online regeneration tick only changes the cache).
    if c.labor_power_unsaved != 0 {
        // Load projects out-of-range legacy values into the wire balance's signed range.
        // Apply the cached delta from that same balance.
        sqlx::query(
            "UPDATE accounts SET labor = LEAST(?, GREATEST(?, labor)) + ? WHERE account_id = ?",
        )
        .bind(i16::MAX)
        .bind(i16::MIN)
        .bind(c.labor_power_unsaved)
        .bind(c.account_id)
        .execute(&mut **tx)
        .await?;
        c.labor_power_unsaved = 0;
    }

    if !c.options.is_empty() {
        let rows: Vec<(&u16, &String)> = c.options.iter().collect();
        for chunk in rows.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO `options` (`key`,`value`,`owner`) ");
            qb.push_values(chunk, |mut b, &(k, v)| {
                b.push_bind(*k)
                    .push_bind(crate::db::utf8_column(v, crate::db::MYSQL_TEXT_BYTES).into_owned())
                    .push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `value`=VALUES(`value`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    if !c.abilities.abilities.is_empty() {
        for chunk in c.abilities.abilities.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO abilities(`id`,`exp`,`owner`) ");
            qb.push_values(chunk, |mut b, a| {
                b.push_bind(a.id).push_bind(a.exp).push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `exp`=VALUES(`exp`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    save_high_abilities(tx, c).await?;
    save_bless_uthstin(tx, c).await?;
    if !c.actability.actabilities.is_empty() {
        for chunk in c.actability.actabilities.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO actabilities(`id`,`point`,`step`,`owner`) ");
            qb.push_values(chunk, |mut b, a| {
                b.push_bind(a.id as u8)
                    .push_bind(a.point)
                    .push_bind(a.step)
                    .push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `point`=VALUES(`point`),`step`=VALUES(`step`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    if !c.appellations.appellations.is_empty() {
        for chunk in c.appellations.appellations.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO appellations(`id`,`active`,`owner`) ");
            qb.push_values(chunk, |mut b, &a| {
                b.push_bind(a)
                    .push_bind(c.appellations.active == a)
                    .push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `active`=VALUES(`active`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    save_active_buffs(tx, c).await?;
    save_cooldowns(tx, c, Utc::now().timestamp_millis()).await;
    save_portals(tx, c).await?;
    // Friends
    if !c.removed_friends.is_empty() {
        let list = join(&c.removed_friends);
        sqlx::query(&format!(
            "DELETE FROM friends WHERE owner = ? AND friend_id IN({list})"
        ))
        .bind(c.id)
        .execute(&mut **tx)
        .await?;
        c.removed_friends.clear();
    }
    if !c.friends.is_empty() {
        for chunk in c.friends.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO friends(`id`,`friend_id`,`owner`) ");
            qb.push_values(chunk, |mut b, f| {
                b.push_bind(f.id).push_bind(f.friend_id).push_bind(f.owner);
            });
            qb.push(
                " ON DUPLICATE KEY UPDATE `friend_id`=VALUES(`friend_id`),`owner`=VALUES(`owner`)",
            );
            qb.build().execute(&mut **tx).await?;
        }
    }
    if !c.removed_blocked.is_empty() {
        let list = join(&c.removed_blocked);
        sqlx::query(&format!(
            "DELETE FROM blocked WHERE owner = ? AND blocked_id IN({list})"
        ))
        .bind(c.id)
        .execute(&mut **tx)
        .await?;
        c.removed_blocked.clear();
    }
    if !c.blocked.is_empty() {
        for chunk in c.blocked.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT IGNORE INTO blocked(`owner`,`blocked_id`) ");
            qb.push_values(chunk, |mut b, &(owner, blocked)| {
                b.push_bind(owner).push_bind(blocked);
            });
            qb.build().execute(&mut **tx).await?;
        }
    }
    // Skills
    if !c.skills.removed.is_empty() {
        let list = join(&c.skills.removed);
        sqlx::query(&format!(
            "DELETE FROM skills WHERE owner = ? AND id IN({list})"
        ))
        .bind(c.id)
        .execute(&mut **tx)
        .await?;
        c.skills.removed.clear();
    }
    if !c.skills.skills.is_empty() || !c.skills.passive_buffs.is_empty() {
        let mut skill_rows: Vec<(u32, u8, u8)> =
            Vec::with_capacity(c.skills.skills.len() + c.skills.passive_buffs.len());
        for s in &c.skills.skills {
            skill_rows.push((s.id, s.level, 1u8)); // SkillType.Skill
        }
        for &b in &c.skills.passive_buffs {
            skill_rows.push((b, 1u8, 2u8)); // SkillType.Buff
        }
        for chunk in skill_rows.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO skills(`id`,`level`,`type`,`owner`) ");
            qb.push_values(chunk, |mut b, &(sid, level, ty)| {
                b.push_bind(sid)
                    .push_bind(level)
                    .push_bind(ty)
                    .push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `level`=VALUES(`level`),`type`=VALUES(`type`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    if c.skills.heir_selections_dirty {
        save_heir_skills(tx, c).await?;
    }
    if !c.skill_active_types.entries.is_empty() {
        for chunk in c.skill_active_types.entries.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
                "INSERT INTO `skill_active_types`(`owner`,`skill_id`,`active_type`) ",
            );
            qb.push_values(chunk, |mut b, &(skill_id, active_type)| {
                b.push_bind(c.id).push_bind(skill_id).push_bind(active_type);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `active_type`=VALUES(`active_type`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    // Quests
    if !c.quests.removed.is_empty() {
        let list = join(&c.quests.removed);
        sqlx::query(&format!(
            "DELETE FROM quests WHERE owner = ? AND template_id IN({list})"
        ))
        .bind(c.id)
        .execute(&mut **tx)
        .await?;
        c.quests.removed.clear();
    }
    if !c.quests.completed.is_empty() {
        for chunk in c.quests.completed.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> =
                QueryBuilder::new("INSERT INTO completed_quests(`id`,`data`,`owner`) ");
            qb.push_values(chunk, |mut b, q| {
                b.push_bind(q.id)
                    .push_bind(q.body8().to_vec())
                    .push_bind(c.id);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `data`=VALUES(`data`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    if !c.quests.active.is_empty() {
        for chunk in c.quests.active.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
                "INSERT INTO quests(`id`,`template_id`,`data`,`status`,`owner`) ",
            );
            qb.push_values(chunk, |mut b, q| {
                b.push_bind(q.id)
                    .push_bind(q.template_id)
                    .push_bind(q.write_data())
                    .push_bind(q.status)
                    .push_bind(c.id);
            });
            qb.push(
                " ON DUPLICATE KEY UPDATE `template_id`=VALUES(`template_id`),`data`=VALUES(`data`),`status`=VALUES(`status`)",
            );
            qb.build().execute(&mut **tx).await?;
        }
    }
    // Achievements (records + progress). Written after the `characters` REPLACE above, so its
    // ON DELETE CASCADE cannot drop the rows this snapshot re-inserts.
    crate::systems::social::achievement_persistence::save_character_achievements(tx, c).await?;
    // Learned crafts (`character_crafts`; only the ids added since the last committed save).
    crate::systems::economy::craft_learning::save_character_crafts(
        tx,
        c.id,
        &c.learned_crafts_unsaved,
    )
    .await?;
    // `HeroLeadershipPersistence.Save` is the last write of `Character.Save`.
    save_hero_leadership(tx, c).await?;
    // Later phase: Mates.Save.
    Ok(())
}

/// `CharacterSkills.SaveHeirSkills`: only written when the selections changed or were loaded
/// (`_saveHeirSelections`). Deletes then re-inserts the whole selection set in insertion order.
async fn save_heir_skills(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    sqlx::query("DELETE FROM `character_heir_skills` WHERE `owner` = ?")
        .bind(c.id)
        .execute(&mut **tx)
        .await?;
    if !c.skills.heir_selections.is_empty() {
        let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
            "INSERT INTO `character_heir_skills` (`owner`,`heir_group_id`,`successor_id`) ",
        );
        qb.push_values(&c.skills.heir_selections, |mut b, heir| {
            b.push_bind(c.id)
                .push_bind(heir.group_id)
                .push_bind(heir.successor_id);
        });
        qb.build().execute(&mut **tx).await?;
    }
    Ok(())
}

/// `CharacterAbilities.Save` high-abilities row (`character_high_abilities`).
async fn save_high_abilities(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    sqlx::query(
        "INSERT INTO `character_high_abilities` (`owner`,`ability1`,`ability2`,`ability3`) VALUES (?,?,?,?) \
         ON DUPLICATE KEY UPDATE `ability1`=VALUES(`ability1`),`ability2`=VALUES(`ability2`),`ability3`=VALUES(`ability3`)",
    )
    .bind(c.id)
    .bind(c.high_ability1)
    .bind(c.high_ability2)
    .bind(c.high_ability3)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// `CharacterBlessUthstin.Save` (`character_bless_uthstin`).
async fn save_bless_uthstin(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    let b = &c.bless_uthstin;
    sqlx::query(
        "REPLACE INTO `character_bless_uthstin` (`owner`,`applied_str`,`applied_dex`,`applied_sta`,`applied_int`,`applied_spi`,`normal_apply_count`,`special_apply_count`,`extend_max_stats`,`apply_extend_count`) \
         VALUES (?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(c.id)
    .bind(b.applied[0])
    .bind(b.applied[1])
    .bind(b.applied[2])
    .bind(b.applied[3])
    .bind(b.applied[4])
    .bind(b.normal_apply_count)
    .bind(b.special_apply_count)
    .bind(b.extend_max_stats)
    .bind(b.apply_extend_count)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// `HeroLeadershipPersistence.Save`: a missing `hero_leadership` table (MySQL 1146) is warned
/// and skipped so a save works before the migration is applied; other errors propagate.
async fn save_hero_leadership(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    let daily_time = (c.last_daily_leadership_point_time > 0)
        .then(|| from_unix(c.last_daily_leadership_point_time));
    let res = sqlx::query(
        "REPLACE INTO `hero_leadership` (`character_id`,`leadership_point`,`last_season_leadership`,`reputation`,`daily_leadership_point`,`last_daily_leadership_point_time`) \
         VALUES (?,?,?,?,?,?)",
    )
    .bind(c.id)
    .bind(c.leadership_point)
    .bind(c.last_season_leadership)
    .bind(c.reputation)
    .bind(c.daily_leadership_point)
    .bind(daily_time)
    .execute(&mut **tx)
    .await;
    match res {
        Ok(_) => Ok(()),
        Err(e) if mysql_error_number(&e) == Some(1146) => {
            tracing::warn!(
                "Hero leadership save skipped: hero_leadership table is missing for character {} ({e})",
                c.id
            );
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

fn mysql_error_number(e: &sqlx::Error) -> Option<u16> {
    match e {
        sqlx::Error::Database(db) => db
            .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
            .map(|m| m.number()),
        _ => None,
    }
}

async fn save_portals(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    if !c.portals.private_portals.is_empty() {
        for chunk in c.portals.private_portals.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
                "INSERT INTO portal_book_coords(`id`,`name`,`x`,`y`,`z`,`zone_id`,`z_rot`,`sub_zone_id`,`owner`) ",
            );
            qb.push_values(chunk, |mut b, p| {
                b.push_bind(p.id)
                    .push_bind(crate::db::utf8_column(&p.name, 128).into_owned())
                    .push_bind(p.x)
                    .push_bind(p.y)
                    .push_bind(p.z)
                    .push_bind(p.zone_id)
                    .push_bind(p.z_rot)
                    .push_bind(p.sub_zone_id)
                    .push_bind(p.owner);
            });
            qb.push(
                " ON DUPLICATE KEY UPDATE `name`=VALUES(`name`),`x`=VALUES(`x`),`y`=VALUES(`y`),`z`=VALUES(`z`),\
                 `zone_id`=VALUES(`zone_id`),`z_rot`=VALUES(`z_rot`),`sub_zone_id`=VALUES(`sub_zone_id`),`owner`=VALUES(`owner`)",
            );
            qb.build().execute(&mut **tx).await?;
        }
    }
    if !c.portals.visited_districts.is_empty() {
        for chunk in c.portals.visited_districts.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
                "INSERT INTO portal_visited_district(`id`,`subzone`,`owner`,`omitted_portal_ids`) ",
            );
            qb.push_values(chunk, |mut b, v| {
                let omitted: Option<String> = (!v.omitted_portal_ids.is_empty())
                    .then(|| serde_json::to_string(&v.omitted_portal_ids).unwrap_or_default());
                b.push_bind(v.id)
                    .push_bind(v.sub_zone)
                    .push_bind(v.owner)
                    .push_bind(omitted);
            });
            qb.push(" ON DUPLICATE KEY UPDATE `subzone`=VALUES(`subzone`),`owner`=VALUES(`owner`),`omitted_portal_ids`=VALUES(`omitted_portal_ids`)");
            qb.build().execute(&mut **tx).await?;
        }
    }
    Ok(())
}

/// Save the character's running cooldowns: rewrite the rows each save, dropping expired ones.
/// Errors are logged instead of failing the whole character save, like the active-buff rows.
async fn save_cooldowns(tx: &mut Transaction<'_, MySql>, c: &Character, now_ms: i64) {
    let res: Result<usize> = async {
        sqlx::query("DELETE FROM `character_cooldowns` WHERE `character_id` = ?")
            .bind(c.id)
            .execute(&mut **tx)
            .await?;
        let rows = cooldown_rows(c, now_ms);
        let saved = rows.len();
        for chunk in rows.chunks(BULK_CHUNK) {
            let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
                "INSERT INTO `character_cooldowns` (`character_id`, `cooldown_type`, `cooldown_id`, `expires_at_ms`) ",
            );
            qb.push_values(chunk, |mut b, row| {
                b.push_bind(c.id)
                    .push_bind(row.kind)
                    .push_bind(row.id)
                    .push_bind(row.expires_at_ms);
            });
            qb.build().execute(&mut **tx).await?;
        }
        Ok(saved)
    }
    .await;
    match res {
        Ok(n) if n > 0 => tracing::debug!("Saved {n} active cooldown(s) for character {}", c.id),
        Ok(_) => {}
        Err(e) => tracing::error!("Failed to save cooldowns for character {}: {e}", c.id),
    }
}

/// `Buffs.SaveActiveBuffs` 3.5: rewrite the character's snapshot as one atomic multi-row
/// `REPLACE` (current buffs) plus a stale-row `DELETE`, instead of `DELETE` + per-row `REPLACE`
/// inside a `SAVEPOINT`.
///
/// Deviation from the C#: MySQL rejects `SAVEPOINT` / `RELEASE SAVEPOINT` / `ROLLBACK TO
/// SAVEPOINT` in the prepared-statement protocol (error 1295), which made every character save
/// log `Failed to save active buffs`. The single multi-row statement is atomic on InnoDB, so a
/// failing save leaves the previous rows in place. A legacy table without `caster_kind` /
/// `caster_life` (MySQL 1054) is detected by a read-only probe and uses the old column set.
/// Any failure is logged and the enclosing character save still commits, like the C# catch.
async fn save_active_buffs(tx: &mut Transaction<'_, MySql>, c: &Character) -> Result<()> {
    let now = Utc::now();
    let now_ms = now.timestamp_millis();
    let now_naive = now.naive_utc();
    let mut rows: Vec<crate::models::buff::PersistedBuffData> = Vec::new();
    for b in &c.unit.buffs.effects {
        if let Some(row) = b.capture_persisted(c.id, now_ms) {
            rows.push(row);
        }
    }

    let result: Result<()> = async {
        if rows.is_empty() {
            sqlx::query("DELETE FROM `character_active_buffs` WHERE `character_id` = ?")
                .bind(c.id)
                .execute(&mut **tx)
                .await?;
            return Ok(());
        }
        let supports_source = match sqlx::query(
            "SELECT `caster_kind`, `caster_life` FROM `character_active_buffs` \
             WHERE `character_id` = ? LIMIT 0",
        )
        .bind(c.id)
        .execute(&mut **tx)
        .await
        {
            Ok(_) => true,
            Err(e) if mysql_error_number(&e) == Some(1054) => false,
            Err(e) => return Err(e.into()),
        };
        const WITH_SOURCE: &str = "(`character_id`, `buff_id`, `caster_id`, `caster_kind`, \
             `caster_life`, `skill_id`, `ab_level`, `duration`, `time_left`, `charge`, \
             `stack_count`, `real_time`, `saved_at`)";
        const LEGACY: &str = "(`character_id`, `buff_id`, `caster_id`, `skill_id`, `ab_level`, \
             `duration`, `time_left`, `charge`, `stack_count`, `real_time`, `saved_at`)";
        let (columns, per_row) = if supports_source {
            (WITH_SOURCE, "(?,?,?,?,?,?,?,?,?,?,?,?,?)")
        } else {
            (LEGACY, "(?,?,?,?,?,?,?,?,?,?,?)")
        };
        let values = vec![per_row; rows.len()].join(",");
        let sql = format!("REPLACE INTO `character_active_buffs` {columns} VALUES {values}");
        let mut query = sqlx::query(&sql);
        for row in &rows {
            if supports_source {
                query = query
                    .bind(c.id)
                    .bind(row.buff_id)
                    .bind(row.caster_id)
                    .bind(row.source_kind)
                    .bind(row.caster_life.as_ref().map(guid_to_dashed))
                    .bind(row.skill_id)
                    .bind(u16::try_from(row.ab_level).unwrap_or(u16::MAX))
                    .bind(row.duration)
                    .bind(row.time_left)
                    .bind(row.charge)
                    .bind(row.stack)
                    .bind(u8::from(row.real_time))
                    .bind(now_naive);
            } else {
                query = query
                    .bind(c.id)
                    .bind(row.buff_id)
                    .bind(row.caster_id)
                    .bind(row.skill_id)
                    .bind(u16::try_from(row.ab_level).unwrap_or(u16::MAX))
                    .bind(row.duration)
                    .bind(row.time_left)
                    .bind(row.charge)
                    .bind(row.stack)
                    .bind(u8::from(row.real_time))
                    .bind(now_naive);
            }
        }
        query.execute(&mut **tx).await?;

        let mut buff_ids: Vec<u32> = rows.iter().map(|row| row.buff_id).collect();
        buff_ids.sort_unstable();
        buff_ids.dedup();
        let placeholders = vec!["?"; buff_ids.len()].join(",");
        let delete = format!(
            "DELETE FROM `character_active_buffs` WHERE `character_id` = ? \
             AND `buff_id` NOT IN ({placeholders})"
        );
        let mut query = sqlx::query(&delete).bind(c.id);
        for buff_id in buff_ids {
            query = query.bind(buff_id);
        }
        query.execute(&mut **tx).await?;
        Ok(())
    }
    .await;

    match result {
        Ok(()) => {
            tracing::debug!("Saved {} active buff(s) for character {}", rows.len(), c.id);
            Ok(())
        }
        Err(e) => {
            tracing::error!("Failed to save active buffs for character {}: {e}", c.id);
            Ok(())
        }
    }
}

/// `Character.SaveDirectlyToDatabase`. All-or-nothing: the transaction is committed only when
/// every statement succeeded; any statement error rolls it back and the caller's character keeps
/// the state it had before the call (`save_character` advances `updated` and clears the removed
/// lists while it works, so it runs on a clone that is applied only after the commit).
pub async fn save_directly_to_database(pool: &MySqlPool, c: &mut Character) -> bool {
    save_directly(pool, c, None, None).await
}

/// Character creation: [`save_directly_to_database`] plus the new character's containers and
/// items in the same transaction (the C# left them to the next world save, so a stop or crash
/// before it kept the `characters` row but lost the starting supplies; the next select then
/// built empty containers).
/// The caller holds `server.save.transaction_lock()` from before inventory registration
/// until commit or cleanup, excluding world snapshots of a partially created character.
pub(crate) async fn save_new_character_locked(server: &GameServer, c: &mut Character) -> bool {
    let batch = server.items.prepare_save_for_owner(c.id);
    save_directly(&server.db, c, Some((&server.items, batch)), None).await
}

/// The lobby character edit: the rebuilt starting kit replaces everything the creation-time save
/// wrote for this character. In one transaction the old item/container rows and the create-time
/// ability/skill rows are deleted, then the `characters` row and the rebuilt items are written.
/// The caller holds `server.save.transaction_lock()`.
pub(crate) async fn save_edited_character_locked(
    server: &GameServer,
    c: &mut Character,
    batch: crate::managers::item::ItemSaveBatch,
) -> bool {
    save_directly(&server.db, c, Some((&server.items, batch)), Some(c.id)).await
}

/// Deletes the rows a lobby edit rebuilds. Only for a never-played character, and only the
/// creation containers (equipment, bag, bank; `mate_id = 0`): a never-played character can
/// already own mail attachments, auction/trade/system items and mate/slave equipment, whose
/// container and item rows must survive the rebuild.
async fn clear_rebuilt_character_rows(tx: &mut Transaction<'_, MySql>, owner: u32) -> Result<()> {
    use crate::models::container::slot_type;
    let creation_slots = format!(
        "{}, {}, {}",
        slot_type::EQUIPMENT,
        slot_type::INVENTORY,
        slot_type::BANK
    );
    sqlx::query(&format!(
        concat!(
            "DELETE i FROM `items` i JOIN `item_containers` ic ",
            "ON ic.container_id = i.container_id ",
            "WHERE ic.owner_id = ? AND ic.mate_id = 0 AND ic.slot_type IN ({})"
        ),
        creation_slots
    ))
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    sqlx::query(&format!(
        concat!(
            "DELETE FROM `item_containers` ",
            "WHERE `owner_id` = ? AND `mate_id` = 0 AND `slot_type` IN ({})"
        ),
        creation_slots
    ))
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    for table in [
        "skills",
        "character_heir_skills",
        "abilities",
        "character_high_abilities",
        "character_bless_uthstin",
        "actabilities",
        "appellations",
    ] {
        sqlx::query(&format!("DELETE FROM `{table}` WHERE `owner` = ?"))
            .bind(owner)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn save_directly(
    pool: &MySqlPool,
    c: &mut Character,
    items: Option<(
        &crate::managers::item::ItemManager,
        crate::managers::item::ItemSaveBatch,
    )>,
    rebuild_owner: Option<u32>,
) -> bool {
    let mut saved = c.clone();
    let manager = items.as_ref().map(|(manager, _)| *manager);
    let res: Result<()> = async {
        let mut tx = pool.begin().await?;
        let now = Utc::now().timestamp();
        let written = async {
            if let Some(owner) = rebuild_owner {
                clear_rebuilt_character_rows(&mut tx, owner).await?;
            }
            save_character(&mut tx, &mut saved, now).await?;
            if let Some((manager, batch)) = items {
                manager.write_prepared(&mut tx, batch).await?;
            }
            Ok::<(), GameError>(())
        }
        .await;
        match written {
            Ok(()) => {
                tx.commit().await?;
                if let Some(manager) = manager {
                    manager.commit_save();
                }
                Ok(())
            }
            Err(e) => {
                // The C# committed the partial transaction here; that can lose achievement
                // receipts the `characters` REPLACE already cascaded away.
                if let Err(rollback) = tx.rollback().await {
                    tracing::error!(
                        "Character save rollback failed for {} - {}: {rollback}",
                        saved.id,
                        saved.unit.name
                    );
                }
                Err(e)
            }
        }
    }
    .await;
    match res {
        Ok(()) => {
            // The direct save committed the rows this snapshot carried; drop them so the next
            // snapshot does not rewrite them.
            saved.learned_crafts_unsaved.clear();
            *c = saved;
            true
        }
        Err(e) => {
            tracing::error!("Character save failed for {} - {}: {e}", c.id, c.unit.name);
            false
        }
    }
}
