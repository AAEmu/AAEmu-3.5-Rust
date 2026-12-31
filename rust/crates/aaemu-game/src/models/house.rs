//! `Models/Game/Housing/House`: identity and the `Write` format of `SCHouseStatePacket`.
//! Templates, building steps, taxes, permissions and persistence belong to the housing
//! subsystem.

use aaemu_commons::PacketStream;

use crate::impl_unit_data;
use crate::models::item::{Item, UnixTime};
use crate::models::npc::UNIT_EQUIPMENT_SLOTS;
use crate::models::transform::{convert_long, PositionAndRotation};
use crate::models::unit::{unit_type_flag, BaseUnitType, ModelPostureType, UnitBase};

/// `HousingPermission`.
pub mod housing_permission {
    pub const PRIVATE: u8 = 0;
    pub const GUILD: u8 = 1;
    pub const PUBLIC: u8 = 2;
    pub const FAMILY: u8 = 3;
}

/// `House`.
#[derive(Debug, Clone, PartialEq)]
pub struct House {
    pub unit: UnitBase,
    /// `Id` (housings table id).
    pub id: u32,
    pub account_id: u32,
    /// Item template paid to build this house (0 when unavailable on legacy rows).
    pub design_item_template_id: u32,
    pub co_owner_id: u32,
    /// `CurrentStep` (-1 = finished).
    pub current_step: i32,
    /// `Template.BuildSteps.Count`.
    pub build_step_count: i32,
    pub all_action: i32,
    pub base_action: i32,
    pub num_action: i32,
    /// `Ht` (house interior slot id? 3.5 byte field stays i32 on the wire).
    pub ht: i32,
    /// `ExpandedDecoLimit` (3.5 writes before `sellToPlayerId`).
    pub expanded_deco_limit: i32,
    /// `PayMoneyAmount` (PISC fourth value when a step is in progress).
    pub pay_money_amount: i32,
    /// `IsPublic` (3.5 `WriteHouseState` trailing bool).
    pub is_public: bool,
    /// `HousingPermission` ([`housing_permission`]).
    pub permission: u8,
    /// `Template?.Taxation?.Tax ?? 0`.
    pub tax: i32,
    pub place_date: UnixTime,
    pub protection_end_date: UnixTime,
    pub allow_recover: bool,
    pub sell_to_player_id: u32,
    pub sell_price: u32,
    /// Appraisal certificates actually paid by the player for the active listing (`Some(0)` for
    /// GM listings / cleared listings; `None` for legacy rows without a recorded payment).
    pub sale_certificates_paid: Option<i32>,
    /// `AttachedDoodads` (obj ids, sent together with the house).
    pub attached_doodads: Vec<u32>,
    /// `Equipment` (28 slots).
    pub equipment: Vec<Option<Item>>,
    pub is_dirty: bool,
    /// The max HP the loaded row's `hp` was saved against, set only when it differed from the
    /// era maximum. A dominion tower takes it once (`apply_tower_state`) to rescale the
    /// persisted `tower_hp`, which would otherwise overwrite the proportional conversion.
    pub pending_hp_basis: Option<i32>,
}

impl House {
    pub fn new(id: u32, template_id: u32) -> Self {
        Self {
            unit: UnitBase {
                template_id,
                ..UnitBase::default()
            },
            id,
            account_id: 0,
            design_item_template_id: 0,
            co_owner_id: 0,
            current_step: 0,
            build_step_count: 0,
            all_action: 0,
            base_action: 0,
            num_action: 0,
            ht: 0,
            expanded_deco_limit: 0,
            pay_money_amount: 0,
            is_public: false,
            permission: housing_permission::PRIVATE,
            tax: 0,
            place_date: 0,
            protection_end_date: 0,
            allow_recover: false,
            sell_to_player_id: 0,
            sell_price: 0,
            sale_certificates_paid: None,
            attached_doodads: Vec::new(),
            equipment: vec![None; UNIT_EQUIPMENT_SLOTS],
            is_dirty: false,
            pending_hp_basis: None,
        }
    }

    /// `CurrentAction`.
    pub fn current_action(&self) -> i32 {
        self.base_action + self.num_action
    }

    /// The `SCUnitStatePacket` build step: 0 when finished, else
    /// `-BuildSteps.Count + CurrentStep`.
    pub fn net_build_step(&self) -> i16 {
        if self.current_step == -1 {
            0
        } else {
            (-self.build_step_count + self.current_step) as i16
        }
    }

    /// `House.WriteAddHouse` (`SCAddHousePacket` in `CSSelectCharacterPacket`): the compact
    /// house row (no model/tax/equipment fields).
    pub fn write_add_house(
        &self,
        obj_id: u32,
        world: &PositionAndRotation,
        owner_name: &str,
        s: &mut PacketStream,
    ) {
        s.write_u16(self.unit.tl_id)
            .write_u32(self.unit.template_id)
            .write_bc(obj_id)
            .write_u32(self.account_id)
            .write_str(owner_name)
            .write_i64(convert_long(world.x))
            .write_i64(convert_long(world.y))
            .write_f32(world.z)
            .write_u32(self.unit.owner_id)
            .write_u8(self.permission)
            .write_str(&self.unit.name);
    }

    /// `House.WriteHouseState` (`SCHouseStatePacket` / `SCLoginCharInfoHouse`; C# 3.5).
    /// `owner_name` / `sell_to_name` are `NameManager.GetCharacterName(...) ?? ""`.
    pub fn write_house_state(
        &self,
        obj_id: u32,
        world: &PositionAndRotation,
        owner_name: &str,
        sell_to_name: &str,
        s: &mut PacketStream,
    ) {
        s.write_u16(self.unit.tl_id)
            .write_u32(self.id)
            .write_bc(obj_id);
        let template = i64::from(self.unit.template_id);
        if self.current_step == -1 {
            s.write_pisc(&[
                template,
                i64::from(self.all_action),
                i64::from(self.all_action),
                i64::from(self.pay_money_amount),
            ]);
        } else {
            s.write_pisc(&[template, 0, 0, 0]);
        }
        s.write_i32(self.ht)
            .write_u32(self.co_owner_id)
            .write_u32(self.unit.owner_id)
            .write_str(owner_name)
            .write_u32(self.account_id)
            .write_u8(self.permission)
            .write_i64(convert_long(world.x))
            .write_i64(convert_long(world.y))
            .write_f32(world.z)
            .write_str(&self.unit.name)
            .write_bool(self.allow_recover)
            .write_u32(self.sell_price)
            .write_str(sell_to_name)
            .write_i32(self.expanded_deco_limit)
            .write_u32(self.sell_to_player_id)
            .write_bool(self.is_public);
    }
}

impl_unit_data!(House, BaseUnitType::Housing, unit_type_flag::HOUSING, {
    /// 3.5 `House.ModelPostureType`: the packed door/window house state only once the build
    /// is complete (`CurrentStep == -1`); a site under construction has no model posture.
    fn model_posture_type(&self) -> ModelPostureType {
        if self.current_step == -1 {
            ModelPostureType::HouseState
        } else {
            ModelPostureType::None
        }
    }
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::unit::UnitData;

    #[test]
    fn house_state_layout() {
        let mut h = House::new(0x0A0B0C0D, 300);
        h.unit.tl_id = 7;
        h.unit.model_id = 0x10;
        h.unit.owner_id = 5;
        h.unit.name = "Hut".into();
        h.co_owner_id = 6;
        h.account_id = 9;
        h.permission = housing_permission::PUBLIC;
        h.current_step = 1;
        h.all_action = 40;
        h.base_action = 3;
        h.num_action = 4;
        h.ht = 41;
        h.pay_money_amount = 55;
        h.allow_recover = true;
        h.sell_price = 1000;
        h.expanded_deco_limit = 44;
        h.sell_to_player_id = 8;
        h.is_public = true;
        let pos = PositionAndRotation::new(1.0, 2.0, 3.5, 0.0, 0.0, 0.0);
        let mut s = PacketStream::new();
        h.write_house_state(0x010203, &pos, "Own", "Buy", &mut s);

        assert_eq!(h.model_posture_type(), ModelPostureType::None);
        let mut e = PacketStream::new();
        e.write_u16(7)
            .write_u32(0x0A0B0C0D)
            .write_bc(0x010203)
            .write_pisc(&[300, 0, 0, 0]) // under construction: no progress values
            .write_i32(41) // Ht
            .write_u32(6) // CoOwnerId
            .write_u32(5) // OwnerId
            .write_str("Own")
            .write_u32(9) // accountId
            .write_u8(2) // permission Public
            .write_i64(4096 << 32)
            .write_i64(8192 << 32)
            .write_f32(3.5)
            .write_str("Hut")
            .write_bool(true)
            .write_u32(1000)
            .write_str("Buy")
            .write_i32(44)
            .write_u32(8)
            .write_bool(true);
        assert_eq!(s.as_bytes(), e.as_bytes());

        // Finished house: HouseState posture and template + allAction + allAction + payMoney.
        h.current_step = -1;
        assert_eq!(h.model_posture_type(), ModelPostureType::HouseState);
        let mut s2 = PacketStream::new();
        h.write_house_state(0x010203, &pos, "Own", "Buy", &mut s2);
        assert_eq!(s2.len(), s.len());
        let mut want_pisc = PacketStream::new();
        want_pisc.write_pisc(&[300, 40, 40, 55]);
        assert_eq!(&s2.as_bytes()[9..15], want_pisc.as_bytes());
    }
}
