//! Body builders for the packets whose C# `Write` reads a live unit:
//! `SCCharacterStatePacket`, `SCUnitStatePacket` (every `BaseUnitType`) and
//! `SCCreateCharacterResponsePacket`.
//!
//! The character branch of `SCUnitStatePacket` is [`unit_state`]; the other kinds go through
//! [`write_net_unit`] with a [`NetUnitSpec`] describing their kind-specific fields (built by
//! [`npc_unit_state`], [`slave_unit_state`], ...).

use aaemu_commons::{Marshal, PacketStream};

use crate::data::skills::BuffKind;
use crate::data::GameData;
use crate::models::buff::{Buff, Buffs};
use crate::models::character::Character;
use crate::models::house::House;
use crate::models::item::{Item, ItemClass};
use crate::models::mate::Mate;
use crate::models::npc::Npc;
use crate::models::shipyard::Shipyard;
use crate::models::slave::Slave;
use crate::models::transfer::Transfer;
use crate::models::unit::{BaseUnitType, ModelPostureType, UnitBase, UnitData};
use crate::models::unit_model::UnitCustomModelType;
use crate::packets::world::{
    SCCharacterStatePacket, SCCreateCharacterResponsePacket, SCEditCharacterResponsePacket,
    SCUnitStatePacket,
};

/// `BaseUnitType.Character`.
const BASE_UNIT_TYPE_CHARACTER: u8 = 0;
/// `AttachPointKind.System`.
const ATTACH_POINT_SYSTEM: u8 = 255;
/// `FactionsEnum.Fish`: NPCs of this faction hide their owner name.
const FISH_FACTION: u32 = 172;

/// `SCCharacterStatePacket(character)`.
pub fn character_state(c: &Character, now_ms: i64) -> SCCharacterStatePacket {
    let mut s = PacketStream::new();
    s.write_u32(c.unit.transform.instance_id) // instanceId (iid)
        .write_u16(16) // Guid: Write(byte[], appendSize: true)
        .write_raw(&c.guid)
        .write_i32(0); // rwd
    c.write(&mut s);
    // angles
    s.write_raw(&[
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xDB, 0xFB, 0x17, 0xC0,
    ]);
    let penaltied_exp = c.last_exp_loss.max(c.recoverable_exp);
    s.write_i32(c.experience)
        .write_u32(c.heir_exp)
        .write_i32(c.recoverable_exp)
        .write_i32(penaltied_exp)
        .write_u32(c.return_district_id)
        .write_u32(c.return_district_id)
        .write_u32(c.resurrection_district_id);
    for i in 0..13u8 {
        let exp = if i == 0 {
            0
        } else {
            c.abilities
                .abilities
                .iter()
                .find(|a| a.id == i)
                .map_or(0, |a| a.exp)
        };
        s.write_i32(exp); // abilityExp
    }
    let mail = &c.unread_mail;
    s.write_i32(mail.total_sent)
        .write_i32(mail.total_received)
        .write_i32(mail.total_mia_received)
        .write_i32(mail.total_commercial_received)
        .write_i32(mail.unread_received)
        .write_i32(mail.unread_mia_received)
        .write_i32(mail.unread_commercial_received)
        .write_u8(c.num_inventory_slots)
        .write_i16(c.num_bank_slots)
        .write_i64(c.money)
        .write_i64(c.money2)
        .write_i64(0) // moneyAmount
        .write_i64(0) // moneyAmount
        .write_bool(c.auto_use_aa_point)
        .write_i32(0) // juryPoint
        .write_i32(0) // jailSeconds
        .write_i64(0) // bountyMoney
        .write_i64(0) // bountyTime
        .write_i32(0) // reportedNo
        .write_i32(0) // suspectedNo
        .write_i32(0) // totalPlayTime
        .write_i64(now_ms.div_euclid(1000)) // createdTime: DateTime.UtcNow
        .write_u8(c.expanded_expert)
        .write_i64(0) // nationJoinTime
        .write_u8(0) // remainBotCheckCnt
        .write_i16(0); // failedBotCheckAccumCnt
    for _ in 0..8 {
        s.write_i64(0); // instantTime
    }
    s.write_u32(c.daily_leadership_point)
        .write_i64(c.last_daily_leadership_point_time)
        .write_i32(0) // totalReportBadUser
        .write_u8(0); // usableAbilSetSlotCount

    // `WriteHighAbilityInfos`.
    let heir_exp = c.heir_exp;
    for kind in 0..2u8 {
        for ability in 0..13u8 {
            let active = kind == 1
                && ability > 0
                && (c.high_ability1 == ability
                    || c.high_ability2 == ability
                    || c.high_ability3 == ability);
            let order = if active {
                c.abilities
                    .abilities
                    .iter()
                    .find(|a| a.id == ability)
                    .map_or(0, |a| a.order.wrapping_add(1))
            } else {
                0
            };
            s.write_bool(active)
                .write_u8(order)
                .write_u8(0)
                .write_u32(heir_exp);
        }
    }
    c.bless_uthstin.write_stats(&mut s);
    SCCharacterStatePacket {
        body: s.into_bytes(),
    }
}

/// `SCCreateCharacterResponsePacket(character)`.
pub fn create_character_response(c: &Character) -> SCCreateCharacterResponsePacket {
    let mut s = PacketStream::new();
    c.write(&mut s);
    SCCreateCharacterResponsePacket {
        body: s.into_bytes(),
    }
}

/// `SCEditCharacterResponsePacket(character)`: the same character-info block as
/// `SCCreateCharacterResponsePacket` (1.2 client serializer `FUN_397ab170` -> `FUN_39620030`,
/// read by `FUN_391eb910`), with the 0x03a opcode.
pub fn edit_character_response(c: &Character) -> SCEditCharacterResponsePacket {
    let mut s = PacketStream::new();
    c.write(&mut s);
    SCEditCharacterResponsePacket {
        body: s.into_bytes(),
    }
}

/// `SCUnitStatePacket(character).Write`. Exceptions inside the C# `Write` are caught by
/// `PacketStream.Write(PacketMarshaler)` and the packet is sent truncated at that point: this
/// happens when the character has no visual options / `Stp` yet, or for a buff of an unknown
/// kind; the same truncation is reproduced here.
pub fn unit_state(c: &Character, now_ms: i64) -> SCUnitStatePacket {
    let mut s = PacketStream::new();
    write_unit_state(c, now_ms, &mut s);
    SCUnitStatePacket {
        body: s.into_bytes(),
    }
}

fn write_unit_state(c: &Character, now_ms: i64, s: &mut PacketStream) {
    s.write_bc(c.obj_id)
        .write_str(&c.unit.name)
        .write_u8(BASE_UNIT_TYPE_CHARACTER)
        .write_u32(c.id) // type(id)
        .write_i64(0) // v
        .write_str(""); // owner name (no owner)
    let t = c.unit.transform;
    s.write_position(t.x, t.y, t.z)
        .write_f32(c.unit.scale)
        .write_u8(c.unit.level)
        .write_u8(c.unit.heir_level)
        .write_u8(0);
    for _ in 0..4 {
        s.write_i8(-1);
    }
    s.write_u32(c.unit.model_id);

    // Inventory_Equip3 (Character): validFlags, full items, packed ItemFlags.
    let slots = c.inventory.equipment_slots();
    let mut valid_flags: u32 = 0;
    for (index, item) in slots.iter().enumerate() {
        if item.is_some() {
            valid_flags |= 1u32.wrapping_shl(index as u32);
        }
    }
    s.write_u32(valid_flags);
    for item in slots.iter().flatten() {
        item.write(s);
    }
    let mut item_flags: i32 = 0;
    for (index, item) in slots.iter().flatten().enumerate() {
        item_flags |= i32::from(item.flags).wrapping_shl(index as u32);
    }
    s.write_i32(item_flags);

    c.unit.model_params.write(s);
    s.write_bc(0)
        .write_i32(c.unit.hp.wrapping_mul(100)) // preciseHealth
        .write_i32(c.unit.mp.wrapping_mul(100)); // preciseMana

    // AttachPoint1.
    s.write_u8(ATTACH_POINT_SYSTEM);
    // AttachPoint2: `Bonding` (BondDoodad.Write) or System.
    match &c.bonding {
        Some(b) => b.write(s),
        None => {
            s.write_u8(ATTACH_POINT_SYSTEM);
        }
    }
    // Unit.ModelPosture: Character -> None.
    write_model_posture(
        s,
        ModelPostureType::None,
        c.unit.has_loot_left,
        0,
        true,
        None,
    );
    s.write_u8(c.unit.active_weapon);

    // Skills block.
    s.write_u8(c.skills.skills.len() as u8)
        .write_u8(c.skills.passive_buffs.len() as u8)
        .write_i32(c.unit.high_ability_rsc);
    let skill_ids: Vec<i64> = c.skills.skills.iter().map(|sk| i64::from(sk.id)).collect();
    s.write_pisc_w(&skill_ids);
    let passive_ids: Vec<i64> = c
        .skills
        .passive_buffs
        .iter()
        .map(|&b| i64::from(b))
        .collect();
    s.write_pisc_w(&passive_ids);

    // Rotation: Character -> roll/pitch/yaw sbytes.
    let (roll, pitch, yaw) = t.roll_pitch_yaw_sbytes();
    s.write_i8(roll).write_i8(pitch).write_i8(yaw);
    s.write_u8(c.race_gender());

    // PISC: appellation; faction/guild; PvP honor/kills.
    s.write_pisc(&[0, 0, i64::from(c.appellations.active), 0]);
    s.write_pisc(&[
        i64::from(c.unit.faction_id),
        i64::from(c.unit.expedition_id),
        0,
        0,
    ]);
    s.write_pisc(&[
        i64::from(c.honor_gained_in_combat),
        i64::from(c.hostile_faction_kills),
        0,
        0,
    ]);

    // Flags: bit5 invisible, bit9 in battle, bit13 idle.
    let mut flags = 0u16;
    if c.unit.invisible {
        flags |= 1 << 5;
    }
    if c.unit.is_in_battle {
        flags |= 1 << 9;
    }
    if c.unit.idle_status {
        flags |= 1 << 13;
    }
    s.write_u16(flags);

    // Abilities (first pass).
    let actives = c.active_abilities();
    for a in &c.abilities.abilities {
        s.write_i32(a.exp).write_u8(a.order);
    }
    s.write_u8(actives.len() as u8);
    for a in actives {
        s.write_u8(a);
    }
    // Abilities (second pass) + high-ability active counts.
    for a in &c.abilities.abilities {
        s.write_i32(a.exp).write_u8(a.order).write_bool(false);
    }
    s.write_u8(0).write_u8(0); // nHighActive, nActive
    s.write_bc(0);
    s.write_u8(0); // camp
    for b in [30u8, 60, 50, 0, 40, 100] {
        s.write_u8(b); // Stp
    }
    s.write_u8(7); // flags
    let Some(()) = c
        .visual_options
        .as_ref()
        .and_then(|v| v.write_with_flag(s, 0x20))
    else {
        tracing::error!(
            "Error writing PacketMarshaler: SCUnitStatePacket (no visual options / Stp)"
        );
        return;
    };
    s.write_i32(2); // premium
    c.bless_uthstin.write_stats(s);
    s.write_pisc(&[0, 0, 0, 0]);
    s.write_pisc(&[0, 0]);
    s.write_u8(0); // accountPrivilege

    write_buffs(s, &c.unit.buffs, &[], now_ms);
}

/// Write the good / bad / hidden buff lists of `SCUnitStatePacket` (`GetAllBuffs(false)`),
/// filtering out buff ids matching resolved NPC passive buff templates. Returns `false` when a
/// buff of an unknown kind truncates the packet like the C# exception.
fn write_buffs(s: &mut PacketStream, buffs: &Buffs, filter: &[u32], now_ms: i64) -> bool {
    let (mut good, mut bad, mut hidden) = match buffs.all_buffs(false) {
        Ok(v) => v,
        Err(kind) => {
            tracing::error!(
                "Error writing PacketMarshaler: SCUnitStatePacket (buff kind {kind}, {:?})",
                BuffKind::Other(kind)
            );
            return false;
        }
    };
    if !filter.is_empty() {
        let keep = |b: &&Buff| !filter.contains(&b.template.id);
        good.retain(keep);
        bad.retain(keep);
        hidden.retain(keep);
    }
    for list in [good, bad, hidden] {
        s.write_u8(list.len() as u8);
        for b in list {
            b.write_net(s, now_ms);
        }
    }
    true
}

/// The `BaseUnitType`-specific header of `NetUnit` (after the type byte).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NetUnitHeader {
    Npc {
        template_id: u32,
        owner_id: u32,
    },
    Slave {
        id: u32,
        tl_id: u16,
        template_id: u32,
        summoner_id: u32,
    },
    Housing {
        tl_id: u16,
        template_id: u32,
        build_step: i16,
    },
    Transfer {
        tl_id: u16,
        template_id: u32,
    },
    Mate {
        tl_id: u16,
        template_id: u32,
        owner_id: u32,
    },
    Shipyard {
        id: u64,
        template_id: u32,
    },
}

impl NetUnitHeader {
    fn base_unit_type(&self) -> BaseUnitType {
        match self {
            NetUnitHeader::Npc { .. } => BaseUnitType::Npc,
            NetUnitHeader::Slave { .. } => BaseUnitType::Slave,
            NetUnitHeader::Housing { .. } => BaseUnitType::Housing,
            NetUnitHeader::Transfer { .. } => BaseUnitType::Transfer,
            NetUnitHeader::Mate { .. } => BaseUnitType::Mate,
            NetUnitHeader::Shipyard { .. } => BaseUnitType::Shipyard,
        }
    }
}

/// `AttachPoint1` of `SCUnitStatePacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachPoint1 {
    /// `(byte)AttachPointKind.System`.
    System,
    /// Slave: `AttachPointId` (sbyte) + `OwnerObjId` (bc) when attached.
    Slave { point: i8, owner_obj_id: u32 },
    /// Transfer: `AttachPointId` + `BondingObjId` (bc) unless `BondingObjId == 0`.
    Transfer { point: u8, bonding_obj_id: u32 },
}

/// Everything `SCUnitStatePacket.Write` reads from a non-character unit besides [`UnitBase`].
#[derive(Debug, Clone)]
pub struct NetUnitSpec<'a> {
    pub header: NetUnitHeader,
    pub equipment: &'a [Option<Item>],
    pub attach1: AttachPoint1,
    /// Slave `BondingObjId` (AttachPoint2); 0 for the other kinds.
    pub bonding_obj_id: u32,
    pub hide_spawn_effect: bool,
    pub posture: ModelPostureType,
    /// Stored turret aim for `ModelPostureType::TurretState` (late viewers read it in
    /// `SCUnitState`; `None` writes 0/0 as the other unit kinds do).
    pub turret: Option<(f32, f32)>,
    /// `Npc.AnimActionId` (`Unit.ModelPosture` animation override).
    pub anim_action_id: u32,
    /// `Unit.ModelPosture` `activateAnimation`.
    pub activate_animation: bool,
    pub race_gender: u8,
    /// `Npc.SpawnerId` for the first PISC group.
    pub spawner_id: u32,
    /// Learned skill ids (Npc: base skill + template skills).
    pub skills: Vec<u32>,
    /// Passive buff ids written in the skills block.
    pub passive_buff_ids: Vec<u32>,
    pub high_ability_rsc: i32,
    /// Resolved NPC passive-buff template ids removed from the NetBuff lists.
    pub net_buff_filter: Vec<u32>,
    /// `ShouldHideOwnerName`: NPC of the Fish faction hides its owner name.
    pub hide_owner_name: bool,
    /// Non-empty override for the `NetUnit` name field (C# sends `""` for NPCs so the
    /// client looks up its own localization). Used only for NPC templates whose localized
    /// name is a `"DO NOT TRANSLATE"` marker the client cannot resolve; a single space
    /// suppresses the broken `"<id> DO NOT TRANSLATE"` name tag.
    pub name_override: Option<&'a str>,
}

/// `Inventory_Equip3(stream, unit)` for the non-character `BaseUnitType`s.
fn write_inventory_equip(
    s: &mut PacketStream,
    unit: &mut UnitBase,
    equipment: &[Option<Item>],
    kind: BaseUnitType,
) {
    let valid_flags = || {
        let mut flags: u32 = 0;
        for (index, item) in equipment.iter().enumerate() {
            if item.is_some() {
                flags |= 1u32.wrapping_shl(index as u32);
            }
        }
        flags
    };
    match kind {
        BaseUnitType::Npc => {
            let flags = valid_flags();
            s.write_u32(flags);
            if flags == 0 || (flags as i32) <= 0 {
                // `ModelParams.SetType(Skin)`: no body and no face.
                unit.model_params.kind = UnitCustomModelType::SKIN;
                return;
            }
            for (i, slot) in equipment.iter().enumerate() {
                let Some(item) = slot else {
                    continue;
                };
                if item.class == ItemClass::BodyPart {
                    s.write_u32(item.template_id);
                } else if i == 27 {
                    item.write(s);
                } else {
                    s.write_u32(item.template_id).write_i64(0).write_u8(0);
                }
            }
        }
        BaseUnitType::Housing | BaseUnitType::Mate | BaseUnitType::Slave => {
            s.write_u32(valid_flags());
            for item in equipment.iter().flatten() {
                item.write(s);
            }
        }
        _ => {
            // Transfer / Shipyard: validFlags only.
            s.write_u32(0);
        }
    }
}

/// `Unit.ModelPosture(stream, unit, animActionId, activateAnimation)`.
pub fn write_model_posture(
    s: &mut PacketStream,
    posture: ModelPostureType,
    has_loot_left: bool,
    anim_action_id: u32,
    activate_animation: bool,
    turret: Option<(f32, f32)>,
) {
    s.write_u8(posture as u8).write_bool(has_loot_left);
    match posture {
        ModelPostureType::HouseState => {
            s.write_u8(0xFF); // door/window flags packed in 3.5
        }
        ModelPostureType::ActorModelState => {
            s.write_u32(anim_action_id).write_bool(activate_animation);
        }
        ModelPostureType::FarmfieldState => {
            s.write_u32(0).write_f32(0.0).write_i32(0).write_u8(0);
        }
        ModelPostureType::TurretState => {
            let (pitch, yaw) = turret.unwrap_or((0.0, 0.0));
            s.write_f32(pitch).write_f32(yaw);
        }
        ModelPostureType::None => {}
    }
}

/// `SCUnitStatePacket(unit).Write` for every `BaseUnitType` but `Character`.
/// `owner_name` = `NameManager.GetCharacterName(OwnerId) ?? ""` (only read when
/// `OwnerId > 0` and not hidden).
pub fn write_net_unit(
    s: &mut PacketStream,
    obj_id: u32,
    unit: &mut UnitBase,
    spec: &NetUnitSpec<'_>,
    owner_name: &str,
    now_ms: i64,
) {
    let kind = spec.header.base_unit_type();
    s.write_bc(obj_id);
    if kind == BaseUnitType::Npc {
        s.write_str(spec.name_override.unwrap_or(""));
    } else {
        s.write_str(&unit.name);
    }
    s.write_u8(kind as u8);
    match spec.header {
        NetUnitHeader::Npc {
            template_id,
            owner_id,
        } => {
            s.write_bc(obj_id)
                .write_u32(template_id)
                .write_u32(owner_id)
                .write_u8(0); // clientDriven
        }
        NetUnitHeader::Slave {
            id,
            tl_id,
            template_id,
            summoner_id,
        } => {
            s.write_u32(id)
                .write_u16(tl_id)
                .write_u32(template_id)
                .write_u32(summoner_id);
        }
        NetUnitHeader::Housing {
            tl_id,
            template_id,
            build_step,
        } => {
            s.write_u16(tl_id)
                .write_u32(template_id)
                .write_i16(build_step);
        }
        NetUnitHeader::Transfer { tl_id, template_id } => {
            s.write_u16(tl_id).write_u32(template_id);
        }
        NetUnitHeader::Mate {
            tl_id,
            template_id,
            owner_id,
        } => {
            s.write_u16(tl_id)
                .write_u32(template_id)
                .write_u32(owner_id);
        }
        NetUnitHeader::Shipyard { id, template_id } => {
            s.write_u64(id).write_u32(template_id);
        }
    }
    if unit.owner_id > 0 && !spec.hide_owner_name {
        s.write_str(owner_name);
    } else {
        s.write_str("");
    }

    let t = unit.transform;
    s.write_position(t.x, t.y, t.z)
        .write_f32(unit.scale)
        .write_u8(unit.level)
        .write_u8(unit.heir_level)
        .write_u8(0);
    for _ in 0..4 {
        s.write_i8(-1);
    }
    s.write_u32(unit.model_id);

    write_inventory_equip(s, unit, spec.equipment, kind);
    unit.model_params.write(s);
    s.write_bc(0)
        .write_i32(unit.hp.wrapping_mul(100)) // preciseHealth
        .write_i32(unit.mp.wrapping_mul(100)); // preciseMana

    match spec.attach1 {
        AttachPoint1::System => {
            s.write_u8(ATTACH_POINT_SYSTEM);
        }
        AttachPoint1::Slave {
            point,
            owner_obj_id,
        } => {
            s.write_i8(point);
            if point > -1 {
                s.write_bc(owner_obj_id);
            }
        }
        AttachPoint1::Transfer {
            point,
            bonding_obj_id,
        } => {
            if bonding_obj_id != 0 {
                s.write_u8(point).write_bc(bonding_obj_id);
            } else {
                s.write_u8(ATTACH_POINT_SYSTEM);
            }
        }
    }

    // AttachPoint2.
    if kind == BaseUnitType::Slave && spec.bonding_obj_id > 0 {
        s.write_bc(spec.bonding_obj_id)
            .write_i32(0) // space
            .write_i32(0) // spot
            .write_i32(0); // type
    } else {
        s.write_u8(ATTACH_POINT_SYSTEM);
    }

    write_model_posture(
        s,
        spec.posture,
        unit.has_loot_left,
        spec.anim_action_id,
        spec.activate_animation,
        spec.turret,
    );
    s.write_u8(unit.active_weapon);

    // Skills block.
    match kind {
        BaseUnitType::Npc => {
            s.write_u8(spec.skills.len() as u8)
                .write_u8(spec.passive_buff_ids.len() as u8)
                .write_i32(spec.high_ability_rsc);
            let ids: Vec<i64> = spec.skills.iter().map(|&v| i64::from(v)).collect();
            s.write_pisc_w(&ids);
            let passives: Vec<i64> = spec
                .passive_buff_ids
                .iter()
                .map(|&v| i64::from(v))
                .collect();
            s.write_pisc_w(&passives);
        }
        BaseUnitType::Slave => {
            s.write_u8(0)
                .write_u8(spec.passive_buff_ids.len() as u8)
                .write_i32(spec.high_ability_rsc);
            let passives: Vec<i64> = spec
                .passive_buff_ids
                .iter()
                .map(|&v| i64::from(v))
                .collect();
            s.write_pisc_w(&passives);
        }
        _ => {
            s.write_u8(0).write_u8(0).write_i32(0);
        }
    }

    // Rotation.
    if kind == BaseUnitType::Housing {
        s.write_f32(t.rot_z);
    } else {
        let (roll, pitch, yaw) = t.roll_pitch_yaw_sbytes();
        s.write_i8(roll).write_i8(pitch).write_i8(yaw);
    }
    s.write_u8(spec.race_gender);

    // PISC groups.
    if kind == BaseUnitType::Npc {
        s.write_pisc(&[0, i64::from(spec.spawner_id), 0, 0]);
        s.write_pisc(&[
            i64::from(unit.faction_id),
            i64::from(unit.expedition_id),
            0,
            0,
        ]);
        s.write_pisc(&[0, 0, 0, 0]);
    } else {
        s.write_pisc(&[0, 0, 0, 0]);
        s.write_pisc(&[
            i64::from(unit.faction_id),
            i64::from(unit.expedition_id),
            0,
            0,
        ]);
        s.write_pisc(&[0, 0, 0, 0]);
    }

    let flags: u16 = match kind {
        BaseUnitType::Npc => 8192,
        BaseUnitType::Slave => {
            if spec.hide_spawn_effect {
                0
            } else {
                0x800
            }
        }
        BaseUnitType::Housing => 0x2000,
        _ => 0,
    };
    s.write_u16(flags);

    write_buffs(s, &unit.buffs, &spec.net_buff_filter, now_ms);
}

fn net_unit_packet(
    obj_id: u32,
    unit: &mut UnitBase,
    spec: &NetUnitSpec<'_>,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let mut s = PacketStream::new();
    write_net_unit(&mut s, obj_id, unit, spec, owner_name, now_ms);
    SCUnitStatePacket {
        body: s.into_bytes(),
    }
}

/// `SCUnitStatePacket(npc)`.
pub fn npc_unit_state(
    obj_id: u32,
    npc: &mut Npc,
    data: &GameData,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let template = data.systems.npcs.npc.template(npc.unit.template_id);
    let mut skills = Vec::new();
    let mut passive_buff_ids = Vec::new();
    let mut net_buff_filter = Vec::new();
    let mut hide_owner_name = false;
    if let Some(t) = template {
        if t.base_skill_id > 0 {
            skills.push(t.base_skill_id as u32);
        }
        for (_, list) in &t.skills {
            for sk in list {
                skills.push(sk.skill_id);
            }
        }
        passive_buff_ids.extend(t.passive_buffs.iter().map(|b| b.passive_buff_id));
        for b in &t.passive_buffs {
            if let Some(pb) = data.skills.passive_buff(b.passive_buff_id) {
                if pb.buff_id > 0 {
                    net_buff_filter.push(pb.buff_id);
                }
            }
        }
        hide_owner_name = t.faction_id == FISH_FACTION;
    }
    let equipment = std::mem::take(&mut npc.equipment);
    let spec = NetUnitSpec {
        header: NetUnitHeader::Npc {
            template_id: npc.unit.template_id,
            owner_id: npc.unit.owner_id,
        },
        equipment: &equipment,
        attach1: AttachPoint1::System,
        bonding_obj_id: 0,
        hide_spawn_effect: false,
        posture: npc.model_posture_type(),
        turret: None,
        anim_action_id: npc.anim_action_id,
        activate_animation: true,
        race_gender: npc.race_gender(),
        spawner_id: npc.spawner_id,
        skills,
        passive_buff_ids,
        high_ability_rsc: npc.unit.high_ability_rsc,
        net_buff_filter,
        hide_owner_name,
        name_override: data
            .systems
            .npcs
            .npc
            .has_untranslated_name(npc.unit.template_id)
            .then_some(" "),
    };
    let p = net_unit_packet(obj_id, &mut npc.unit, &spec, owner_name, now_ms);
    npc.equipment = equipment;
    p
}

/// `SCUnitStatePacket(slave)`.
pub fn slave_unit_state(
    obj_id: u32,
    slave: &mut Slave,
    data: &GameData,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let passive_buff_ids = data
        .systems
        .vehicles
        .slave_template(slave.unit.template_id)
        .map(|t| t.passive_buffs.clone())
        .unwrap_or_default();
    // `Slave.ModelPostureType => ModelPostureType.TurretState` for every slave (3.5 C#).
    let posture = slave.model_posture_type();
    let equipment = std::mem::take(&mut slave.equipment);
    let spec = NetUnitSpec {
        header: NetUnitHeader::Slave {
            id: slave.id,
            tl_id: slave.unit.tl_id,
            template_id: slave.unit.template_id,
            summoner_id: slave.summoner_id,
        },
        equipment: &equipment,
        attach1: AttachPoint1::Slave {
            point: slave.attach_point_id,
            owner_obj_id: slave.owner_obj_id,
        },
        bonding_obj_id: slave.bonding_obj_id,
        hide_spawn_effect: slave.hide_spawn_effect,
        posture,
        turret: (posture == ModelPostureType::TurretState)
            .then_some((slave.turret_pitch, slave.turret_yaw)),
        anim_action_id: 0,
        activate_animation: true,
        race_gender: slave.race_gender(),
        spawner_id: 0,
        skills: Vec::new(),
        passive_buff_ids,
        high_ability_rsc: slave.unit.high_ability_rsc,
        net_buff_filter: Vec::new(),
        hide_owner_name: false,
        name_override: None,
    };
    let p = net_unit_packet(obj_id, &mut slave.unit, &spec, owner_name, now_ms);
    slave.equipment = equipment;
    p
}

/// `SCUnitStatePacket(house)`.
pub fn house_unit_state(
    obj_id: u32,
    house: &mut House,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let equipment = std::mem::take(&mut house.equipment);
    let spec = NetUnitSpec {
        header: NetUnitHeader::Housing {
            tl_id: house.unit.tl_id,
            template_id: house.unit.template_id,
            build_step: house.net_build_step(),
        },
        equipment: &equipment,
        attach1: AttachPoint1::System,
        bonding_obj_id: 0,
        hide_spawn_effect: false,
        posture: house.model_posture_type(),
        turret: None,
        anim_action_id: 0,
        activate_animation: true,
        race_gender: house.race_gender(),
        spawner_id: 0,
        skills: Vec::new(),
        passive_buff_ids: Vec::new(),
        high_ability_rsc: house.unit.high_ability_rsc,
        net_buff_filter: Vec::new(),
        hide_owner_name: false,
        name_override: None,
    };
    let p = net_unit_packet(obj_id, &mut house.unit, &spec, owner_name, now_ms);
    house.equipment = equipment;
    p
}

/// `SCUnitStatePacket(transfer)`.
pub fn transfer_unit_state(
    obj_id: u32,
    transfer: &mut Transfer,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let spec = NetUnitSpec {
        header: NetUnitHeader::Transfer {
            tl_id: transfer.unit.tl_id,
            template_id: transfer.unit.template_id,
        },
        equipment: &[],
        attach1: AttachPoint1::Transfer {
            point: transfer.attach_point_id,
            bonding_obj_id: transfer.bonding_obj_id,
        },
        bonding_obj_id: 0,
        hide_spawn_effect: false,
        posture: transfer.model_posture_type(),
        turret: None,
        anim_action_id: 0,
        activate_animation: true,
        race_gender: transfer.race_gender(),
        spawner_id: 0,
        skills: Vec::new(),
        passive_buff_ids: Vec::new(),
        high_ability_rsc: transfer.unit.high_ability_rsc,
        net_buff_filter: Vec::new(),
        hide_owner_name: false,
        name_override: None,
    };
    net_unit_packet(obj_id, &mut transfer.unit, &spec, owner_name, now_ms)
}

/// `SCUnitStatePacket(mate)`.
pub fn mate_unit_state(
    obj_id: u32,
    mate: &mut Mate,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let equipment = std::mem::take(&mut mate.equipment);
    let spec = NetUnitSpec {
        header: NetUnitHeader::Mate {
            tl_id: mate.unit.tl_id,
            template_id: mate.unit.template_id,
            owner_id: mate.unit.owner_id,
        },
        equipment: &equipment,
        attach1: AttachPoint1::System,
        bonding_obj_id: 0,
        hide_spawn_effect: false,
        posture: ModelPostureType::None,
        turret: None,
        anim_action_id: 0,
        activate_animation: true,
        race_gender: mate.race_gender(),
        spawner_id: 0,
        skills: Vec::new(),
        passive_buff_ids: Vec::new(),
        high_ability_rsc: mate.unit.high_ability_rsc,
        net_buff_filter: Vec::new(),
        hide_owner_name: false,
        name_override: None,
    };
    let p = net_unit_packet(obj_id, &mut mate.unit, &spec, owner_name, now_ms);
    mate.equipment = equipment;
    p
}

/// `SCUnitStatePacket(shipyard)`.
pub fn shipyard_unit_state(
    obj_id: u32,
    shipyard: &mut Shipyard,
    owner_name: &str,
    now_ms: i64,
) -> SCUnitStatePacket {
    let spec = NetUnitSpec {
        header: NetUnitHeader::Shipyard {
            id: shipyard.data.id,
            template_id: shipyard.data.template_id,
        },
        equipment: &[],
        attach1: AttachPoint1::System,
        bonding_obj_id: 0,
        hide_spawn_effect: false,
        posture: ModelPostureType::None,
        turret: None,
        anim_action_id: 0,
        activate_animation: true,
        race_gender: shipyard.race_gender(),
        spawner_id: 0,
        skills: Vec::new(),
        passive_buff_ids: Vec::new(),
        high_ability_rsc: shipyard.unit.high_ability_rsc,
        net_buff_filter: Vec::new(),
        hide_owner_name: false,
        name_override: None,
    };
    net_unit_packet(obj_id, &mut shipyard.unit, &spec, owner_name, now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::char_data::{ability, VisualOptions};
    use crate::models::unit_model::UnitCustomModelParams;

    #[test]
    fn state_header_and_missing_visual_options_truncation() {
        let mut c = Character::new(5, 1, UnitCustomModelParams::default());
        c.unit.name = "Ab".into();
        c.obj_id = 0x100;
        (c.ability1, c.ability2, c.ability3) = (ability::NONE, ability::NONE, ability::NONE);
        let cs = character_state(&c, 0);
        // instanceId u32, Guid u16 length + 16 bytes, rwd i32.
        assert_eq!(&cs.body[0..4], &0u32.to_le_bytes());
        assert_eq!(&cs.body[4..6], &16u16.to_le_bytes());
        assert_eq!(&cs.body[6..22], &c.guid);
        assert_eq!(&cs.body[22..26], &0i32.to_le_bytes());

        // No visual options: `SCUnitStatePacket.Write` aborts before the options fields.
        let truncated = unit_state(&c, 0);
        c.visual_options = Some(VisualOptions {
            flag: 0,
            ..Default::default()
        });
        let full = unit_state(&c, 0);
        assert!(full.body.len() > truncated.body.len());
        assert!(full.body.starts_with(&truncated.body));
        // The complete packet ends with the three empty NetBuff list counts.
        assert_eq!(&full.body[full.body.len() - 3..], &[0, 0, 0]);
    }
}
