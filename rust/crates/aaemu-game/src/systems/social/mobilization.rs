//! Hero mobilization order issuance (portal Heroes `h3-mobilization-doodad-issuance`).
//!
//! The client sends `CSFactionIssuanceOfMobilizationOrderPacket` (`0x148`, wire verified in
//! `packets/mobilization.rs`) with the `bc` (object id) of the mobilization table it is using.
//! The four 3.5 tables come straight from `compact.sqlite3`:
//! `doodad_funcs.actual_func_type = 'DoodadFuncIssuanceOfMobilizationOrderUiOpen'` joined through
//! `doodad_func_groups` to `doodad_almighties`:
//!
//! | `actual_func_id` | template | `doodad_almighties.faction_id` |
//! |---|---|---|
//! | 1 | 9163 (West / Nuia) | 148 |
//! | 2 | 9432 (East / Haranya) | 149 |
//! | 3 | 9433 (Pirates) | 114 |
//! | 4 | 9434 (Player Nations) | 0 (any nation) |
//!
//! Issuance broadcasts `SCFactionMobilizationOrderPacket` (`0x1F5`) to online members of the
//! hero's alliance and `SCHeroMobilizationOrderUpdatedPacket` (`0x0A7`) to the issuing hero.
//! The active-summon window (position, world, zone, expiration, accepted count) is kept in
//! [`MobilizationManager`] for `0x19B` acceptance (portal `h3-mobilization-accept-teleport-
//! achievements`).
//!
//! Policy note: the compact DB has no daily cap or window duration; `DAILY_LIMIT` and
//! `ORDER_WINDOW_SECS` are server policy constants (not claimed as client wire/data facts).
//! `TOTAL_LIMIT` is data-driven: max `hero_bonuses.mobilization_order_count` (100).

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;
use crate::models::container::equip_slot;
use crate::net::connection::Fanout;
use crate::server::GameServer;
use crate::systems::skills::packets_special::{
    SCTeleportUnitPacket, TELEPORT_REASON_MOVE_TO_LOCATION,
};
use crate::systems::social::achievement::char_record_kind;
use crate::systems::social::achievement_hooks::{AchievementInput, RecordMatch};
use crate::systems::social::packets::faction::{
    SCFactionMobilizationOrderPacket, SCFactionMobilizationOrderSuccessPacket,
};
use crate::systems::social::packets::hero::{
    HeroMobilizationOrder, SCHeroMobilizationOrderUpdatedPacket,
};
use crate::systems::social::trial;
use crate::systems::social::util;
use crate::world::{PlayerRef, WorldObject};

/// Mobilization orders per hero per UTC day (portal: `last_mobilization_time` UTC rollover).
pub const DAILY_LIMIT: u32 = 1;
/// Lifetime of the active summon window, in seconds (portal: ~60-120 s).
pub const ORDER_WINDOW_SECS: i64 = 90;
/// Maximum distance from the hero to the mobilization table, in world units.
pub const INTERACTION_RANGE: f32 = 5.0;
/// `SCFactionMobilizationOrderPacket` / `SCHeroMobilizationOrderUpdatedPacket` action of a
/// newly issued order (matches the `0x1F5` capture `action = 4` in C# `HeroMobilizationPacketTests`).
pub const ACTION_ISSUED: u8 = 4;
/// `CSFactionMobilizationOrderPacket.result` value that accepts the order.
pub const ACCEPT_RESULT: u32 = 1;

/// One authored mobilization table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobilizationTable {
    /// `doodad_funcs.actual_func_id` (1..4), also used as the `0x1F5` order kind.
    pub kind: u8,
    /// `doodad_almighties.faction_id`; 0 for the player-nation table 9434.
    pub faction_id: u32,
}

/// Loaded 3.5 mobilization data (immutable after startup).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MobilizationTables {
    by_template: HashMap<u32, MobilizationTable>,
    /// Max `hero_bonuses.mobilization_order_count` (100 in 3.5 compact).
    pub total_limit: u32,
}

impl MobilizationTables {
    /// `DoodadManager` / `HeroGameData`-style load from `compact.sqlite3` (read-only).
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = Self::default();
        for_each_row(
            conn,
            "SELECT df.actual_func_id, fg.doodad_almighty_id, da.faction_id \
             FROM doodad_funcs df \
             JOIN doodad_func_groups fg ON fg.id = df.doodad_func_group_id \
             JOIN doodad_almighties da ON da.id = fg.doodad_almighty_id \
             WHERE df.actual_func_type = 'DoodadFuncIssuanceOfMobilizationOrderUiOpen'",
            [],
            |r| {
                let kind = r.u32("actual_func_id")?;
                let template = r.u32("doodad_almighty_id")?;
                let faction = r.u32("faction_id")?;
                if kind == 0 || kind > u8::MAX as u32 {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                d.by_template.insert(
                    template,
                    MobilizationTable {
                        kind: kind as u8,
                        faction_id: faction,
                    },
                );
                Ok(())
            },
        )?;
        let total: i32 = conn.query_row(
            "SELECT COALESCE(MAX(mobilization_order_count), 0) FROM hero_bonuses",
            [],
            |r| r.get(0),
        )?;
        d.total_limit = total.max(0) as u32;
        Ok(d)
    }

    pub fn get(&self, template_id: u32) -> Option<MobilizationTable> {
        self.by_template.get(&template_id).copied()
    }

    pub fn len(&self) -> usize {
        self.by_template.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_template.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, MobilizationTable)> + '_ {
        self.by_template.iter().map(|(&k, &v)| (k, v))
    }
}

/// `heroes.mobilization_today` / `mobilization_total` / `last_mobilization_time` in memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroMobilizationCounter {
    pub today_count: u32,
    pub total_count: u32,
    /// Days since the Unix epoch, for the UTC daily rollover.
    pub last_utc_day: u32,
    pub last_mobilization_time: i64,
}

/// Active summon window of one alliance.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveMobilizationOrder {
    pub kind: u8,
    pub hero_character_id: u32,
    pub hero_name: String,
    pub mother_faction: u32,
    pub world_id: u32,
    pub zone_id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub issued_at: i64,
    pub expires_at: i64,
    pub accepted: u32,
}

impl ActiveMobilizationOrder {
    pub fn is_active(&self, now: i64) -> bool {
        now >= self.issued_at && now < self.expires_at
    }
}

/// Refusal reasons returned by [`MobilizationManager::issue_at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueError {
    InvalidTable,
    TooFar,
    NotHero,
    WrongTable,
    DailyLimit,
    TotalLimit,
    InvalidTime,
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// Refusal reasons returned by [`MobilizationManager::accept_at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptError {
    Declined,
    NoOrder,
    WrongFaction,
    Dead,
    InCombat,
    Prisoner,
    InInstance,
    CarryingTradePack,
    InvalidDestination,
}

impl fmt::Display for AcceptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Debug, Default)]
struct MobilizationState {
    /// Active hero (character id) per mother faction; the single authority source until the
    /// election/inauguration subsystem is ported.
    heroes: HashMap<u32, u32>,
    counters: HashMap<u32, HeroMobilizationCounter>,
    orders: HashMap<u32, ActiveMobilizationOrder>,
}

/// Runtime state of Hero mobilization orders, shared by `0x148` issuance and `0x19B` acceptance.
#[derive(Debug, Default)]
pub struct MobilizationManager {
    state: Mutex<MobilizationState>,
}

impl MobilizationManager {
    /// Registers (or removes, with `None`) the active hero of `mother_faction`.
    pub fn set_active_hero(&self, mother_faction: u32, character_id: Option<u32>) {
        let mut s = self.lock();
        if let Some(id) = character_id {
            s.heroes.insert(mother_faction, id);
        } else {
            s.heroes.remove(&mother_faction);
        }
    }

    pub fn active_hero(&self, mother_faction: u32) -> Option<u32> {
        self.lock().heroes.get(&mother_faction).copied()
    }

    /// Registered active heroes, ascending by mother faction (operator status / GM command).
    pub fn roster(&self) -> Vec<(u32, u32)> {
        let mut list: Vec<(u32, u32)> = self
            .lock()
            .heroes
            .iter()
            .map(|(&faction, &character_id)| (faction, character_id))
            .collect();
        list.sort_unstable();
        list
    }

    /// Snapshot of a hero's counters at the given UTC time (rollover applied on read).
    pub fn counter_at(&self, character_id: u32, now: i64) -> Option<HeroMobilizationCounter> {
        let day = utc_day(now).ok()?;
        let mut s = self.lock();
        let c = s.counters.get_mut(&character_id)?;
        rollover(c, day);
        Some(*c)
    }

    pub fn counter(&self, character_id: u32) -> Option<HeroMobilizationCounter> {
        self.counter_at(character_id, util::now_secs())
    }

    /// The currently active order of `mother_faction`, or `None` when absent/expired.
    pub fn active_order(&self, mother_faction: u32, now: i64) -> Option<ActiveMobilizationOrder> {
        let mut s = self.lock();
        if s.orders
            .get(&mother_faction)
            .is_some_and(|o| !o.is_active(now))
        {
            s.orders.remove(&mother_faction);
        }
        s.orders.get(&mother_faction).cloned()
    }

    /// Increments the accepted count of an active order (used by `0x19B` acceptance).
    pub fn record_acceptance(
        &self,
        mother_faction: u32,
        character_id: u32,
        now: i64,
    ) -> Option<ActiveMobilizationOrder> {
        let mut s = self.lock();
        let order = s.orders.get_mut(&mother_faction)?;
        if !order.is_active(now) || order.hero_character_id == character_id {
            return None;
        }
        order.accepted = order.accepted.saturating_add(1);
        Some(order.clone())
    }

    /// Issues an order from `bc` (the doodad object id) at `now` (Unix seconds).
    pub fn issue_at(
        &self,
        server: &GameServer,
        hero: &PlayerRef,
        bc: u32,
        now: i64,
    ) -> Result<ActiveMobilizationOrder, IssueError> {
        let tables = &server.game_data.systems.social.mobilization;
        let doodad = server
            .world
            .object(bc)
            .and_then(|o| o.as_doodad().cloned())
            .ok_or(IssueError::InvalidTable)?;
        let table = tables
            .get(doodad.data().template_id)
            .ok_or(IssueError::InvalidTable)?;

        // Never call `util::world_position` while holding `hero.data()` (it locks `data()`
        // again and would self-deadlock).
        let hero_pos = util::world_position(server, hero);
        let (hero_id, hero_faction, hero_name, hero_world_id) = {
            let d = hero.data();
            (
                d.id,
                d.unit.faction_id,
                d.unit.name.clone(),
                d.unit.transform.instance_id,
            )
        };
        let mother = util::alliance_id(server, hero_faction);
        if mother == 0 {
            return Err(IssueError::NotHero);
        }
        if table.faction_id != 0 && table.faction_id != mother {
            return Err(IssueError::WrongTable);
        }

        let dt = doodad.data().transform;
        if dt.instance_id != hero_world_id {
            return Err(IssueError::InvalidTable);
        }
        let world = server
            .world
            .world(hero_world_id)
            .ok_or(IssueError::InvalidTable)?;
        let doodad_pos = world.world_pos_rot(&WorldObject::from(&doodad));
        let delta_x = hero_pos.0 - doodad_pos.x;
        let delta_y = hero_pos.1 - doodad_pos.y;
        let delta_z = hero_pos.2 - doodad_pos.z;
        let dist = (delta_x * delta_x + delta_y * delta_y + delta_z * delta_z).sqrt();
        if !dist.is_finite() || dist > INTERACTION_RANGE {
            return Err(IssueError::TooFar);
        }

        let day = utc_day(now).map_err(|_| IssueError::InvalidTime)?;
        let expires_at = now
            .checked_add(ORDER_WINDOW_SECS)
            .ok_or(IssueError::InvalidTime)?;

        let (order, counter) = {
            let mut s = self.lock();
            if s.heroes.get(&mother) != Some(&hero_id) {
                return Err(IssueError::NotHero);
            }
            let c = s.counters.entry(hero_id).or_default();
            rollover(c, day);
            if c.today_count >= DAILY_LIMIT {
                return Err(IssueError::DailyLimit);
            }
            if c.total_count >= tables.total_limit {
                return Err(IssueError::TotalLimit);
            }
            c.today_count = c.today_count.saturating_add(1);
            c.total_count = c.total_count.saturating_add(1);
            c.last_mobilization_time = now;
            let counter = *c;
            let order = ActiveMobilizationOrder {
                kind: table.kind,
                hero_character_id: hero_id,
                hero_name,
                mother_faction: mother,
                world_id: dt.instance_id,
                zone_id: dt.zone_id,
                x: doodad_pos.x,
                y: doodad_pos.y,
                z: doodad_pos.z,
                issued_at: now,
                expires_at,
                accepted: 0,
            };
            s.orders.insert(mother, order.clone());
            (order, counter)
        };

        let faction_name = server
            .game_data
            .factions
            .get(mother)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let faction_order = SCFactionMobilizationOrderPacket {
            type_: u16::from(ACTION_ISSUED),
            type2: 0,
            name: faction_name,
        };
        let mut out = Fanout::new(&faction_order);
        for p in server.world.all_characters() {
            if util::alliance_id(server, p.data().unit.faction_id) == mother {
                out.send(&p.conn);
            }
        }
        hero.send(SCHeroMobilizationOrderUpdatedPacket {
            action: ACTION_ISSUED,
            order: HeroMobilizationOrder {
                type1: u32::from(order.kind),
                type2: 0,
                today_count: counter.today_count,
                total_count: counter.total_count,
            },
        });
        tracing::debug!(
            hero = hero_id,
            table = doodad.data().template_id,
            mother,
            "issued Hero mobilization order"
        );
        Ok(order)
    }

    /// Issues an order using the current UTC time.
    pub fn issue(
        &self,
        server: &GameServer,
        hero: &PlayerRef,
        bc: u32,
    ) -> Result<ActiveMobilizationOrder, IssueError> {
        self.issue_at(server, hero, bc, util::now_secs())
    }

    /// Accepts an active order (`0x19B`) at `now` (Unix seconds): validates the player's state,
    /// sends `SCFactionMobilizationOrderSuccessPacket` (`0x04D`) and a rally-point teleport,
    /// increments `accepted` and reports the 29 `USE_MOBILIZATION_ORDER` achievements.
    pub fn accept_at(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        result: u32,
        now: i64,
    ) -> Result<ActiveMobilizationOrder, AcceptError> {
        if result != ACCEPT_RESULT {
            return Err(AcceptError::Declined);
        }
        // Snapshot every field before calling helpers that take their own locks.
        let (faction, instance_id, char_id, hp, in_battle, has_pack) = {
            let c = player.data();
            (
                c.unit.faction_id,
                c.unit.transform.instance_id,
                c.id,
                c.unit.hp,
                c.unit.is_in_battle,
                c.inventory
                    .equipment_slots()
                    .get(equip_slot::BACKPACK as usize)
                    .is_some_and(Option::is_some),
            )
        };
        let mother = util::alliance_id(server, faction);
        if mother == 0 {
            return Err(AcceptError::WrongFaction);
        }
        let order = self.active_order(mother, now).ok_or(AcceptError::NoOrder)?;
        if hp <= 0 {
            return Err(AcceptError::Dead);
        }
        if in_battle {
            return Err(AcceptError::InCombat);
        }
        if trial::is_prisoner(server, player) {
            return Err(AcceptError::Prisoner);
        }
        if server
            .systems
            .instances
            .dungeon_of_world(instance_id)
            .is_some()
            || instance_id != order.world_id
        {
            return Err(AcceptError::InInstance);
        }
        if has_pack {
            return Err(AcceptError::CarryingTradePack);
        }
        let (x, y, z) = (order.x, order.y, order.z);
        if !x.is_finite()
            || !y.is_finite()
            || !z.is_finite()
            || server.world.world(order.world_id).is_none()
        {
            return Err(AcceptError::InvalidDestination);
        }
        let z = crate::systems::skills::effects::special::movement::bounded_ground_height(
            server,
            order.world_id,
            x,
            y,
            z,
            z,
        )
        .unwrap_or(z);
        if !z.is_finite() {
            return Err(AcceptError::InvalidDestination);
        }
        let updated = self
            .record_acceptance(mother, char_id, now)
            .ok_or(AcceptError::NoOrder)?;

        player.send(SCFactionMobilizationOrderSuccessPacket {});
        crate::world::session::send_teleport_unit_ending_trade(
            server,
            player,
            SCTeleportUnitPacket {
                reason: TELEPORT_REASON_MOVE_TO_LOCATION,
                error_message: 0,
                x,
                y,
                z,
                z2: 0.0,
            },
        );
        crate::systems::report_achievement(
            server,
            player,
            AchievementInput::Increment {
                kind_id: char_record_kind::USE_MOBILIZATION_ORDER,
                amount: 1,
                matcher: RecordMatch::Any,
            },
        );
        tracing::debug!(
            character = char_id,
            mother,
            accepted = updated.accepted,
            "accepted Hero mobilization order"
        );
        Ok(updated)
    }

    /// Accepts an active order using the current UTC time.
    pub fn accept(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        result: u32,
    ) -> Result<ActiveMobilizationOrder, AcceptError> {
        self.accept_at(server, player, result, util::now_secs())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MobilizationState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn utc_day(now: i64) -> Result<u32, IssueError> {
    if now < 0 {
        return Err(IssueError::InvalidTime);
    }
    u32::try_from(now / 86_400).map_err(|_| IssueError::InvalidTime)
}

fn rollover(c: &mut HeroMobilizationCounter, day: u32) {
    if c.last_utc_day != day {
        c.today_count = 0;
        c.last_utc_day = day;
    }
}
