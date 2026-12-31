//! 3.5 Bless Uthstin (`CharacterBlessUthstin`, `BlessUthstinRules`):
//! `CSUseBlessUthstinInitStatsPacket` (0x07F), `CSBlessUthstinApplyStatsPacket` (0x0E1),
//! `CSUseBlessUthstinExtendMaxStatsPacket` (0x17D), `CSBlessUthstinUseApplyStatsItemPacket`
//! (0x1A0).

use std::sync::PoisonError;

use aaemu_commons::PacketStream;
use futures::future::BoxFuture;
use rand::Rng;

use crate::data::skills::{BlessUthstinDynamic, SkillAttributeWeight};
use crate::error::Result;
use crate::models::char_data::{BlessUthstin, BLESS_UTHSTIN_NONE};
use crate::models::container::slot_type;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::ClientPacket;
use crate::opcodes::cs;
use crate::packets::world::{
    SCBlessUthstinApplyStatsPacket, SCBlessUthstinConsumeApplyStatsPacket,
    SCBlessUthstinExtendMaxStatsPacket, SCBlessUthstinInitStatsPacket,
};
use crate::server::GameServer;
use crate::systems::economy::inventory::{self, Inv, ItemTxn};
use crate::systems::skills::broadcast;
use crate::world::{PlayerRef, WorldObject};

/// `BlessUthstinRules` constants.
pub const STAT_COUNT: usize = 5;
pub const EXTEND_STEP: i32 = 20;
pub const MAX_EXTEND: i32 = 100;
pub const BASE_MAX_STATS: i32 = 100;
pub const EXTEND_NEED_COUNT: i32 = 1;
pub const APPLY_ITEM_ID: u32 = 8_001_318;
pub const EXTEND_ITEM_ID: u32 = 8_001_352;
pub const INIT_ITEM_ID: u32 = 8_001_353;

/// `CharacterBlessUthstin.Enabled` (`AAEMU_3500_USTIN != "0"`, default on).
pub fn enabled() -> bool {
    std::env::var("AAEMU_3500_USTIN").map_or(true, |v| v != "0")
}

/// `BlessUthstinRules.IndexOf(attribute)`: `Str..Spi` are indices `0..5`.
pub fn index_of(attribute: u8) -> Option<usize> {
    if attribute < STAT_COUNT as u8 {
        Some(usize::from(attribute))
    } else {
        None
    }
}

/// Formula 44: `applyCount * applyCount + 1`.
pub fn apply_cost(apply_count: i32) -> i32 {
    apply_count.saturating_mul(apply_count).saturating_add(1)
}

/// Formula 45: one extension for each application after the first.
pub fn extend_cost(extend_count: i32) -> i32 {
    if extend_count > 0 {
        EXTEND_NEED_COUNT
    } else {
        0
    }
}

/// `ExtendMaxStats(current, extensions)`.
pub fn extend_max_stats(current: i32, extensions: i32) -> i32 {
    (current + extensions * EXTEND_STEP).min(MAX_EXTEND)
}

/// `BlessUthstinRules.Pick(weight, next)`: weighted choice among positive weights; `Fai` when
/// every weight is zero.
pub fn pick_attribute(weight: &SkillAttributeWeight, next: &mut dyn FnMut(i32) -> i32) -> u8 {
    let entries = [
        (0u8, weight.str_weight),
        (1, weight.dex),
        (2, weight.sta),
        (3, weight.int_weight),
        (4, weight.spi),
    ];
    let total: i32 = entries
        .iter()
        .filter(|(_, w)| *w > 0)
        .map(|(_, w)| *w)
        .sum();
    if total <= 0 {
        return BLESS_UTHSTIN_NONE;
    }
    let roll = next(total);
    let mut acc = 0;
    for (attribute, w) in entries {
        if w > 0 {
            acc += w;
            if roll < acc {
                return attribute;
            }
        }
    }
    entries
        .iter()
        .rev()
        .find(|(_, w)| *w > 0)
        .map_or(BLESS_UTHSTIN_NONE, |(a, _)| *a)
}

/// `DistinctStats`: rise and drop must be two different real attributes.
pub fn distinct_stats(rise: u8, drop: u8) -> bool {
    rise != drop && rise != BLESS_UTHSTIN_NONE && drop != BLESS_UTHSTIN_NONE
}

/// `FloorAllows`: the dropped stat must not go below zero.
pub fn floor_allows(base_value: i32, applied_delta: i32, drop: i32) -> bool {
    base_value + applied_delta - drop >= 0
}

/// `CapAllows`: the positive applied sum plus the rise must not exceed the limit.
pub fn cap_allows(total_positive_applied: i32, rise: i32, max_stats: i32) -> bool {
    total_positive_applied + rise <= max_stats
}

fn positive_applied(state: &BlessUthstin) -> i32 {
    state.applied.iter().map(|v| (*v).max(0)).sum()
}

/// `CharacterBlessUthstin.TryOffer(descriptor, next, skillType)`.
pub fn try_offer(
    state: &mut BlessUthstin,
    descriptor: &BlessUthstinDynamic,
    skill_type: i32,
    next: &mut dyn FnMut(i32) -> i32,
) -> bool {
    let rise = pick_attribute(&descriptor.rise_weight, next);
    let drop = pick_attribute(&descriptor.drop_weight, next);
    if !distinct_stats(rise, drop) {
        return false;
    }
    let Some(drop_index) = index_of(drop) else {
        return false;
    };
    if !floor_allows(0, state.applied[drop_index], descriptor.drop) {
        return false;
    }
    if !cap_allows(
        positive_applied(state),
        descriptor.rise,
        BASE_MAX_STATS + state.extend_max_stats,
    ) {
        return false;
    }
    state.pending_rise = rise;
    state.pending_drop = drop;
    state.pending_rise_points = descriptor.rise;
    state.pending_drop_points = descriptor.drop;
    state.pending_skill_type = skill_type;
    true
}

fn send_apply(server: &GameServer, p: &PlayerRef, login: bool) {
    let state = p.data().bless_uthstin;
    let obj = WorldObject::from(p);
    broadcast(
        server,
        &obj,
        &SCBlessUthstinApplyStatsPacket {
            obj_id: p.obj_id,
            result: true,
            stats: state.applied,
            normal_apply_count: state.normal_apply_count,
            special_apply_count: state.special_apply_count,
            login,
        },
        true,
    );
}

/// `CharacterBlessUthstin.TryApply(apply)` (the pending offer applied without confirmation).
pub fn try_apply(server: &GameServer, p: &PlayerRef, apply: bool) -> bool {
    let (rise, drop, rise_points, drop_points) = {
        let mut c = p.data();
        let b = &mut c.bless_uthstin;
        let values = (
            b.pending_rise,
            b.pending_drop,
            b.pending_rise_points,
            b.pending_drop_points,
        );
        b.pending_rise = BLESS_UTHSTIN_NONE;
        b.pending_drop = BLESS_UTHSTIN_NONE;
        b.pending_rise_points = 0;
        b.pending_drop_points = 0;
        values
    };
    if !apply || !distinct_stats(rise, drop) {
        return false;
    }
    let (Some(rise_index), Some(drop_index)) = (index_of(rise), index_of(drop)) else {
        return false;
    };
    {
        let mut c = p.data();
        let b = &mut c.bless_uthstin;
        b.applied[rise_index] += rise_points;
        b.applied[drop_index] -= drop_points;
        b.normal_apply_count += 1;
    }
    send_apply(server, p, false);
    true
}

/// `CSBlessUthstinApplyStatsPacket` body (`TryConfirm` arguments).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlessUthstinConfirm {
    pub apply: bool,
    pub skill_type: i32,
    pub inc_stats_kind: i32,
    pub dec_stats_kind: i32,
    pub inc_stats_point: i32,
    pub dec_stats_point: i32,
}

/// `CharacterBlessUthstin.TryConfirm(apply, skillType, incStatsKind, decStatsKind,
/// incStatsPoint, decStatsPoint)`.
pub fn try_confirm(server: &GameServer, p: &PlayerRef, confirm: BlessUthstinConfirm) -> bool {
    let BlessUthstinConfirm {
        apply,
        skill_type,
        inc_stats_kind,
        dec_stats_kind,
        inc_stats_point,
        dec_stats_point,
    } = confirm;
    let rise = u8::try_from(inc_stats_kind).unwrap_or(BLESS_UTHSTIN_NONE);
    let drop = u8::try_from(dec_stats_kind).unwrap_or(BLESS_UTHSTIN_NONE);
    {
        let c = p.data();
        let b = &c.bless_uthstin;
        if apply
            && b.pending_rise != BLESS_UTHSTIN_NONE
            && (rise != b.pending_rise
                || drop != b.pending_drop
                || inc_stats_point != b.pending_rise_points
                || dec_stats_point != b.pending_drop_points
                || (b.pending_skill_type != 0 && skill_type != b.pending_skill_type))
        {
            return false;
        }
    }
    if !apply {
        let mut c = p.data();
        let b = &mut c.bless_uthstin;
        b.pending_rise = BLESS_UTHSTIN_NONE;
        b.pending_drop = BLESS_UTHSTIN_NONE;
        b.pending_rise_points = 0;
        b.pending_drop_points = 0;
        return true;
    }
    if !distinct_stats(rise, drop) {
        return false;
    }
    let (Some(rise_index), Some(drop_index)) = (index_of(rise), index_of(drop)) else {
        return false;
    };
    {
        let c = p.data();
        let b = &c.bless_uthstin;
        if !floor_allows(0, b.applied[drop_index], dec_stats_point)
            || !cap_allows(
                positive_applied(b),
                inc_stats_point,
                BASE_MAX_STATS + b.extend_max_stats,
            )
        {
            return false;
        }
    }
    {
        let mut c = p.data();
        let b = &mut c.bless_uthstin;
        b.applied[rise_index] += inc_stats_point;
        b.applied[drop_index] -= dec_stats_point;
        b.normal_apply_count += 1;
        b.pending_rise = BLESS_UTHSTIN_NONE;
        b.pending_drop = BLESS_UTHSTIN_NONE;
        b.pending_rise_points = 0;
        b.pending_drop_points = 0;
    }
    send_apply(server, p, false);
    true
}

/// `CharacterBlessUthstin.Consume(itemId, count, taskType)`: the bag only.
fn consume_bag(server: &GameServer, p: &PlayerRef, item_id: u32, count: i32, task: u8) -> bool {
    if count <= 0 {
        return false;
    }
    let inv = Inv::of(p);
    if !inv.check_items(slot_type::INVENTORY, item_id, count) {
        return false;
    }
    let mut txn = ItemTxn::begin(server);
    let used = inv
        .bag()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .consume_item(task, item_id, count, None, &mut txn.env);
    drop(txn);
    used == count
}

/// `CharacterBlessUthstin.Reset()`.
pub fn reset(state: &mut BlessUthstin) {
    *state = BlessUthstin::default();
}

/// `CharacterBlessUthstin.TryUseInit()`.
pub fn try_use_init(server: &GameServer, p: &PlayerRef) -> bool {
    if !consume_bag(
        server,
        p,
        INIT_ITEM_ID,
        1,
        task_type::BLESS_UTHSTIN_INIT_STATS,
    ) {
        return false;
    }
    {
        let mut c = p.data();
        reset(&mut c.bless_uthstin);
    }
    p.send(SCBlessUthstinInitStatsPacket {
        obj_id: p.obj_id,
        result: true,
    });
    send_apply(server, p, false);
    true
}

/// `CharacterBlessUthstin.TryExtend()`: the state-only extension check/step.
pub fn try_extend(state: &mut BlessUthstin) -> bool {
    if state.extend_max_stats >= MAX_EXTEND {
        return false;
    }
    state.extend_max_stats = extend_max_stats(state.extend_max_stats, 1);
    state.apply_extend_count += 1;
    true
}

/// `CharacterBlessUthstin.TryUseExtend()`.
pub fn try_use_extend(server: &GameServer, p: &PlayerRef) -> bool {
    let count = extend_cost(p.data().bless_uthstin.apply_extend_count);
    if !consume_bag(server, p, EXTEND_ITEM_ID, count, task_type::ABILITY_CHANGE) {
        return false;
    }
    let (extend_max_stats, apply_extend_count) = {
        let mut c = p.data();
        if !try_extend(&mut c.bless_uthstin) {
            return false;
        }
        (
            c.bless_uthstin.extend_max_stats,
            c.bless_uthstin.apply_extend_count,
        )
    };
    let obj = WorldObject::from(p);
    broadcast(
        server,
        &obj,
        &SCBlessUthstinExtendMaxStatsPacket {
            obj_id: p.obj_id,
            result: true,
            extend_max_stats,
            apply_extend_count,
        },
        true,
    );
    true
}

/// `CharacterBlessUthstin.LoadDescriptor(itemTemplateId, out skillId)`: the item's
/// `use_skill_id` selects the `bless_uthstin` dynamic effect row.
pub fn load_descriptor(
    server: &GameServer,
    item_template_id: u32,
) -> Option<(BlessUthstinDynamic, i32)> {
    let template = server.game_data.items.template(item_template_id)?;
    let skill_id = template.use_skill_id;
    let descriptor = server
        .game_data
        .skills
        .dynamic_effects
        .bless_uthstins
        .get(&skill_id)?;
    if !descriptor.effect.contains("bless_uthstin") {
        return None;
    }
    Some((descriptor.clone(), i32::try_from(skill_id).unwrap_or(0)))
}

/// `CharacterBlessUthstin.TryUseApplyItem(itemInstanceId)`.
pub fn try_use_apply_item(server: &GameServer, p: &PlayerRef, item_instance_id: u64) -> bool {
    let Some(item) = server.items.item_by_id(item_instance_id) else {
        return false;
    };
    if item.template_id != APPLY_ITEM_ID {
        return false;
    }
    let Some((descriptor, skill_type)) = load_descriptor(server, APPLY_ITEM_ID) else {
        return false;
    };
    let cost = apply_cost(p.data().bless_uthstin.normal_apply_count);
    if !consume_bag(server, p, APPLY_ITEM_ID, 1, task_type::ABILITY_CHANGE) {
        return false;
    }
    if cost > 0 {
        let mut txn = ItemTxn::begin(server);
        let paid = inventory::change_money(
            &mut txn.out(),
            p,
            slot_type::INVENTORY,
            slot_type::NONE,
            cost,
            task_type::ABILITY_CHANGE,
        );
        drop(txn);
        if !paid {
            return false;
        }
    }
    let offered = {
        let mut rng = rand::thread_rng();
        let mut next = |count: i32| rng.gen_range(0..count.max(1));
        let mut c = p.data();
        try_offer(&mut c.bless_uthstin, &descriptor, skill_type, &mut next)
    };
    if !offered {
        return false;
    }
    let state = p.data().bless_uthstin;
    p.send(SCBlessUthstinConsumeApplyStatsPacket {
        obj_id: p.obj_id,
        result: true,
        skill_type: state.pending_skill_type,
        inc_stats_kind: i32::from(state.pending_rise),
        dec_stats_kind: i32::from(state.pending_drop),
        inc_stats_points: state.pending_rise_points,
        dec_stats_points: state.pending_drop_points,
    });
    true
}

/// `CSUseBlessUthstinInitStatsPacket` (0x07F, empty body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSUseBlessUthstinInitStatsPacket;

impl ClientPacket for CSUseBlessUthstinInitStatsPacket {
    const NAME: &'static str = "CSUseBlessUthstinInitStatsPacket";

    fn read(_s: &mut PacketStream) -> Result<Self> {
        Ok(Self)
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_use_init(server, &p);
                }
            }
            Ok(())
        })
    }
}

/// `CSUseBlessUthstinExtendMaxStatsPacket` (0x17D, empty body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSUseBlessUthstinExtendMaxStatsPacket;

impl ClientPacket for CSUseBlessUthstinExtendMaxStatsPacket {
    const NAME: &'static str = "CSUseBlessUthstinExtendMaxStatsPacket";

    fn read(_s: &mut PacketStream) -> Result<Self> {
        Ok(Self)
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_use_extend(server, &p);
                }
            }
            Ok(())
        })
    }
}

/// `CSBlessUthstinUseApplyStatsItemPacket` (0x1A0): `u64 itemInstanceId` + five ignored bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSBlessUthstinUseApplyStatsItemPacket {
    pub item_instance_id: u64,
}

impl ClientPacket for CSBlessUthstinUseApplyStatsItemPacket {
    const NAME: &'static str = "CSBlessUthstinUseApplyStatsItemPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let item_instance_id = s.read_u64()?;
        for _ in 0..5 {
            s.read_u8()?;
        }
        Ok(Self { item_instance_id })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_use_apply_item(server, &p, self.item_instance_id);
                }
            }
            Ok(())
        })
    }
}

/// `CSBlessUthstinApplyStatsPacket` (0x0E1): `bool apply, i32 skillType, i32 incStatsKind,
/// i32 decStatsKind, i32 incStatsPoint, i32 decStatsPoint` + two ignored u32 fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSBlessUthstinApplyStatsPacket {
    pub apply: bool,
    pub skill_type: i32,
    pub inc_stats_kind: i32,
    pub dec_stats_kind: i32,
    pub inc_stats_point: i32,
    pub dec_stats_point: i32,
}

impl ClientPacket for CSBlessUthstinApplyStatsPacket {
    const NAME: &'static str = "CSBlessUthstinApplyStatsPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let apply = s.read_bool()?;
        let skill_type = s.read_i32()?;
        let inc_stats_kind = s.read_i32()?;
        let dec_stats_kind = s.read_i32()?;
        let inc_stats_point = s.read_i32()?;
        let dec_stats_point = s.read_i32()?;
        s.read_i32()?;
        s.read_i32()?;
        Ok(Self {
            apply,
            skill_type,
            inc_stats_kind,
            dec_stats_kind,
            inc_stats_point,
            dec_stats_point,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_confirm(
                        server,
                        &p,
                        BlessUthstinConfirm {
                            apply: self.apply,
                            skill_type: self.skill_type,
                            inc_stats_kind: self.inc_stats_kind,
                            dec_stats_kind: self.dec_stats_kind,
                            inc_stats_point: self.inc_stats_point,
                            dec_stats_point: self.dec_stats_point,
                        },
                    );
                }
            }
            Ok(())
        })
    }
}

pub fn register(reg: &mut crate::net::registry::PacketRegistry) {
    reg.register::<CSUseBlessUthstinInitStatsPacket>(
        LEVEL_ENCRYPTED,
        cs::CSUseBlessUthstinInitStatsPacket,
    );
    reg.register::<CSUseBlessUthstinExtendMaxStatsPacket>(
        LEVEL_ENCRYPTED,
        cs::CSUseBlessUthstinExtendMaxStatsPacket,
    );
    reg.register::<CSBlessUthstinUseApplyStatsItemPacket>(
        LEVEL_ENCRYPTED,
        cs::CSBlessUthstinUseApplyStatsItemPacket,
    );
    reg.register::<CSBlessUthstinApplyStatsPacket>(
        LEVEL_ENCRYPTED,
        cs::CSBlessUthstinApplyStatsPacket,
    );
}
