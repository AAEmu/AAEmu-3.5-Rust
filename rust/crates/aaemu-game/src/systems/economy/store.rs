//! Stores and merchants: `CSBuyItemsPacket`, `CSSellItemsPacket`, the buy-back container
//! (`Character.BuyBackItems`), `CSListSoldItemPacket` / `SCSoldItemListPacket`,
//! `CSBuyPriestBuffPacket`, `CSBuyCoinItemPacket`, `CSSellBackpackGoodsPacket`,
//! `CSExpandExpertPacket` / `SCExpertExpandedPacket` (`CharacterActability.ExpandExpert`),
//! `CSChangeItemLookPacket` and `CSConvertItemLookPacket`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::TemplateKind;
use crate::error::Result;
use crate::models::container::{slot_type, ContainerKind, ContainerRef, ItemContainer};
use crate::models::item::Item;
use crate::models::item_task::{task_type, ItemFx, ItemTask};
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::{cs, sc};
use crate::packets::packet_def;
use crate::server::GameServer;
use crate::systems::npcs::npc::reach;
use crate::systems::HookSlot;
use crate::world::{DoodadRef, NpcRef, PlayerRef, WorldInstance, WorldObject};

use super::craft::distance_2d;
use super::error_message;
use super::inventory::{self, game_point_kind, lock_pair, Inv, ItemTxn};
use super::item_handlers::{active, sync_client_packet};
use super::item_packets::{SCGamePointChangedPacket, SCItemTaskSuccessPacket};
use super::shop_limits::ShopClaim;

/// Discard a failed staged checkout while releasing only newly allocated IDs.
fn discard_shop_stage(
    txn: &mut ItemTxn<'_>,
    staged: &ItemContainer,
    bag: &ItemContainer,
    buyback: &ItemContainer,
) {
    let original = |id| bag.get_item_by_id(id).is_some() || buyback.get_item_by_id(id).is_some();
    let mut release: Vec<u64> = staged
        .items
        .iter()
        .map(|i| i.id)
        .filter(|id| !original(*id))
        .collect();
    for fx in txn.env.take_fx().0 {
        if let ItemFx::ReleaseId(id) = fx {
            if !original(id) {
                release.push(id);
            }
        }
    }
    release.sort_unstable();
    release.dedup();
    for id in release {
        txn.env.fx.push(ItemFx::ReleaseId(id));
    }
}

fn checked_shop_refund(server: &GameServer, item: &Item) -> Option<i32> {
    let template = server.game_data.items.template(item.template_id)?;
    let multiplier = server
        .game_data
        .systems
        .economy
        .store
        .refund_multiplier(item.grade)?;
    if template.refund < 0 || multiplier < 0 || item.count <= 0 {
        return None;
    }
    // Preserve grade refund rounding while avoiding f32 precision loss above ~1,677g.
    let per = (i64::from(template.refund) * i64::from(multiplier)) as f64 / 100.0;
    i32::try_from((per as i64).checked_mul(i64::from(item.count))?).ok()
}

/// `ShopCurrencyType`.
pub mod shop_currency_type {
    pub const MONEY: u8 = 0;
    pub const HONOR: u8 = 1;
    pub const AA_POINT: u8 = 2;
    pub const VOCATION_BADGES: u8 = 3;
    pub const GOLD_WITH_AA_POINT: u8 = 4;
    pub const ITEM: u8 = 5;
    pub const CONTRIBUTION_POINT: u8 = 6;
}

/// The arguments of `new MailForSpeciality(seller, crafterId, tradepackTemplate, tradeRate,
/// itemRewardTemplateId, itemCountBase, itemCountBonus, itemCountForSeller,
/// itemCountForCrafter, interestRate)` + which `Finalize*` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialtyMail {
    pub seller_character_id: u32,
    pub crafter_id: u32,
    pub trade_pack_template_id: u32,
    pub trade_rate: i32,
    pub item_reward_template_id: u32,
    pub item_count_base: i32,
    pub item_count_bonus: i32,
    pub item_count_for_seller: i32,
    pub item_count_for_crafter: i32,
    pub interest_rate: i32,
    /// `FinalizeForCrafter()` (else `FinalizeForSeller()`).
    pub for_crafter: bool,
}

/// What the stores need from other subsystems.
pub trait StoreHooks: Send + Sync {
    /// npcs: `npc.Template.SpecialtyCoinId`.
    fn npc_specialty_coin_id(&self, _server: &GameServer, _npc: &NpcRef) -> u32 {
        0
    }

    /// mail: `new MailForSpeciality(...)`, `FinalizeForSeller()` / `FinalizeForCrafter()`,
    /// `Send()`. Default `false` (no mail system: the sale is refused with
    /// `MailUnknownFailure` instead of destroying the pack without a payout).
    fn send_specialty_mail(
        &self,
        _server: &GameServer,
        _seller: &PlayerRef,
        _mail: &SpecialtyMail,
    ) -> bool {
        tracing::warn!("StoreHooks::send_specialty_mail is not installed (mail subsystem)");
        false
    }

    /// npcs: the rest of `CSBuyCoinItemPacket` after the doodad lookup:
    /// `DoodadManager.GetFunc(id)`, `GetFuncTemplate(func.FuncId, func.FuncType)`,
    /// `funcTemplate.Use(character, doodad, 0)` (with the C# warnings when they are missing).
    fn buy_coin_item(
        &self,
        _server: &GameServer,
        _player: &PlayerRef,
        doodad: &DoodadRef,
        id: u32,
    ) {
        tracing::warn!(
            "BuyCoinItem, no doodadFunc for objId: {}, id: {id}",
            doodad.obj_id
        );
    }
}

struct NoHooks;
impl StoreHooks for NoHooks {}

/// Store state (`server.systems.economy.store`).
#[derive(Debug, Default)]
pub struct StoreManager {
    /// `Character.BuyBackItems` by character id (`new ItemContainer(Id, SlotType.None, false)`,
    /// not persisted).
    buyback: Mutex<HashMap<u32, ContainerRef>>,
    pub hooks: HookSlot<dyn StoreHooks>,
}

impl StoreManager {
    /// `Character.BuyBackItems` (created on first use, like `Character.Load`).
    pub fn buyback(&self, character_id: u32) -> ContainerRef {
        self.buyback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(character_id)
            .or_insert_with(|| {
                ItemContainer::new(ContainerKind::Item, character_id, slot_type::NONE, 0).into_ref()
            })
            .clone()
    }

    pub fn hooks(&self) -> Arc<dyn StoreHooks> {
        self.hooks.get().unwrap_or_else(|| Arc::new(NoHooks))
    }

    /// `BuyBackItems.Wipe()` (`EnterWorldManager` leave-world / `ShutdownTask`): call when the
    /// character leaves the world.
    pub fn wipe_buyback(&self, server: &GameServer, character_id: u32) {
        let c = self.buyback(character_id);
        let mut txn = ItemTxn::begin(server);
        c.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .wipe(&mut txn.env);
    }
}

pub fn register(reg: &mut PacketRegistry) {
    // Not registered in the 1.2 `GameNetwork` (no opcode): `CSChangeItemLookPacket`.
    reg.register::<CSBuyItemsPacket>(LEVEL_ENCRYPTED, cs::CSBuyItemsPacket);
    reg.register::<CSSellItemsPacket>(LEVEL_ENCRYPTED, cs::CSSellItemsPacket);
    reg.register::<CSListSoldItemPacket>(LEVEL_ENCRYPTED, cs::CSListSoldItemPacket);
    reg.register::<CSBuyPriestBuffPacket>(LEVEL_ENCRYPTED, cs::CSBuyPriestBuffPacket);
    reg.register::<CSBuyCoinItemPacket>(LEVEL_ENCRYPTED, cs::CSBuyCoinItemPacket);
    reg.register::<CSSellBackpackGoodsPacket>(LEVEL_ENCRYPTED, cs::CSSellBackpackGoodsPacket);
    reg.register::<CSExpandExpertPacket>(LEVEL_ENCRYPTED, cs::CSExpandExpertPacket);
    reg.register::<CSConvertItemLookPacket>(LEVEL_ENCRYPTED, cs::CSConvertItemLookPacket);
}

/// `Connection.ActiveChar.ParentWorld`.
pub fn parent_world(server: &GameServer, p: &PlayerRef) -> Option<Arc<WorldInstance>> {
    server.world.world_of(&WorldObject::from(p))
}

/// `MathUtil.CalculateDistance(a.Transform.World.Position, b.Transform.World.Position)`.
pub fn world_distance(world: &WorldInstance, a: &WorldObject, b: &WorldObject) -> f32 {
    let pa = world.world_pos_rot(a);
    let pb = world.world_pos_rot(b);
    distance_2d(pa.x, pa.y, pb.x, pb.y)
}

/// Range within which the bank / auction services accept requests. Retail's value is unknown
/// (the C# never checked); this matches the other NPC service interactions
/// (`repair::repair_in_containers`, `mates::revive_pet_items`: 5 m).
pub const SERVICE_RANGE: f32 = 5.0;

/// Whether `player` stands within `range` of the NPC `npc_obj_id` and `pred` accepts the NPC's
/// shop flags (e.g. `|i| i.banker`). Unknown NPCs / templates are rejected.
pub fn near_service_npc(
    server: &GameServer,
    player: &PlayerRef,
    npc_obj_id: u32,
    range: f32,
    pred: impl Fn(&super::hooks::NpcShopInfo) -> bool,
) -> bool {
    let Some(world) = parent_world(server, player) else {
        return false;
    };
    let Some(npc) = world.npc(npc_obj_id) else {
        return false;
    };
    pred(&shop_info(server, &npc))
        && world_distance(&world, &WorldObject::from(player), &WorldObject::from(&npc)) <= range
}

/// The window services an NPC flag or a doodad UI func opens, for [`near_service`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// The warehouse: `npcs.banker`, `DoodadFuncBankUi` ("Use Warehouse", 13238).
    Bank,
    /// The auction house: `npcs.auctioneer`, `DoodadFuncAuctionUi` ("Use Auctioneer", 12083).
    Auction,
}

impl Service {
    fn offered_by_npc(self, info: &super::hooks::NpcShopInfo) -> bool {
        match self {
            Self::Bank => info.banker,
            Self::Auction => info.auctioneer,
        }
    }

    /// The `doodad_funcs.actual_func_type` that opens the service. Matched by name: the C#
    /// loads no template rows for these funcs (`doodad_func_bank_uis` / `_auction_uis` hold
    /// only ids), so `func_template` finds none.
    fn func_type(self) -> &'static str {
        match self {
            Self::Bank => "DoodadFuncBankUi",
            Self::Auction => "DoodadFuncAuctionUi",
        }
    }
}

/// Whether `player` may use `service` here: `obj_id` (the interaction object or a packet's
/// NPC id) is a banker / auctioneer NPC within [`SERVICE_RANGE`], or a doodad that opens the
/// service is within [`SERVICE_RANGE`] of the player. The 1.2 data has two such doodads, each
/// with both funcs: the Fellowship Plaza's built-in "Auctioneer/Warehouse" (7983, housing 278)
/// and doodad 6669 placed by item 28026. The client opens their windows itself after the
/// "Use Warehouse" / "Use Auctioneer" cast, so the bank and auction requests that follow name
/// no NPC (the doodad is no unit, so `CSInteractNPC` cannot make it the interaction object):
/// a service doodad around the player is accepted instead.
pub fn near_service(
    server: &GameServer,
    player: &PlayerRef,
    obj_id: u32,
    service: Service,
) -> bool {
    if near_service_npc(server, player, obj_id, SERVICE_RANGE, |i| {
        service.offered_by_npc(i)
    }) {
        return true;
    }
    let Some(world) = parent_world(server, player) else {
        return false;
    };
    let me = WorldObject::from(player);
    if let Some(d) = world.doodad(obj_id) {
        if service_doodad_in_range(server, &world, &me, &d, service) {
            return true;
        }
    }
    world
        .around(&me, |o| o.as_doodad().cloned())
        .iter()
        .any(|d| service_doodad_in_range(server, &world, &me, d, service))
}

/// `doodad`'s current func group opens `service` and its edge (`placement::radius`) is within
/// [`SERVICE_RANGE`] of `me`.
fn service_doodad_in_range(
    server: &GameServer,
    world: &WorldInstance,
    me: &WorldObject,
    doodad: &DoodadRef,
    service: Service,
) -> bool {
    let data = &server.game_data.systems.npcs.doodad;
    let (group, template_id) = {
        let d = doodad.data();
        (d.func_group_id, d.template_id)
    };
    let opens = data
        .funcs_for_group(group)
        .iter()
        .any(|f| f.func_type == service.func_type());
    if !opens {
        return false;
    }
    let radius = data
        .template(template_id)
        .map_or(0.0, crate::systems::npcs::doodad::placement::radius);
    world_distance(world, me, &WorldObject::from(doodad)) - radius <= SERVICE_RANGE
}

/// `npc.Template.Merchant` / `MerchantPackId` through the NPC hooks (unknown = not a merchant).
fn shop_info(server: &GameServer, npc: &NpcRef) -> super::hooks::NpcShopInfo {
    server
        .systems
        .economy
        .hooks
        .npcs
        .get()
        .and_then(|h| h.shop_info(server, npc))
        .unwrap_or_default()
}

/// The merchant pack of the doodad's `DoodadFuncStoreUi` func in its current phase (`None` = the
/// doodad is not a shop or the player fails `doodad_funcs.perm_id`, `#154`).
fn doodad_shop_pack(
    server: &GameServer,
    world: &WorldInstance,
    player: &PlayerRef,
    doodad: &DoodadRef,
) -> Option<u32> {
    let data = &server.game_data.systems.npcs.doodad;
    let group = doodad.data().func_group_id;
    data.funcs_for_group(group).iter().find_map(|f| {
        match data.func_template(f.func_id, &f.func_type) {
            Some(crate::systems::npcs::doodad::templates::FuncTemplate::StoreUi(t))
                if t.merchant_pack_id != 0 =>
            {
                if !crate::systems::npcs::doodad::permission::allows(
                    server, world, doodad, player, f.perm_id,
                ) {
                    inventory::send_error_message(
                        player,
                        error_message::INTERACTION_PERMISSION_DENY,
                        0,
                        true,
                    );
                    return None;
                }
                Some(t.merchant_pack_id)
            }
            _ => None,
        }
    })
}

/// `(int)(item.Template.Refund * GetGradeTemplate(item.Grade).RefundMultiplier / 100f) *
/// item.Count` (`None` where the C# dereferences a missing template).
pub fn refund_value(server: &GameServer, item: &Item) -> Option<i32> {
    let t = server.game_data.items.template(item.template_id)?;
    let mul = server
        .game_data
        .systems
        .economy
        .store
        .refund_multiplier(item.grade)?;
    let per = (t.refund.wrapping_mul(mul) as f32 / 100f32) as i32;
    Some(per.wrapping_mul(item.count))
}

// -------------------------------------------------------------------------------------------
// CSBuyItemsPacket
// -------------------------------------------------------------------------------------------

/// One `(itemId, grade, count, currency)` entry of `CSBuyItemsPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuyEntry {
    pub item_id: u32,
    pub grade: u8,
    pub count: i32,
    pub currency: u8,
}

/// `CSBuyItemsPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSBuyItemsPacket {
    pub npc_obj_id: u32,
    pub doodad_obj_id: u32,
    pub unk_id: u32,
    pub buy: Vec<BuyEntry>,
    pub buy_back: Vec<i32>,
    pub use_aa_point: bool,
}

impl CSBuyItemsPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        let npc_obj_id = s.read_bc()?;
        let doodad_obj_id = s.read_bc()?;
        let unk_id = s.read_u32()?; // type(id)?
        let n_buy = s.read_u8()?;
        let n_buy_back = s.read_u8()?;
        let mut buy = Vec::with_capacity(usize::from(n_buy));
        for _ in 0..n_buy {
            buy.push(BuyEntry {
                item_id: s.read_u32()?,
                grade: s.read_u8()?,
                count: s.read_i32()?,
                // 3.5 (`4af9625`): the client sends the currency as an `i32` (`ShopCurrencyType`).
                currency: u8::try_from(s.read_i32()?).unwrap_or(u8::MAX),
            });
        }
        let mut buy_back = Vec::with_capacity(usize::from(n_buy_back));
        for _ in 0..n_buy_back {
            buy_back.push(s.read_i32()?);
        }
        Ok(Self {
            npc_obj_id,
            doodad_obj_id,
            unk_id,
            buy,
            buy_back,
            use_aa_point: s.read_bool()?,
        })
    }

    async fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        let account_id = p.data().account_id;
        let aa_credit_balance = if self
            .buy
            .iter()
            .any(|e| e.currency == shop_currency_type::AA_POINT)
        {
            crate::systems::services::accounts::get_account_details(server, account_id)
                .await
                .credits
        } else {
            0
        };
        let contribution_balance = if self
            .buy
            .iter()
            .any(|e| e.currency == shop_currency_type::CONTRIBUTION_POINT)
        {
            crate::systems::social::expedition::member_contribution(server, &p)
        } else {
            0
        };
        let has_expedition = p.data().unit.expedition_id != 0;
        let aa_points_due = {
            let Some(world) = parent_world(server, &p) else {
                return;
            };
            let npc = world.npc(self.npc_obj_id);
            let doodad = world.doodad(self.doodad_obj_id);
            tracing::debug!(
                "NPCObjId:{} DoodadObjId:{} unkId:{} nBuy:{} nBuyBack{}",
                self.npc_obj_id,
                self.doodad_obj_id,
                self.unk_id,
                self.buy.len(),
                self.buy_back.len()
            );

            // If a NPC was provided, check if it's valid. Its catalogs win over a doodad's (C#);
            // the 1.2 client unions every `merchants` pack of the NPC, so all of them sell.
            let mut pack_ids = Vec::new();
            if self.npc_obj_id != 0 {
                let Some(n) = &npc else { return };
                let info = shop_info(server, n);
                if !info.merchant || info.merchant_pack_ids.is_empty() {
                    return;
                }
                pack_ids = info.merchant_pack_ids;
            }
            // The 1.2 client keeps the shop window open within the NPC interaction reach (3.0 m
            // from the target's shape plus the configured tolerance), so every checkout that
            // window can start must pass. The C# compared centres at a flat 3 m instead.
            if let Some(n) = &npc {
                if !reach::within_interaction_reach(server, &p, &WorldObject::from(n)) {
                    inventory::send_error_message(&p, error_message::TOO_FAR_AWAY, 0, true);
                    return;
                }
            }

            // A doodad checkout holds the doodad's phase-operation reservation from the
            // current-phase validation until the phase advance after the commit, so the func group
            // cannot move between them (the coin path does the same).
            let _phase_operation = if self.doodad_obj_id != 0 {
                match &doodad {
                    Some(d) => {
                        let Some(operation) =
                            crate::systems::npcs::doodad::phase::Operation::enter(d)
                        else {
                            return;
                        };
                        Some(operation)
                    }
                    None => None,
                }
            } else {
                None
            };

            // A `DoodadFuncPurchase` dialog writes the func's `doodad_funcs` row id into the
            // packet's `unkId` (`FUN_393b8040` / `FUN_397ac3f0` at `x2game.dll.c`), and its money
            // price is the item template's, paid through this packet like a shop line. The coin
            // form of the same func arrives as `CSBuyCoinItemPacket`.
            let purchase =
                if self.doodad_obj_id != 0 && self.unk_id != 0 {
                    doodad.as_ref().and_then(|d| {
                        let data = &server.game_data.systems.npcs.doodad;
                        let group = d.data().func_group_id;
                        data.func(self.unk_id)
                            .filter(|f| f.group_id == group && f.func_type == "DoodadFuncPurchase")
                            .and_then(|f| {
                                if !crate::systems::npcs::doodad::permission::allows(
                                    server, &world, d, &p, f.perm_id,
                                ) {
                                    inventory::send_error_message(
                                        &p,
                                        error_message::INTERACTION_PERMISSION_DENY,
                                        0,
                                        true,
                                    );
                                    return None;
                                }
                                // `#368`: Whack-a-Dragora ticket booth (skill 20365) requires its
                                // authored skill `unit_reqs` (active quest) before selling a ticket.
                                if f.skill_id == 20365 {
                                    let ok =
                                        server
                                            .game_data
                                            .systems
                                            .skills
                                            .skill(f.skill_id)
                                            .is_some_and(|sk| {
                                                let caster =
                                        crate::systems::skills::types::SkillCaster::Unit(p.obj_id);
                                                crate::systems::skills::unit_reqs::can_use_skill(
                                                    server,
                                                    sk,
                                                    &WorldObject::from(&p),
                                                    &caster,
                                                )
                                                .is_ok()
                                            });
                                    if !ok {
                                        inventory::send_error_message(
                                            &p,
                                            error_message::INTERACTION_PERMISSION_DENY,
                                            0,
                                            true,
                                        );
                                        return None;
                                    }
                                }
                                match data.func_template(f.func_id, &f.func_type) {
                            Some(
                                crate::systems::npcs::doodad::templates::FuncTemplate::Purchase(p),
                            ) => Some((p, f.next_phase)),
                            _ => None,
                        }
                            })
                    })
                } else {
                    None
                };

            // `blocked_child_doodads`: no checkout (and no purchase-func phase advance) from a
            // child doodad whose parent unit carries the blocking buff.
            if let Some(d) = &doodad {
                if crate::systems::npcs::doodad::phase::refuse_blocked_child_doodad(
                    server,
                    &world,
                    d,
                    Some(&WorldObject::from(&p)),
                ) {
                    return;
                }
            }

            // If a Doodad was provided, check if we're near it and whether it is a shop. The C#
            // only checked the distance and sold any template (TODO "validate doodad shop").
            if self.doodad_obj_id != 0 {
                let Some(d) = &doodad else { return };
                // The same reach as the NPC window: a doodad shop is bought from its open store
                // window too (its placement radius stands in for the shape edge).
                if !reach::within_interaction_reach(server, &p, &WorldObject::from(d)) {
                    inventory::send_error_message(&p, error_message::TOO_FAR_AWAY, 0, true);
                    return;
                }
                if pack_ids.is_empty() {
                    if let Some(pack_id) = doodad_shop_pack(server, &world, &p, d) {
                        pack_ids.push(pack_id);
                    }
                }
            }

            // Only goods of the interacting shop's catalog or of the named money-priced
            // `DoodadFuncPurchase` can be bought. Without one (no NPC, no `DoodadFuncStoreUi`, no
            // purchase func) every template would be buyable, so refuse the purchase (buy-back
            // needs no catalog and stays allowed).
            if !self.buy.is_empty() && pack_ids.is_empty() && purchase.is_none() {
                tracing::warn!(
                "{}: rejected BuyItems of {} item(s) without a merchant catalog (npc {}, doodad {})",
                p.data().unit.name,
                self.buy.len(),
                self.npc_obj_id,
                self.doodad_obj_id
            );
                return;
            }

            let npc_hooks = server.systems.economy.hooks.npcs.get();
            let mut money = 0i32;
            let mut honor_points = 0i32;
            let mut vocation_badges = 0i32;
            let mut contribution_points = 0i32;
            let mut aa_points = 0i32;
            let mut items_buy = Vec::new();
            let mut purchase_used = false;
            // The per-account purchase allowance is per item template: lines of the same item
            // (whatever grade or currency) add up to one claim.
            let mut claims: HashMap<u32, ShopClaim> = HashMap::new();
            for e in &self.buy {
                if e.count <= 0
                    || !matches!(
                        e.currency,
                        shop_currency_type::MONEY
                            | shop_currency_type::GOLD_WITH_AA_POINT
                            | shop_currency_type::HONOR
                            | shop_currency_type::VOCATION_BADGES
                            | shop_currency_type::AA_POINT
                            | shop_currency_type::CONTRIBUTION_POINT
                    )
                {
                    return;
                }
                let sells = npc_hooks.as_ref().is_some_and(|h| {
                    h.merchant_sells_with_currency(
                        server,
                        &p,
                        npc.as_ref(),
                        &pack_ids,
                        e.item_id,
                        e.grade,
                        e.currency,
                    )
                });
                // The purchase func sells its own item at the template price; a coin-item priced
                // func only checks out through `CSBuyCoinItemPacket` (and is refused here).
                let purchase_line = purchase.filter(|(f, _)| {
                    f.coin_item_id == 0
                        && f.item_id == e.item_id
                        && f.currency_id == u32::from(e.currency)
                });
                if !sells && purchase_line.is_none() {
                    continue;
                }
                let Some(template) = server.game_data.items.template(e.item_id) else {
                    return;
                };
                if template.max_count <= 0 {
                    return;
                }
                // `ItemTemplate.ExpeditionLevel`: expedition-restricted goods need an
                // active expedition (`character.Expedition != null`).
                if template.expedition_level > 0 && !has_expedition {
                    inventory::send_error_message(
                        &p,
                        error_message::NO_PERMISSION_TO_LOOT,
                        0,
                        true,
                    );
                    return;
                }
                // 3.5 (`4af9625`): non-gradable templates with a fixed grade always produce
                // that grade, regardless of the grade requested by the client.
                let resolved_grade = if template.fixed_grade >= 0 && !template.gradable {
                    template.fixed_grade as u8
                } else {
                    e.grade
                };
                // The func offers one grade only (`fixed_grade` if the template has one, else basic)
                // and sells whole func bundles. Without the grade rule a forged high-grade line was
                // bought at the template price and sold back at the grade's refund multiplier
                // (item 8661: 64 500 price, 32 250 * 6 refund at grade 11).
                let purchase_sells = purchase_line.is_some_and(|(f, _)| {
                    f.count > 0
                        && e.count % f.count == 0
                        && e.grade
                            == if template.fixed_grade >= 0 {
                                template.fixed_grade as u8
                            } else {
                                0
                            }
                });
                if !sells && !purchase_sells {
                    continue;
                }
                purchase_used |= purchase_sells;
                let (price, total) = match e.currency {
                    shop_currency_type::MONEY | shop_currency_type::GOLD_WITH_AA_POINT => {
                        // C#: only an NPC purchase applies the NPC's `merchant_price_ratios` factor
                        // (`Math.Round(unitPrice * GetMerchantPriceRatio(npc.TemplateId))`); a doodad
                        // shop (`npc == None`) keeps the template price.
                        let price = if npc.is_some() {
                            let ratio = npc_hooks
                                .as_ref()
                                .zip(npc.as_ref())
                                .map_or(1.0, |(h, n)| h.merchant_price_ratio(server, n));
                            let scaled = f64::from((template.price as f32) * ratio);
                            if !scaled.is_finite() || scaled < 0.0 || scaled > f64::from(i32::MAX) {
                                return;
                            }
                            scaled.round_ties_even() as i32
                        } else {
                            template.price
                        };
                        (price, &mut money)
                    }
                    shop_currency_type::HONOR => (template.honor_price, &mut honor_points),
                    shop_currency_type::VOCATION_BADGES => {
                        (template.living_point_price, &mut vocation_badges)
                    }
                    shop_currency_type::CONTRIBUTION_POINT => {
                        (template.contribution_point_price, &mut contribution_points)
                    }
                    shop_currency_type::AA_POINT => (template.price, &mut aa_points),
                    _ => return,
                };
                // A zero non-money price is an unpriced currency, not a free alternative.
                // Likewise an honor/vocation-priced item with `price == 0` must not be bought for 0 copper.
                if price < 0
                    || (price == 0
                        && (!matches!(
                            e.currency,
                            shop_currency_type::MONEY | shop_currency_type::GOLD_WITH_AA_POINT
                        ) || template.honor_price > 0
                            || template.living_point_price > 0
                            || template.contribution_point_price > 0))
                {
                    return;
                }
                let Some(cost) = price.checked_mul(e.count) else {
                    return;
                };
                let Some(sum) = total.checked_add(cost) else {
                    return;
                };
                *total = sum;
                if let Some(limit) = template.purchase_limit() {
                    let claim = claims.entry(e.item_id).or_insert(ShopClaim {
                        item_id: e.item_id,
                        count: 0,
                        limit,
                    });
                    claim.count = claim.count.saturating_add(e.count);
                }
                items_buy.push((e.item_id, e.count, resolved_grade));
            }

            let inv = Inv::of(&p);
            let bag_ref = inv.bag();
            let buyback_ref = server.systems.economy.store.buyback(p.character_id);
            let mut txn = ItemTxn::begin(server);
            // Character before containers; all item effects remain queued until commit.
            let mut character = p.data();
            let (mut bag, source) = lock_pair(&bag_ref, &buyback_ref);
            let Some(mut buyback) = source else { return };
            let mut items_buy_back = Vec::new();
            for &index in &self.buy_back {
                let Some(item) = buyback.get_item_by_slot(index) else {
                    continue;
                };
                if items_buy_back.contains(&item.id) {
                    return;
                }
                let Some(value) = checked_shop_refund(server, item) else {
                    return;
                };
                let Some(sum) = money.checked_add(value) else {
                    return;
                };
                money = sum;
                items_buy_back.push(item.id);
            }
            if i64::from(money) > character.money
                || honor_points > character.honor_point
                || vocation_badges > character.vocation_point
                || contribution_points > contribution_balance
                || aa_points > aa_credit_balance
            {
                return;
            }
            let Some(next_money) = character.money.checked_sub(i64::from(money)) else {
                return;
            };
            let Some(next_honor) = character.honor_point.checked_sub(honor_points) else {
                return;
            };
            // Stock 1.2 store/cmd.lua displays livingPointPrice * quantity and
            // subtracts that exact total from the current balance. Point-gain
            // bonuses belong to earnings, not the configured shop price.
            let vocation_change = -vocation_badges;
            let Some(next_vocation) = character.vocation_point.checked_add(vocation_change) else {
                return;
            };
            if next_vocation < 0 {
                return;
            }
            let Some(next_contribution) = contribution_balance.checked_sub(contribution_points)
            else {
                return;
            };
            if next_contribution < 0 {
                return;
            }

            let mut staged_bag = bag.clone();
            let mut staged_buyback = buyback.clone();
            let mut succeeded = true;
            let mut bag_full = false;
            for (item_id, count, grade) in items_buy {
                let template = txn.data().template(item_id).expect("preflight template");
                let existing: Vec<_> = staged_bag
                    .items
                    .iter()
                    .filter(|i| i.template_id == item_id && i.grade == grade)
                    .collect();
                let units: i64 = existing.iter().map(|i| i64::from(i.count)).sum();
                let capacity = (existing.len() as i64 + i64::from(staged_bag.free_slot_count()))
                    * i64::from(template.max_count)
                    - units;
                // The existing container acquisition uses i32 space arithmetic.
                if capacity < i64::from(count)
                    || capacity > i64::from(i32::MAX)
                    || !staged_bag.acquire_default_item(
                        task_type::STORE_BUY,
                        item_id,
                        count,
                        i32::from(grade),
                        0,
                        &mut txn.env,
                    )
                {
                    succeeded = false;
                    bag_full = true;
                    break;
                }
            }
            let mut tasks = Vec::new();
            if succeeded {
                for item_id in items_buy_back {
                    if !staged_bag.move_item_from(
                        &mut staged_buyback,
                        task_type::STORE_BUY,
                        item_id,
                        -1,
                        txn.data(),
                        &mut txn.env.fx,
                    ) {
                        succeeded = false;
                        break;
                    }
                    if let Some(item) = staged_bag.get_item_by_id(item_id) {
                        tasks.push(ItemTask::buyback(item));
                    }
                }
            }
            if !succeeded {
                discard_shop_stage(&mut txn, &staged_bag, &bag, &buyback);
                // The client checked everything but the free space; a vanished buy-back item
                // stays silent.
                if bag_full {
                    inventory::send_error_message_to(&mut txn.out(), &p, error_message::BAG_FULL);
                }
                return;
            }
            // Everything is staged; only now take the per-account purchase allowance, so a
            // refused or failed checkout never has to give a claim back. The economy operation
            // lock held by the transaction keeps the check and the commit one operation.
            let mut claims: Vec<ShopClaim> = claims.into_values().collect();
            claims.sort_unstable_by_key(|c| c.item_id);
            if !server
                .systems
                .economy
                .shop_limits
                .try_claim(character.account_id, &claims)
            {
                discard_shop_stage(&mut txn, &staged_bag, &bag, &buyback);
                inventory::send_error_message_to(
                    &mut txn.out(),
                    &p,
                    error_message::STORE_ONE_TIME_SALE,
                );
                return;
            }
            *bag = staged_bag;
            *buyback = staged_buyback;
            character.money = next_money;
            character.honor_point = next_honor;
            character.vocation_point = next_vocation;
            if contribution_points > 0 {
                character.contribution_point = next_contribution;
            }
            drop(buyback);
            drop(bag);
            drop(character);
            if contribution_points > 0
                && !crate::systems::social::expedition::spend_contribution(
                    server,
                    &p,
                    contribution_points,
                )
            {
                tracing::error!(
                    "CSBuyItemsPacket: expedition contribution changed during checkout for {}",
                    p.data().unit.name
                );
            }
            {
                let mut out = txn.out();
                if honor_points > 0 {
                    out.send(
                        &p,
                        SCGamePointChangedPacket {
                            kind: game_point_kind::HONOR,
                            amount: -honor_points,
                        },
                    );
                }
                if vocation_badges > 0 {
                    out.send(
                        &p,
                        SCGamePointChangedPacket {
                            kind: game_point_kind::VOCATION,
                            amount: vocation_change,
                        },
                    );
                }
                if money > 0 {
                    out.send(
                        &p,
                        SCItemTaskSuccessPacket {
                            action: task_type::DEPOSIT_MONEY,
                            tasks: vec![ItemTask::MoneyChange(-money)],
                            force_remove: Vec::new(),
                        },
                    );
                }
                out.send(
                    &p,
                    SCItemTaskSuccessPacket {
                        action: task_type::STORE_BUY,
                        tasks,
                        force_remove: Vec::new(),
                    },
                );
            }
            // The economy operation ends before the phase funcs (they may start item operations of
            // their own); the doodad's phase reservation stays held until this function returns.
            drop(txn);
            if purchase_used {
                if let Some((_, next_phase)) = purchase {
                    if next_phase > 0 {
                        if let Some(d) = &doodad {
                            crate::systems::npcs::doodad::manager::do_change_phase(
                                server,
                                &world,
                                d,
                                Some(&WorldObject::from(&p)),
                                next_phase,
                            );
                        }
                    }
                }
            }
            drop(_phase_operation);
            aa_points
        };
        if aa_points_due > 0 {
            crate::systems::services::accounts::remove_credits(server, account_id, aa_points_due)
                .await;
        }
    }
}

impl crate::net::registry::ClientPacket for CSBuyItemsPacket {
    const NAME: &'static str = "CSBuyItemsPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Self::read_body(s)
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> futures::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.run(server, conn).await;
            Ok(())
        })
    }
}

// -------------------------------------------------------------------------------------------
// CSSellItemsPacket
// -------------------------------------------------------------------------------------------

/// One `(slotType, slot, itemId, unkId)` entry of `CSSellItemsPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SellEntry {
    pub slot_type: u8,
    pub slot: u8,
    pub item_id: u64,
    pub unk_id: u32,
}

/// `CSSellItemsPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSSellItemsPacket {
    pub npc_obj_id: u32,
    pub unk_obj_id: u32,
    pub items: Vec<SellEntry>,
}

impl CSSellItemsPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        let npc_obj_id = s.read_bc()?;
        let unk_obj_id = s.read_bc()?;
        let num = s.read_u8()?;
        let mut items = Vec::with_capacity(usize::from(num));
        for _ in 0..num {
            // 3.5 pads each sell entry to 34 bytes when more data follows.
            let start = s.pos();
            let entry = SellEntry {
                slot_type: s.read_u8()?,
                slot: s.read_u8()?,
                item_id: s.read_u64()?,
                unk_id: s.read_u32()?,
            };
            let used = s.pos() - start;
            if used < 34 && s.remaining() > 0 {
                s.read_bytes((34 - used).min(s.remaining()))?;
            }
            items.push(entry);
        }
        Ok(Self {
            npc_obj_id,
            unk_obj_id,
            items,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        let Some(world) = parent_world(server, &p) else {
            return;
        };
        // 3.5: sell through a merchant NPC (`npcObjId`) or a doodad with `DoodadFuncStoreUi`
        // (`unkObjId`), both within 3 m (2D) of the character.
        if self.npc_obj_id != 0 {
            let Some(npc) = world.npc(self.npc_obj_id) else {
                return;
            };
            if !shop_info(server, &npc).merchant {
                return;
            }
            if !reach::within_interaction_reach(server, &p, &WorldObject::from(&npc)) {
                inventory::send_error_message(&p, error_message::TOO_FAR_AWAY, 0, true);
                return;
            }
        } else if self.unk_obj_id != 0 {
            let Some(doodad) = world.doodad(self.unk_obj_id) else {
                return;
            };
            if doodad_shop_pack(server, &world, &p, &doodad).is_none() {
                return;
            }
            let me = p.data().unit.transform;
            let d = doodad.data().transform;
            let pos = crate::systems::skills::controllers::Vec3::new(me.x, me.y, me.z);
            let dpos = crate::systems::skills::controllers::Vec3::new(d.x, d.y, d.z);
            if crate::systems::skills::controllers::calculate_distance(pos, dpos, false) > 3.0 {
                inventory::send_error_message(&p, error_message::TOO_FAR_AWAY, 0, true);
                return;
            }
        } else {
            return;
        }
        let inv = Inv::of(&p);
        // The economy operation lock is taken before the stacks are read: a trade finish or
        // another move cannot shrink one between the snapshot and the payout.
        let mut txn = ItemTxn::begin(server);
        let mut items: Vec<Item> = Vec::new();
        for e in &self.items {
            let item = match e.slot_type {
                slot_type::EQUIPMENT | slot_type::INVENTORY => inv.item_at(e.slot_type, e.slot),
                _ => None,
            };
            if let Some(item) = item.filter(|i| i.id == e.item_id) {
                // The same item listed twice would be paid twice.
                if items.iter().any(|i| i.id == item.id) {
                    tracing::warn!(
                        "{}: duplicate item {} in CSSellItems ignored",
                        p.data().unit.name,
                        item.id
                    );
                    continue;
                }
                items.push(item);
            }
        }

        if items
            .iter()
            .any(|item| super::item_security::refuse_if_locked(&p, item))
        {
            return;
        }

        let buyback = server.systems.economy.store.buyback(p.character_id);
        let containers = [inv.equipment(), inv.bag()];
        let data = txn.data();
        // Refunds before anything moves: an item with no valid refund is skipped (the C# paid
        // `wrapping` math on missing data), and a payout overflow refuses the whole sale
        // instead of moving the remaining items without paying them.
        let mut total = 0i64;
        let mut sales: Vec<(&Item, i32)> = Vec::new();
        for item in &items {
            if !data.template(item.template_id).is_some_and(|t| t.sellable) {
                continue;
            }
            let Some(value) = checked_shop_refund(server, item) else {
                tracing::warn!(
                    "CSSellItemsPacket: invalid refund for item {} ({})",
                    item.id,
                    item.template_id
                );
                continue;
            };
            total += i64::from(value);
            sales.push((item, value));
        }
        // 3.5 accumulates refunds in an i64 and clamps the payout at int.MaxValue.
        let payout = total.min(i64::from(i32::MAX)) as i32;
        if p.data().money.checked_add(i64::from(payout)).is_none() {
            tracing::warn!(
                "CSSellItemsPacket: wallet overflow for {}",
                p.data().unit.name
            );
            return;
        }
        let mut money = 0i32;
        for (item, value) in sales {
            // The container that holds the item now (a slot listed twice: the buy-back).
            let holder = containers
                .iter()
                .find(|c| {
                    c.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .get_item_by_id(item.id)
                        .is_some()
                })
                .cloned();
            let moved = match holder {
                Some(src) => {
                    let (mut b, src) = lock_pair(&buyback, &src);
                    match src {
                        Some(mut src) => b.move_item_from(
                            &mut src,
                            task_type::STORE_SELL,
                            item.id,
                            -1,
                            data,
                            &mut txn.env.fx,
                        ),
                        None => false,
                    }
                }
                None => buyback
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .relocate_item(task_type::STORE_SELL, item.id, -1, data, &mut txn.env.fx),
            };
            if !moved {
                tracing::warn!(
                    "Failed to move sold itemId {} ({}) to BuyBack ItemContainer for {}",
                    item.id,
                    item.template_id,
                    p.data().unit.name
                );
                // Nothing was sold: no payout (the C# paid regardless).
                continue;
            } else {
                // BuyBack is a non-persisted (SlotType.None) container. Without this the
                // item's existing persisted row would be reloaded and duplicated on relogin
                // (#1189). Queue that row for deletion; buying the item back re-enters a
                // persisted container and re-saves it.
                server.items.mark_for_db_deletion(item.id);
            }
            money = money.min(i32::MAX - value).saturating_add(value);
        }

        if money > 0 {
            let mut out = txn.out();
            inventory::change_money_at(
                &mut out,
                &p,
                slot_type::INVENTORY,
                money,
                task_type::DEPOSIT_MONEY,
            );
        }
    }
}
sync_client_packet!(CSSellItemsPacket);

// -------------------------------------------------------------------------------------------
// CSListSoldItemPacket / SCSoldItemListPacket
// -------------------------------------------------------------------------------------------

/// `CSListSoldItemPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSListSoldItemPacket {
    pub npc_obj_id: u32,
}

impl CSListSoldItemPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            npc_obj_id: s.read_bc()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        let Some(world) = parent_world(server, &p) else {
            return;
        };
        let Some(npc) = world.npc(self.npc_obj_id) else {
            return;
        };
        if !shop_info(server, &npc).merchant {
            return;
        }
        let buyback = server.systems.economy.store.buyback(p.character_id);
        let items = {
            let mut b = buyback
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            b.renumber_slots(false);
            b.items.clone()
        };
        p.send(SCSoldItemListPacket::new(items));
    }
}
sync_client_packet!(CSListSoldItemPacket);

/// `SCSoldItemListPacket(items)` (the first 12 items of `BuyBackItems.Items`).
#[derive(Debug, Clone, PartialEq)]
pub struct SCSoldItemListPacket {
    pub items: Vec<Item>,
}
packet_def!(
    SCSoldItemListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSoldItemListPacket
);
impl SCSoldItemListPacket {
    pub fn new(mut items: Vec<Item>) -> Self {
        items.truncate(12);
        Self { items }
    }
}
impl Marshal for SCSoldItemListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.items.len() as i32);
        for item in &self.items {
            item.write(s);
        }
    }
}

// -------------------------------------------------------------------------------------------
// CSBuyPriestBuffPacket / CSBuyCoinItemPacket / CSSellBackpackGoodsPacket
// -------------------------------------------------------------------------------------------

/// `CSBuyPriestBuffPacket` (purchase the selected priest blessing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSBuyPriestBuffPacket {
    pub priest_buff_id: u32,
    pub npc_unit_id: u32,
}

impl CSBuyPriestBuffPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            priest_buff_id: s.read_u32()?,
            npc_unit_id: s.read_bc()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        if let Some(player) = &conn.active_char {
            crate::systems::skills::priest::buy(
                server,
                player,
                self.priest_buff_id,
                self.npc_unit_id,
            );
        }
    }
}
sync_client_packet!(CSBuyPriestBuffPacket);

/// `CSBuyCoinItemPacket`: `bc objId`, `u32 funcId` (`doodad_funcs.id`). The 1.2 client sends
/// it from a `DoodadFuncPurchase` dialog priced in a coin item (`FUN_393b80d0`, coin dialog
/// `FUN_393bac20`); the npcs hook validates the func, phase and range before the purchase runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSBuyCoinItemPacket {
    pub obj_id: u32,
    pub id: u32,
}

impl CSBuyCoinItemPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            obj_id: s.read_bc()?,
            id: s.read_u32()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        tracing::trace!("BuyCoinItem, objId: {}, id: {}", self.obj_id, self.id);
        let doodad = parent_world(server, &p).and_then(|w| w.doodad(self.obj_id));
        let Some(doodad) = doodad else {
            tracing::warn!("BuyCoinItem, no such doodad objId: {}", self.obj_id);
            return;
        };
        server
            .systems
            .economy
            .store
            .hooks()
            .buy_coin_item(server, &p, &doodad, self.id);
    }
}
sync_client_packet!(CSBuyCoinItemPacket);

/// `CSSellBackpackGoodsPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSSellBackpackGoodsPacket {
    pub obj_id: u32,
}

impl CSSellBackpackGoodsPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            obj_id: s.read_bc()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        let base_price = super::specialty::sell_specialty(server, &p, self.obj_id);
        tracing::debug!(
            "CSSellBackpackGoods, ObjId: {}. BasePrice: {base_price}",
            self.obj_id
        );
    }
}
sync_client_packet!(CSSellBackpackGoodsPacket);

// -------------------------------------------------------------------------------------------
// CSExpandExpertPacket / SCExpertExpandedPacket
// -------------------------------------------------------------------------------------------

/// `CSExpandExpertPacket` (empty struct).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSExpandExpertPacket;

impl CSExpandExpertPacket {
    fn read_body(_s: &mut PacketStream) -> Result<Self> {
        Ok(Self)
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!("ExpandExpert");
        let Some(p) = active(conn) else { return };
        expand_expert(server, &p);
    }
}
sync_client_packet!(CSExpandExpertPacket);

/// `CharacterActability.ExpandExpert()`.
pub fn expand_expert(server: &GameServer, p: &PlayerRef) {
    let (expanded, vocation) = {
        let c = p.data();
        (c.expanded_expert, c.vocation_point)
    };
    let Some(expand) = server
        .game_data
        .systems
        .economy
        .store
        .expand_expert_limit(expanded)
        .copied()
    else {
        // C#: `return; // TODO ... send msg error?` The 1.2 client has `store_unknown_error`
        // (228) for a store action it cannot complete, and an expansion step with no
        // `expand_expert_limits` row cannot be completed.
        inventory::send_error_message(p, error_message::STORE_UNKNOWN_ERROR, 0, true);
        return;
    };
    if expand.life_point > vocation {
        inventory::send_error_message(p, error_message::NOT_ENOUGH_EXPAND_ITEM_AND_MONEY, 0, true);
        return;
    }
    let inv = Inv::of(p);
    if expand.item_id != 0
        && expand.item_count != 0
        && !inv.check_items(slot_type::INVENTORY, expand.item_id, expand.item_count)
    {
        inventory::send_error_message(p, error_message::NOT_ENOUGH_EXPAND_ITEM, 0, true);
        return;
    }
    let mut txn = ItemTxn::begin(server);
    if expand.life_point > 0 {
        // The C# `ChangeGamePoints(Vocation, LifePoint)` *added* the cost; it is charged here
        // (the "has enough" check above runs first). The gain bonuses of `ChangeGamePoints`
        // must not scale a cost, so the points are deducted directly.
        {
            let mut c = p.data();
            if c.vocation_point < expand.life_point {
                drop(c);
                inventory::send_error_message(
                    p,
                    error_message::NOT_ENOUGH_EXPAND_ITEM_AND_MONEY,
                    0,
                    true,
                );
                return;
            }
            c.vocation_point -= expand.life_point;
        }
        txn.out().send(
            p,
            SCGamePointChangedPacket {
                kind: game_point_kind::VOCATION,
                amount: -expand.life_point,
            },
        );
    }
    if expand.item_id != 0 && expand.item_count != 0 {
        inv.bag()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume_item(
                task_type::EXPAND_EXPERT,
                expand.item_id,
                expand.item_count,
                None,
                &mut txn.env,
            );
    }
    p.data().expanded_expert = expand.expand_count;
    txn.env.fx.send(
        p.character_id,
        SCExpertExpandedPacket {
            next: expand.expand_count,
        },
    );
}

/// `SCExpertExpandedPacket(next)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCExpertExpandedPacket {
    pub next: u8,
}
packet_def!(
    SCExpertExpandedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpertExpandedPacket
);
impl Marshal for SCExpertExpandedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.next);
    }
}

// -------------------------------------------------------------------------------------------
// CSChangeItemLookPacket / CSConvertItemLookPacket
// -------------------------------------------------------------------------------------------

/// `CSChangeItemLookPacket` (only logged in the 1.2 C#).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSChangeItemLookPacket {
    pub slot_type1: u8,
    pub slot1: u8,
    pub slot_type2: u8,
    pub slot2: u8,
    pub item_id: u64,
    pub look_id: u64,
}

impl CSChangeItemLookPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        s.read_u8()?;
        let slot_type1 = s.read_u8()?;
        s.read_u8()?;
        let slot1 = s.read_u8()?;
        s.read_u8()?;
        let slot_type2 = s.read_u8()?;
        s.read_u8()?;
        let slot2 = s.read_u8()?;
        Ok(Self {
            slot_type1,
            slot1,
            slot_type2,
            slot2,
            item_id: s.read_u64()?,
            look_id: s.read_u64()?,
        })
    }

    fn run(self, _server: &GameServer, _conn: &mut GameConnection) {
        tracing::debug!(
            "ChangeItemLook, ItemId: {}, LookId: {}",
            self.item_id,
            self.look_id
        );
    }
}
sync_client_packet!(CSChangeItemLookPacket);

/// `CSConvertItemLookPacket` (`C# CSConvertItemLookPacket.Read`: `u64 baseId, u64 lookId,
/// bc npcObjId`; `stream.LeftBytes < sizeof(ulong) * 2 + 3` refuses the frame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSConvertItemLookPacket {
    pub base_id: u64,
    pub look_id: u64,
    pub npc_obj_id: u32,
}

impl CSConvertItemLookPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            base_id: s.read_u64()?,
            look_id: s.read_u64()?,
            npc_obj_id: s.read_bc()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(p) = active(conn) else { return };
        if !can_use_item_look_converter(server, &p, self.npc_obj_id) {
            inventory::send_error_message(&p, error_message::INVALID_TARGET, 0, true);
            return;
        }
        convert_item_look(server, &p, self.base_id, self.look_id);
    }
}
sync_client_packet!(CSConvertItemLookPacket);

/// `ItemLookConversion.CanUse(owner, npcObjId)`: `0` needs the `itemLookConvertInBag`
/// feature (bit 150); otherwise the target must be a live, visible NPC in the same world whose
/// authored template has `look_converter` set, within `3 m` of its model surface.
fn can_use_item_look_converter(server: &GameServer, p: &PlayerRef, npc_obj_id: u32) -> bool {
    if npc_obj_id == 0 {
        return server.systems.services.features(server).check_bit(150); // Feature.itemLookConvertInBag
    }
    let Some(world) = server.world.world_of(&WorldObject::from(p)) else {
        return false;
    };
    let Some(npc) = world.npc(npc_obj_id) else {
        return false;
    };
    let (template_id, invisible, dead) = {
        let d = npc.data();
        (d.unit.template_id, d.unit.invisible, d.unit.is_dead())
    };
    if invisible || dead {
        return false;
    }
    let Some(template) = server
        .game_data
        .systems
        .npcs
        .npc
        .templates
        .get(&template_id)
    else {
        return false;
    };
    if !template.look_converter {
        return false;
    }
    use crate::systems::skills::geometry::{distance_to, model_size, Target};
    let player = Target::Obj(WorldObject::from(p));
    let target = Target::Obj(WorldObject::from(&npc));
    let dist = distance_to(server, &player, &target, true);
    let radius = model_size(server, &target);
    dist.is_finite() && radius.is_finite() && dist - radius < 3.0
}

/// The body of `CSConvertItemLookPacket.Read` (`#135`: Bag-only image item, distinct items,
/// matching `ItemLookConvert` rule on both equipment pieces).
pub fn convert_item_look(server: &GameServer, p: &PlayerRef, base_id: u64, look_id: u64) {
    let inv = Inv::of(p);
    let (Some(to_image), Some(image_item)) = (inv.item_by_id(base_id), inv.item_by_id(look_id))
    else {
        inventory::send_error_message(p, error_message::FAILED_TO_USE_ITEM, 0, true);
        return;
    };
    if super::item_security::refuse_if_locked(p, &to_image)
        || super::item_security::refuse_if_locked(p, &image_item)
    {
        return;
    }
    let owner_id = u64::from(p.character_id);
    if base_id == look_id
        || to_image.owner_id != owner_id
        || image_item.owner_id != owner_id
        || !to_image.class.is_equip()
        || !image_item.class.is_equip()
        || !matches!(
            to_image.slot_type,
            slot_type::INVENTORY | slot_type::EQUIPMENT
        )
        || image_item.slot_type != slot_type::INVENTORY
    {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    }
    let data = &server.game_data.items;
    let (Some(to_template), Some(image_template)) = (
        data.template(to_image.template_id),
        data.template(image_item.template_id),
    ) else {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    };
    if to_template.equip().is_none() || image_template.equip().is_none() {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    }
    // `ItemLookConversion.GetConversion` (3.5 `AAC3500` 3b7fb71): same item implementation and
    // character gender, matching equipment conversion group, donor skin kind (2 or skinized
    // 3), and a target that uses the look as stat.
    if to_template.impl_id != image_template.impl_id {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    }
    if to_template.char_gender != image_template.char_gender {
        inventory::send_error_message(p, error_message::ITEM_LOOK_CONVERT_AS_DIFF_GENDER, 0, true);
        return;
    }
    let store_data = &server.game_data.systems.economy.store;
    let (Some(convert), Some(image_convert)) = (
        store_data.item_look_convert(to_image.template_id).copied(),
        store_data
            .item_look_convert(image_item.template_id)
            .copied(),
    ) else {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    };
    if convert.id == 0 || convert.id != image_convert.id {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
            0,
            true,
        );
        return;
    }
    let donor_skin_kind = match &image_template.kind {
        TemplateKind::Weapon(e) | TemplateKind::Armor(e) => e.skin_kind_id,
        _ => 0,
    };
    if donor_skin_kind != 2
        && (donor_skin_kind != 3 || !image_item.has_flag(crate::models::item::ITEM_FLAG_SKINIZED))
    {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_NOT_USE_AS_SKIN,
            0,
            true,
        );
        return;
    }
    let use_as_stat = match &to_template.kind {
        TemplateKind::Weapon(e) | TemplateKind::Armor(e) => e.use_as_stat,
        _ => false,
    };
    if !use_as_stat {
        inventory::send_error_message(
            p,
            error_message::ITEM_LOOK_CONVERT_AS_NOT_USE_AS_STAT,
            0,
            true,
        );
        return;
    }
    let image = if image_item.details.image_item_template_id != 0 {
        image_item.details.image_item_template_id
    } else {
        image_item.template_id
    };

    let mut txn = ItemTxn::begin(server);
    // Use powder: the full count must be there (excluding base/look items) before anything is
    // consumed (`consume_item` takes what is available and returns that total).
    let enough = {
        let bag = inv.bag();
        let g = bag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let available: i64 = g
            .items
            .iter()
            .filter(|i| {
                i.template_id == convert.required_item_id
                    && i.id != base_id
                    && i.id != look_id
                    && !i.has_flag(crate::models::item::ITEM_FLAG_SECURE)
            })
            .map(|i| i64::from(i.count))
            .sum();
        available >= i64::from(convert.required_item_count)
    };
    let used = if enough {
        inv.bag()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume_item(
                task_type::SKILL_REAGENTS,
                convert.required_item_id,
                convert.required_item_count,
                None,
                &mut txn.env,
            )
    } else {
        0
    };
    if used < convert.required_item_count || used <= 0 {
        // Not enough powder
        // Probably not the correct error, but the client should have already caught this
        txn.env.fx.send(
            p.character_id,
            crate::packets::world::SCErrorMsgPacket::new(
                error_message::NOT_ENOUGH_REQUIRED_ITEM,
                convert.required_item_id,
                true,
            ),
        );
        return;
    }

    // Update item looks
    let updated = inv.holder_of(base_id).and_then(|c| {
        let mut g = c.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let item = g.get_item_by_id_mut(base_id)?;
        item.details.image_item_template_id = image;
        item.dirty = true;
        Some(item.clone())
    });
    if let Some(item) = updated {
        txn.env.fx.send(
            p.character_id,
            SCItemTaskSuccessPacket {
                action: task_type::CONVERT_ITEM_LOOK,
                tasks: vec![ItemTask::update(&item)],
                force_remove: Vec::new(),
            },
        );
    }

    // Remove image item
    if let Some(holder) = inv.holder_of(look_id) {
        holder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove_item_task(task_type::SKILL_REAGENTS, look_id, true, &mut txn.env);
    }
}
