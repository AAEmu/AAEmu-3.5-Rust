//! 3.5 heir level up: `CSHeirLevelUpPacket` (0x123) and `Character.TryLevelUpHeir`.

use aaemu_commons::{Marshal, PacketStream};
use futures::future::BoxFuture;

use crate::error::Result;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::ClientPacket;
use crate::opcodes::sc;
use crate::packets::packet_def;
use crate::server::GameServer;
use crate::systems::economy::inventory::{Inv, ItemTxn};
use crate::world::{PlayerRef, WorldObject};

use super::broadcast;

/// `SCHeirLevelUpPacket(objId)`: `bc objId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCHeirLevelUpPacket {
    pub obj_id: u32,
}
packet_def!(
    SCHeirLevelUpPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHeirLevelUpPacket
);
impl Marshal for SCHeirLevelUpPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id);
    }
}

/// `Character.TryLevelUpHeir()`: when the character's heir experience sits exactly at the
/// requirement's upper bound and the required reagent (if any) is consumed from the bag, the
/// heir experience jumps to `ReqTotalExp`, the founding guild member record refreshes and
/// `SCHeirLevelUp` reaches the nearby players. The whole upgrade runs under the save
/// transaction lock (`SaveManager.SaveLock` in C#).
pub async fn try_level_up_heir(server: &GameServer, p: &PlayerRef) -> bool {
    let exp_table = &server.game_data.experience;
    let (level, heir_exp) = {
        let c = p.data();
        (c.unit.level, c.heir_exp)
    };
    if exp_table
        .heir_level_up_requirement(level, heir_exp)
        .is_none()
    {
        return false;
    }
    let _save = server.save.transaction_lock().await;
    // Re-check under the save lock: the experience may have moved while waiting for it.
    let (level, heir_exp) = {
        let c = p.data();
        (c.unit.level, c.heir_exp)
    };
    let Some(requirement) = exp_table
        .heir_level_up_requirement(level, heir_exp)
        .copied()
    else {
        return false;
    };
    if requirement.req_item_count < 0 {
        return false;
    }
    if requirement.req_item_count > 0 {
        let Ok(item_id) = u32::try_from(requirement.req_item_id) else {
            return false;
        };
        if requirement.req_item_id <= 0 {
            return false;
        }
        let amount = requirement.req_item_count;
        let mut txn = ItemTxn::begin(server);
        let bag = Inv::of(p).bag();
        let mut guard = bag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // `TryConsumeExact`: the whole reagent count must be in the bag, otherwise nothing is
        // consumed (a partial consume would lose items for a failed upgrade).
        if guard.items_by_template_unlocked(item_id, -1).1 < amount {
            return false;
        }
        let consumed = guard.consume_item(
            task_type::SKILL_REAGENTS,
            item_id,
            amount,
            None,
            &mut txn.env,
        );
        drop(guard);
        drop(txn);
        if consumed != amount {
            return false;
        }
    }
    {
        let mut c = p.data();
        c.heir_exp = requirement.req_total_exp;
        c.unit.heir_level = exp_table.heir_level_from_exp(c.heir_exp);
    }
    let expedition_id = p.data().unit.expedition_id;
    if expedition_id != 0 {
        crate::systems::social::expedition::on_character_refresh(server, p, expedition_id);
    }
    let obj = WorldObject::from(p);
    broadcast(
        server,
        &obj,
        &SCHeirLevelUpPacket { obj_id: p.obj_id },
        true,
    );
    true
}

/// `CSHeirLevelUpPacket` (0x123, empty body, level 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSHeirLevelUpPacket;

impl ClientPacket for CSHeirLevelUpPacket {
    const NAME: &'static str = "CSHeirLevelUpPacket";

    fn read(_s: &mut PacketStream) -> Result<Self> {
        Ok(Self)
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if let Some(p) = conn.active_char.clone() {
                try_level_up_heir(server, &p).await;
            }
            Ok(())
        })
    }
}
