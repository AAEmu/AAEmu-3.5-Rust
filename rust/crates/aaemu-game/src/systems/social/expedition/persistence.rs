use super::{from_unix, Expedition, GameServer, MySql, MySqlPool, Nation, Result, Transaction};

/// `ExpeditionManager.Save(expedition)` (`Expedition.Save` in its own transaction).
pub async fn save(server: &GameServer, id: u32) {
    let _transaction = server.save.transaction_lock().await;
    let _ = save_locked(server, id).await;
}

/// Persists one expedition while the caller already holds `server.save.transaction_lock()`.
pub(super) async fn save_locked(server: &GameServer, id: u32) -> Result<()> {
    let Some(mut snapshot) = server.expeditions.get(id) else {
        return Ok(());
    };
    let pending = std::mem::take(&mut snapshot.removed_members);
    snapshot.removed_members = pending
        .iter()
        .copied()
        .filter(|&member| snapshot.member(member).is_none())
        .collect();
    if let Err(err) = save_expedition(&server.db, &snapshot).await {
        tracing::error!("Expedition {id} save failed: {err}");
        return Err(err);
    }
    if !pending.is_empty() {
        server.expeditions.with_mut(id, |expedition| {
            if expedition.removed_members.starts_with(&pending) {
                expedition.removed_members.drain(..pending.len());
            } else {
                expedition.removed_members.retain(|m| !pending.contains(m));
            }
        });
    }
    Ok(())
}

/// Retries failed expedition member removals while the caller holds `server.save.transaction_lock()`.
pub(crate) async fn retry_pending_removals_locked(server: &GameServer) -> Result<()> {
    let pending: Vec<u32> = server
        .expeditions
        .all()
        .into_iter()
        .filter(|e| !e.removed_members.is_empty())
        .map(|e| e.id())
        .collect();
    let mut result = Ok(());
    for id in pending {
        result = result.and(save_locked(server, id).await);
    }
    result
}

/// The owner / nation / dominion rows that change together with one forced guild removal, in
/// one transaction. Snapshots the current expedition and nation rows first, so a concurrent
/// hand-over is not overwritten with an older king.
pub(super) async fn save_expedition_state(
    server: &GameServer,
    id: u32,
    nation_ids: &[u32],
    dominions: Option<crate::systems::housing::dominion::state::SaveBatch>,
) {
    let _transaction = server.save.transaction_lock().await;
    save_expedition_state_locked(server, id, nation_ids, dominions).await;
}

/// Same as [`save_expedition_state`] when the caller already holds `server.save.transaction_lock()`.
pub(super) async fn save_expedition_state_locked(
    server: &GameServer,
    id: u32,
    nation_ids: &[u32],
    dominions: Option<crate::systems::housing::dominion::state::SaveBatch>,
) {
    let Some(mut e) = server.expeditions.get(id) else {
        return;
    };
    let pending = std::mem::take(&mut e.removed_members);
    e.removed_members = pending
        .iter()
        .copied()
        .filter(|&member| e.member(member).is_none())
        .collect();
    let nations: Vec<Nation> = nation_ids
        .iter()
        .filter_map(|n| server.systems.social.nations.get(*n))
        .collect();
    let had_dominions = dominions.is_some();
    let result: Result<()> = async {
        let mut tx = server.db.begin().await?;
        write_expedition(&mut tx, &e).await?;
        for nation in &nations {
            crate::systems::social::nation::NationManager::write_nation_owner(&mut tx, nation)
                .await?;
        }
        if let Some(batch) = dominions {
            server
                .systems
                .housing
                .dominions
                .save_prepared(&mut tx, batch)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => {
            if !pending.is_empty() {
                server.expeditions.with_mut(id, |expedition| {
                    if expedition.removed_members.starts_with(&pending) {
                        expedition.removed_members.drain(..pending.len());
                    } else {
                        expedition.removed_members.retain(|m| !pending.contains(m));
                    }
                });
            }
            if had_dominions {
                server.systems.housing.dominions.commit_save();
            }
        }
        Err(err) => {
            tracing::error!("Expedition {id} save failed: {err}");
        }
    }
}

/// `Expedition.Save(connection, transaction)`.
pub async fn save_expedition(pool: &MySqlPool, e: &Expedition) -> Result<()> {
    let mut tx = pool.begin().await?;
    write_expedition(&mut tx, e).await?;
    tx.commit().await?;
    Ok(())
}

/// The `Expedition.Save` body inside the caller's transaction.
async fn write_expedition(tx: &mut Transaction<'_, MySql>, e: &Expedition) -> Result<()> {
    if !e.removed_members.is_empty() {
        let list = e
            .removed_members
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        sqlx::query(&format!(
            "DELETE FROM expedition_members WHERE expedition_id = ? AND character_id IN ({list})"
        ))
        .bind(e.id())
        .execute(&mut **tx)
        .await?;
        sqlx::query(&format!(
            "UPDATE characters SET expedition_id = 0 WHERE expedition_id = ? AND id IN ({list})"
        ))
        .bind(e.id())
        .execute(&mut **tx)
        .await?;
    }
    if e.is_disbanded {
        sqlx::query("DELETE FROM expeditions WHERE `id` = ?")
            .bind(e.faction.id)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM expedition_role_policies WHERE `expedition_id` = ?")
            .bind(e.faction.id)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM expedition_members WHERE `expedition_id` = ?")
            .bind(e.faction.id)
            .execute(&mut **tx)
            .await?;
    } else {
        let daily_exp_date = if e.daily_exp_date > 0 {
            chrono::DateTime::from_timestamp(e.daily_exp_date, 0).map(|d| d.date_naive())
        } else {
            Some(chrono::Utc::now().date_naive())
        };
        sqlx::query("REPLACE INTO expeditions(`id`,`owner`,`owner_name`,`name`,`mother`,`allow_change_name`,`created_at`,`level`,`total_exp`,`daily_exp`,`daily_exp_date`) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(e.faction.id)
            .bind(e.faction.owner_id)
            .bind(crate::db::utf8_column(&e.faction.owner_name, 128).as_ref())
            .bind(crate::db::utf8_column(&e.faction.name, 128).as_ref())
            .bind(e.faction.mother_id)
            .bind(e.faction.allow_change_name)
            .bind(from_unix(e.faction.created))
            .bind(e.level)
            .bind(e.total_exp)
            .bind(e.daily_exp)
            .bind(daily_exp_date)
            .execute(&mut **tx)
            .await?;
        for m in &e.members {
            sqlx::query("REPLACE INTO expedition_members(`character_id`,`expedition_id`,`name`,`level`,`role`,`last_leave_time`,`ability1`,`ability2`,`ability3`, `memo`, `contribution_point`) VALUES (?,?,?,?,?,?,?,?,?,?,?)")
                .bind(m.character_id)
                .bind(m.expedition_id)
                .bind(crate::db::utf8_column(&m.name, 128).as_ref())
                .bind(m.level)
                .bind(m.role)
                .bind(from_unix(m.last_world_leave_time))
                .bind(m.abilities[0])
                .bind(m.abilities[1])
                .bind(m.abilities[2])
                .bind(crate::db::utf8_column(&m.memo, 128).as_ref())
                .bind(m.contribution_point)
                .execute(&mut **tx)
                .await?;
        }
        for p in &e.policies {
            sqlx::query("REPLACE INTO expedition_role_policies(`expedition_id`,`role`,`name`,`dominion_declare`,`invite`,`expel`,`promote`,`dismiss`, `chat`, `manager_chat`, `siege_master`, `join_siege`) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)")
                .bind(p.expedition_id)
                .bind(p.role)
                .bind(crate::db::utf8_column(&p.name, 128).as_ref())
                .bind(p.dominion_declare)
                .bind(p.invite)
                .bind(p.expel)
                .bind(p.promote)
                .bind(p.dismiss)
                .bind(p.chat)
                .bind(p.manager_chat)
                .bind(p.siege_master)
                .bind(p.join_siege)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}
