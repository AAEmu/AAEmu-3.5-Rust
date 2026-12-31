//! Port of `Core/Managers/AuctionManager.cs` and `Models/Game/Auction/**` (`AuctionLot`,
//! `AuctionBid`, `AuctionDisplay`, `AuctionSearch`, `AuctionDuration`, `AuctionSearchSortKind`,
//! `AuctionSearchSortOrder`, `AuctionHouseTask`) plus `Models/Game/Items/AuctionSettings.cs`
//! (the template's `auction_category_a/b/c`).
//!
//! * Lots live in [`AuctionManager`] (`server.systems.economy.auction`), keyed by lot id.
//! * Listed items are moved into the seller's `SlotType.Auction` container
//!   (`Inventory.AuctionAttachments`); the lot keeps a snapshot of the item and packets use the
//!   live item (`ItemManager.GetItemByItemId`) when it still exists.
//! * Results are delivered as `MailForAuction` mails through [`AuctionMailHooks`] (installed by
//!   the mail port), at the same point as the C# `Send()` calls. An online seller additionally
//!   gets [`SCAuctionMessagePacket`] for an accepted bid and for a sale.
//! * `AuctionHouseTask` (every 5 s) is [`AuctionManager::start_timer`], started from
//!   `System::start` after [`AuctionManager::load`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use aaemu_commons::{Marshal, PacketStream};
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use sqlx::{MySql, Row, Transaction};

use crate::db::{dt, int, min_value};
use crate::error::Result;
use crate::models::container::slot_type;
use crate::models::item::Item;
use crate::models::item_task::task_type;
use crate::server::GameServer;
use crate::systems::social::achievement::char_record_kind;
use crate::systems::social::achievement_hooks::{AchievementInput, RecordMatch};
use crate::systems::HookSlot;
use crate::world::PlayerRef;

use super::auction_packets::{
    SCAuctionBidPacket, SCAuctionCanceledPacket, SCAuctionLowestPricePacket,
    SCAuctionMessagePacket, SCAuctionPostedPacket, SCAuctionSearchedPacket,
};
use super::error_message;
use super::inventory::{self, Inv, ItemTxn};

/// `AuctionManager.MaxListingFee` (100g; 100 copper = 1 silver, 100 silver = 1 gold).
pub const MAX_LISTING_FEE: i32 = 1_000_000;

/// Lots per result page (`Helpers.SplitArray(articles, 9)`).
pub const PAGE_SIZE: usize = 9;

/// `AuctionDuration` (byte; any value can arrive from the client).
pub mod auction_duration {
    pub const HOURS_6: u8 = 0;
    pub const HOURS_12: u8 = 1;
    pub const HOURS_24: u8 = 2;
    pub const HOURS_48: u8 = 3;
}

/// `SCAuctionMessagePacket.msgType`: the client raises ui event 0x1fc (`AUCTION_BIDDEN`) for 0
/// and 0x1fd (`AUCTION_BOUGHT_BY_SOMEONE`) for 1 (`FUN_394cf660`); other values are ignored.
pub mod auction_message {
    pub const BIDDEN: u8 = 0;
    pub const BOUGHT_BY_SOMEONE: u8 = 1;
}

/// `AuctionSearchSortKind`.
pub mod sort_kind {
    pub const DEFAULT: u8 = 0;
    pub const EVALUATED: u8 = 1;
    pub const ITEM_NAME: u8 = 2;
    pub const ITEM_LEVEL: u8 = 3;
    pub const EXPIRE_DATE: u8 = 4;
    pub const BID_PRICE: u8 = 5;
    pub const DIRECT_PRICE: u8 = 6;
}

/// `AuctionSearchSortOrder`.
pub mod sort_order {
    pub const ASC: u8 = 0;
    pub const DESC: u8 = 1;
}

/// `AuctionSearch.filter` of the client's declare-siege tab: `X2Auction.SearchDeclareSiege`
/// zeroes the search block, sets `filter = 1` and sends it (EVIDENCED, client decompile).
pub const SEARCH_FILTER_DECLARE_SIEGE: i32 = 1;

/// `auction_a_categories` id 11 (`declare_siege`): the six Siege Camp items that the declare
/// tab lists.
pub const DECLARE_SIEGE_CATEGORY: i32 = 11;

/// `AuctionLot`.
#[derive(Debug, Clone, PartialEq)]
pub struct AuctionLot {
    pub id: u64,
    /// `AuctionDuration` (0 = 6 h, 1 = 12 h, 2 = 24 h, 3 = 48 h).
    pub duration: u8,
    /// `Item` (`null` when the item id of a DB row no longer exists).
    pub item: Option<Item>,
    pub end_time: DateTime<Utc>,
    pub world_id: u8,
    pub client_id: u32,
    pub client_name: String,
    pub start_money: i32,
    pub direct_money: i32,
    pub post_date: DateTime<Utc>,
    /// `AuctionLot.ChargePercent` (3.5; default 1000).
    pub charge_percent: i32,
    pub bid_world_id: u8,
    pub bidder_id: u32,
    pub bidder_name: String,
    pub bid_money: i32,
    pub extra: i32,
    /// `IsDirty`.
    pub dirty: bool,
}

impl AuctionLot {
    /// `TimeLeft` (seconds; the C# casts a negative double to ulong).
    pub fn time_left(&self, now: DateTime<Utc>) -> u64 {
        (self.end_time - now).num_seconds().max(0) as u64
    }

    /// `Item.Id` (0 without item).
    pub fn item_id(&self) -> u64 {
        self.item.as_ref().map_or(0, |i| i.id)
    }

    /// `Item.TemplateId` (0 without item).
    pub fn item_template_id(&self) -> u32 {
        self.item.as_ref().map_or(0, |i| i.template_id)
    }

    /// A lot posted by the server itself: no player seller (`client_id = 0`, empty name). The
    /// 1.2 data posts the six Siege Camps this way (`auction_post_siege_items`). Settlement must
    /// never mail or pay a seller, and an expiry without bids deletes the item instead of
    /// returning it (assumed: retail has no seller to return it to).
    pub fn is_system_lot(&self) -> bool {
        self.client_id == 0
    }

    fn escrowed_item(&self, server: &GameServer) -> Option<Item> {
        let item = self.item.as_ref()?;
        server
            .items
            .auction_escrowed_item(self.client_id, item.id)
            .filter(|live| {
                live.template_id == item.template_id && live.create_time == item.create_time
            })
    }

    /// The lot with `Item` replaced by the live item object (`ItemManager.GetItemByItemId`),
    /// as the C# lot references the item object itself.
    pub fn with_live_item(&self, server: &GameServer) -> AuctionLot {
        let mut lot = self.clone();
        if let Some(live) = self
            .item
            .as_ref()
            .and_then(|i| server.items.item_by_id(i.id))
        {
            lot.item = Some(live);
        }
        lot
    }
}

impl Marshal for AuctionLot {
    /// `AuctionLot.Write`.
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.id).write_u8(self.duration);
        match &self.item {
            Some(item) => {
                item.write(s);
            }
            // C#: NullReferenceException. Written as an empty item (template id 0).
            None => {
                s.write_u32(0);
            }
        }
        s.write_u8(self.world_id)
            .write_u32(self.client_id)
            .write_str(&self.client_name)
            .write_i32(self.start_money)
            .write_i32(self.direct_money)
            .write_date_time(self.post_date)
            .write_i32(self.charge_percent)
            .write_u8(self.bid_world_id)
            .write_u32(self.bidder_id)
            .write_str(&self.bidder_name)
            .write_i32(self.bid_money)
            .write_i32(self.extra);
    }
}

/// `AuctionBid`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuctionBid {
    pub lot_id: u64,
    pub world_id: u8,
    pub bidder_id: u32,
    pub bidder_name: String,
    pub money: i32,
}

impl AuctionBid {
    /// `AuctionBid.Read`.
    pub fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            lot_id: s.read_u64()?,
            world_id: s.read_u8()?,
            bidder_id: s.read_u32()?,
            bidder_name: s.read_string()?,
            money: s.read_i32()?,
        })
    }
}

impl Marshal for AuctionBid {
    /// `AuctionBid.Write`.
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.lot_id)
            .write_u8(self.world_id)
            .write_u32(self.bidder_id)
            .write_str(&self.bidder_name)
            .write_i32(self.money);
    }
}

/// `AuctionSearch` (`Models/Game/Auction/Templates/AuctionSearchTemplate.cs`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuctionSearch {
    pub keyword: String,
    pub exact_match: bool,
    pub grade: u8,
    pub category_a: u8,
    pub category_b: u8,
    pub category_c: u8,
    pub page: i32,
    pub client_id: u32,
    pub filter: i32,
    pub world_id: u8,
    pub min_item_level: u8,
    pub max_item_level: u8,
    pub sort_kind: u8,
    pub sort_order: u8,
}

impl AuctionSearch {
    /// `AuctionSearch.Read`.
    pub fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            keyword: s.read_string()?,
            exact_match: s.read_bool()?,
            grade: s.read_u8()?,
            category_a: s.read_u8()?,
            category_b: s.read_u8()?,
            category_c: s.read_u8()?,
            page: s.read_i32()?,
            client_id: s.read_u32()?,
            filter: s.read_i32()?,
            world_id: s.read_u8()?,
            min_item_level: s.read_u8()?,
            max_item_level: s.read_u8()?,
            sort_kind: s.read_u8()?,
            sort_order: s.read_u8()?,
        })
    }
}

impl Marshal for AuctionSearch {
    /// `AuctionSearch.Write`.
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.keyword)
            .write_bool(self.exact_match)
            .write_u8(self.grade)
            .write_u8(self.category_a)
            .write_u8(self.category_b)
            .write_u8(self.category_c)
            .write_i32(self.page)
            .write_u32(self.client_id)
            .write_i32(self.filter)
            .write_u8(self.world_id)
            .write_u8(self.min_item_level)
            .write_u8(self.max_item_level)
            .write_u8(self.sort_kind)
            .write_u8(self.sort_order);
    }
}

/// An item as read by the base `Item.Read` (client copies inside C->S lots; only used to keep
/// the stream position, the server never trusts it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WireItem {
    pub template_id: u32,
    pub id: u64,
    pub grade: u8,
    pub flags: u8,
    pub count: i32,
    pub detail_type: u8,
    pub detail: Vec<u8>,
    pub create_time: i64,
    pub lifespan_mins: i32,
    pub made_unit_id: u32,
    pub world_id: u8,
    pub unsecure_time: i64,
    pub unpack_time: i64,
    pub charge_use_skill_time: i64,
}

impl WireItem {
    /// `Item.Read` + the base `Item.ReadDetails`.
    pub fn read(s: &mut PacketStream) -> Result<Self> {
        let mut i = WireItem {
            template_id: s.read_u32()?,
            ..WireItem::default()
        };
        if i.template_id == 0 {
            return Ok(i);
        }
        i.id = s.read_u64()?;
        i.grade = s.read_u8()?;
        i.flags = s.read_u8()?;
        i.count = s.read_i32()?;
        i.detail_type = s.read_u8()?;
        if i.detail_type == crate::models::item::detail_type::EQUIPMENT {
            // 3.5 `EquipItem.ReadDetails`: minimum 38 bytes (the five PISC groups are
            // variable-length); parse them the same way `read_wire_item` does.
            const MIN_EQUIP_DETAIL: usize = 38;
            if s.remaining() < MIN_EQUIP_DETAIL {
                s.read_bytes(MIN_EQUIP_DETAIL)?;
            }
            s.read_u8()?; // durability
            s.read_i16()?; // chargeCount
            s.read_i64()?; // chargeTime
            s.read_u16()?; // temperPhysical
            s.read_u16()?; // temperMagical
            for count in [4usize, 4, 4, 4, 2] {
                s.read_pisc(count)?;
            }
        } else {
            let len = crate::models::item::detail_body_len(i.detail_type);
            if len > 0 && s.remaining() >= len {
                i.detail = s.read_bytes(len)?;
            }
        }
        i.create_time = s.read_i64()?;
        i.lifespan_mins = s.read_i32()?;
        i.made_unit_id = s.read_u32()?;
        i.world_id = s.read_u8()?;
        i.unsecure_time = s.read_i64()?;
        i.unpack_time = s.read_i64()?;
        i.charge_use_skill_time = s.read_i64()?;
        Ok(i)
    }
}

/// An `AuctionLot` as read by `AuctionLot.Read` (C->S packets; `AuctionDisplay` wraps one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientAuctionLot {
    pub id: u64,
    pub duration: u8,
    pub item: WireItem,
    pub world_id: u8,
    pub client_id: u32,
    pub client_name: String,
    pub start_money: i32,
    pub direct_money: i32,
    /// `DateTime.FromBinary(ReadInt64())` (raw value).
    pub post_date: i64,
    pub charge_percent: i32,
    pub bid_world_id: u8,
    pub bidder_id: u32,
    pub bidder_name: String,
    pub bid_money: i32,
    pub extra: i32,
}

impl ClientAuctionLot {
    /// `AuctionLot.Read`.
    pub fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            id: s.read_u64()?,
            duration: s.read_u8()?,
            item: WireItem::read(s)?,
            world_id: s.read_u8()?,
            client_id: s.read_u32()?,
            client_name: s.read_string()?,
            start_money: s.read_i32()?,
            direct_money: s.read_i32()?,
            post_date: s.read_i64()?,
            charge_percent: s.read_i32()?,
            bid_world_id: s.read_u8()?,
            bidder_id: s.read_u32()?,
            bidder_name: s.read_string()?,
            bid_money: s.read_i32()?,
            extra: s.read_i32()?,
        })
    }
}

/// One `MailForAuction` (constructor arguments + the `FinalizeFor*` call + `Send()`).
///
/// `item` variants carry a snapshot of the item object the C# passes to the constructor. For
/// `SaleSeller` / `SaleBuyer` / `Fail` it is the listed item, which still sits in the seller's
/// `SlotType.Auction` container (C#: `_holdingContainer` stays the auction container; the
/// finalizer only sets `OwnerId` / `SlotType = Mail` on it). For `Cancel` it is a new item
/// (`ItemManager.Create(template, count, grade)`) registered as a loose item in
/// `server.items` (the original item stays in the auction container, C# bug mirrored).
#[derive(Debug, Clone, PartialEq)]
pub enum AuctionMail {
    /// `new MailForAuction(item, sellerId, buyoutPrice, listingFee)`
    /// `.FinalizeForSaleSeller(sellerShare, tradeTaxFee)` (money only, no attachment).
    SaleSeller {
        item: Item,
        seller_id: u32,
        buyout_price: i32,
        listing_fee: i32,
        seller_share: i32,
        trade_tax_fee: i32,
    },
    /// `new MailForAuction(item, sellerId, buyoutPrice, listingFee).FinalizeForSaleBuyer(buyerId)`
    /// (item attached; `buyer_id` is `NameManager.GetCharacterId(buyerName)`, 0 if unknown).
    SaleBuyer {
        item: Item,
        seller_id: u32,
        buyout_price: i32,
        listing_fee: i32,
        buyer_id: u32,
    },
    /// `new MailForAuction(item, sellerId, buyoutPrice, listingFee).FinalizeForCancel()`.
    Cancel {
        item: Item,
        seller_id: u32,
        buyout_price: i32,
        listing_fee: i32,
    },
    /// `new MailForAuction(item, sellerId, buyoutPrice, listingFee).FinalizeForFail()`.
    Fail {
        item: Item,
        seller_id: u32,
        buyout_price: i32,
        listing_fee: i32,
    },
    /// `new MailForAuction(itemTemplateId, sellerId, buyoutPrice, listingFee)`
    /// `.FinalizeForBidFail(previousBuyerId, previousBid)` (refund of the outbid money).
    BidFail {
        item_template_id: u32,
        seller_id: u32,
        buyout_price: i32,
        listing_fee: i32,
        previous_buyer_id: u32,
        previous_bid: i32,
    },
}

/// Sends the live auction notice to the seller when the character is online; an offline seller
/// gets only the result mail (`AuctionMail::SaleSeller` / `BidFail`).
fn notify_seller(server: &GameServer, seller_id: u32, msg_type: u8, item_type: u32, money: i32) {
    if let Some(seller) = server.world.character_by_id(seller_id) {
        seller.send(SCAuctionMessagePacket {
            msg_type,
            item_type,
            money_amount: money,
        });
    }
}

/// Credits `kind_id` (+1) to the online character `character_id`, if any.
fn report_auction(server: &GameServer, character_id: u32, kind_id: u32) {
    if let Some(player) = server.world.character_by_id(character_id) {
        crate::systems::report_achievement(
            server,
            &player,
            AchievementInput::Increment {
                kind_id,
                amount: 1,
                matcher: RecordMatch::Any,
            },
        );
    }
}

/// `MailForAuction` creation + `Send()`, implemented by the mail port and installed into
/// `server.systems.economy.auction.mail`. Called at the C# `Send()` point, with no container /
/// character lock held and outside any `ItemTxn` (the implementation may start its own), but
/// while the auction operation lock is held: it must not call back into [`AuctionManager`].
/// The return value is `Send()`'s: a `false` keeps the lot (or the refund) and the settlement is
/// retried on the next auction tick (deviation from the C#, which ignored it). Without a hook
/// the mail is not delivered.
pub trait AuctionMailHooks: Send + Sync {
    fn send_auction_mail(&self, server: &GameServer, mail: AuctionMail) -> bool;
}

/// `AuctionManager`.
#[derive(Debug, Default)]
pub struct AuctionManager {
    /// `AuctionLots` (by id; the C# `ConcurrentDictionary` enumeration order is replaced by id
    /// order). `RwLock` lets concurrent auction searches run in parallel without blocking bids.
    lots: std::sync::RwLock<BTreeMap<u64, AuctionLot>>,
    /// `DeletedAuctionItemIds`.
    deleted: Mutex<Vec<u64>>,
    deletion_versions: Mutex<BTreeMap<u64, Arc<()>>>,
    pending_save: Mutex<Option<AuctionSaveBatch>>,
    /// Result mails that could not be delivered; retried by `update_auction_house`.
    pending: Mutex<Vec<PendingSettlement>>,
    /// `MailForAuction` delivery (mail port).
    pub mail: HookSlot<dyn AuctionMailHooks>,
    /// Auction operation lock (taken before any `ItemTxn`).
    op: Mutex<()>,
}

#[derive(Debug)]
pub(crate) struct AuctionSaveBatch {
    deleted: Vec<(u64, Arc<()>)>,
    dirty: Vec<AuctionLot>,
}

/// Retries (one per auction tick, every 5 s) before a settlement whose mail can never be delivered
/// (e.g. the receiver character was deleted) is given up: one hour.
pub(crate) const MAX_SETTLEMENT_RETRIES: u32 = 720;

/// A settlement whose mails are not all out yet. The lot stays in `lots` until every mail of a
/// lot-removing settlement (`sold` / `fail` / `cancel`) has been delivered; refund-only entries
/// (`remove_lot == false`) let the lot continue while the outbid money is retried.
#[derive(Debug, Clone)]
struct PendingSettlement {
    lot: AuctionLot,
    remove_lot: bool,
    /// Buyer of a completed sale (the achievement credit runs once, when the mails are out).
    buyer_id: Option<u32>,
    mails: Vec<PendingAuctionMail>,
    /// Failed retries by `update_auction_house` so far (bounded by `MAX_SETTLEMENT_RETRIES`).
    retries: u32,
}

#[derive(Debug, Clone)]
struct PendingAuctionMail {
    mail: AuctionMail,
    sent: bool,
}

/// The lot deposit the 1.2 client shows and the server charges: `price = direct > 0 ? direct :
/// start`, `fee = floor(price * rate + 0.5)`, at least 1, capped at `MaxListingFee`.
///
/// The client computes it in `X2Auction.CalcDeposit` (`putup.alb` proto 0.5) through
/// `FUN_398a6060` (x2game), reading the rate per duration class from `content_configs` id
/// `12 + duration` (times 0.001) and the cap from id 40. Those are data rows, not client
/// constants: in every 1.2-era database we have they are 10 / 20 / 30 / 40 and 1,000,000
/// (`ui_texts` 5389/5390 `auction_deposit_ratio_diff_body` / `auction_deposit_limit_diff_body`
/// are the mails for a changed multiplier / upper limit). The constants here equal them, and
/// are the C# server's values: 1 % per duration step (`0.01 * (duration + 1)`) and 1,000,000.
/// They are not read from `server.game_data.content_configs` (this function has no server
/// handle), so a database with other rows would show the client a different deposit than the
/// server charges.
pub fn listing_fee(direct_money: i32, start_money: i32, duration: u8) -> i32 {
    let price = if direct_money > 0 {
        direct_money
    } else {
        start_money
    };
    let fee = (f64::from(price) * 0.01 * f64::from(i32::from(duration) + 1) + 0.5).floor();
    if fee < 1.0 {
        1
    } else if fee > f64::from(MAX_LISTING_FEE) {
        MAX_LISTING_FEE
    } else {
        fee as i32
    }
}

/// `SortArticles(articles, kind, order)` (LINQ `OrderBy` is stable; unknown kinds keep the
/// order).
pub fn sort_articles(
    server: &GameServer,
    mut articles: Vec<AuctionLot>,
    kind: u8,
    order: u8,
) -> Vec<AuctionLot> {
    fn by<K: Ord>(v: &mut [AuctionLot], order: u8, key: impl Fn(&AuctionLot) -> K) {
        if order == sort_order::ASC {
            v.sort_by_key(|l| key(l));
        } else {
            v.sort_by_key(|l| std::cmp::Reverse(key(l)));
        }
    }
    let level = |l: &AuctionLot| {
        server
            .game_data
            .items
            .template(l.item_template_id())
            .map_or(0, |t| t.level)
    };
    match kind {
        sort_kind::BID_PRICE => by(&mut articles, order, |l| l.start_money.max(l.bid_money)),
        sort_kind::DIRECT_PRICE => by(&mut articles, order, |l| l.direct_money),
        sort_kind::EXPIRE_DATE => by(&mut articles, order, |l| l.end_time),
        sort_kind::ITEM_LEVEL => by(&mut articles, order, level),
        _ => {}
    }
    articles
}

impl AuctionManager {
    fn lots(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<u64, AuctionLot>> {
        self.lots.write().unwrap_or_else(|e| e.into_inner())
    }

    fn lots_read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<u64, AuctionLot>> {
        self.lots.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Snapshot of `AuctionLots.Values`.
    pub fn all_lots(&self) -> Vec<AuctionLot> {
        self.lots_read().values().cloned().collect()
    }

    /// `GetAuctionLotFromId`.
    pub fn lot(&self, id: u64) -> Option<AuctionLot> {
        self.lots_read().get(&id).cloned()
    }

    /// Updates the cached seller / bidder names of a renamed character. Returns the number of
    /// changed name fields. The caller owns `SaveManager::transaction_lock`, so a dirty lot
    /// cannot be saved with the old names after this swap.
    pub fn rename_character(&self, character_id: u32, new_name: &str) -> usize {
        let mut lots = self.lots();
        let mut changed = 0;
        for lot in lots.values_mut() {
            if lot.client_id == character_id && lot.client_name != new_name {
                lot.client_name = new_name.to_string();
                changed += 1;
            }
            if lot.bidder_id == character_id && lot.bidder_name != new_name {
                lot.bidder_name = new_name.to_string();
                changed += 1;
            }
        }
        changed
    }

    /// Snapshot of `DeletedAuctionItemIds`.
    pub fn deleted_ids(&self) -> Vec<u64> {
        self.deleted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Replaces a lot (tests / `UpdateAuctionLotInList`).
    pub fn set_lot(&self, lot: AuctionLot) {
        self.lots().insert(lot.id, lot);
    }

    /// `AddAuctionLot`.
    pub fn add_auction_lot(&self, lot: AuctionLot) {
        let mut lots = self.lots();
        if lots.contains_key(&lot.id) {
            tracing::warn!(
                "Unable to add Auction Lot with Id {}, possible duplicate Id",
                lot.id
            );
            return;
        }
        lots.insert(lot.id, lot);
    }

    /// `RemoveAuctionLot`.
    fn remove_auction_lot(&self, server: &GameServer, id: u64) {
        let mut lots = self.lots();
        if !lots.contains_key(&id) {
            return;
        }
        server.ids.auction.release_id(id as u32);
        self.deleted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(id);
        self.deletion_versions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(()));
        lots.remove(&id);
    }

    /// `mail.Send()` (never inside an `ItemTxn`). `false` = the mail was not stored.
    fn deliver_mail(&self, server: &GameServer, mail: &AuctionMail) -> bool {
        match self.mail.get() {
            Some(h) => h.send_auction_mail(server, mail.clone()),
            None => {
                tracing::warn!("Auction mail not delivered (no mail hook): {mail:?}");
                false
            }
        }
    }

    /// Whether `lot_id` has a lot-removing settlement whose mails are not all out yet.
    fn is_settling(&self, lot_id: u64) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p.remove_lot && p.lot.id == lot_id)
    }

    /// Sends the mails of `settlement` that are not out yet; `true` when all were delivered.
    fn deliver_settlement(&self, server: &GameServer, settlement: &mut PendingSettlement) -> bool {
        let has_pending_attachment = settlement.mails.iter().any(|pending| {
            !pending.sent
                && matches!(
                    pending.mail,
                    AuctionMail::SaleBuyer { .. }
                        | AuctionMail::Cancel { .. }
                        | AuctionMail::Fail { .. }
                )
        });
        if has_pending_attachment && settlement.lot.escrowed_item(server).is_none() {
            tracing::warn!(
                lot_id = settlement.lot.id,
                "Discarding stale auction attachment"
            );
            let refund = settlement
                .mails
                .iter()
                .find_map(|pending| match &pending.mail {
                    AuctionMail::SaleBuyer {
                        item,
                        seller_id,
                        buyout_price,
                        buyer_id,
                        ..
                    } if !pending.sent => Some(PendingAuctionMail {
                        mail: AuctionMail::BidFail {
                            item_template_id: item.template_id,
                            seller_id: *seller_id,
                            buyout_price: settlement.lot.direct_money,
                            listing_fee: 0,
                            previous_buyer_id: *buyer_id,
                            previous_bid: *buyout_price,
                        },
                        sent: false,
                    }),
                    _ => None,
                });
            settlement.mails = refund.into_iter().collect();
            settlement.buyer_id = None;
            settlement.retries = 0;
        }
        for pending in settlement.mails.iter_mut().filter(|m| !m.sent) {
            if !self.deliver_mail(server, &pending.mail) {
                return false;
            }
            pending.sent = true;
        }
        true
    }

    /// Finishes a settlement whose mails are out: the lot can be removed (once).
    fn complete_settlement(&self, server: &GameServer, settlement: &PendingSettlement) {
        if !settlement.remove_lot {
            return;
        }
        if let Some(buyer_id) = settlement.buyer_id {
            self.report_sale(server, &settlement.lot, buyer_id);
        }
        self.remove_auction_lot(server, settlement.lot.id);
    }

    /// `AUCTION_SOLD` / `AUCTION_BUY`: only a party that is online is credited.
    fn report_sale(&self, server: &GameServer, lot: &AuctionLot, buyer_id: u32) {
        if !lot.is_system_lot() {
            report_auction(server, lot.client_id, char_record_kind::AUCTION_SOLD);
        }
        report_auction(server, buyer_id, char_record_kind::AUCTION_BUY);
    }

    /// Deletes the item of a lot that has no seller to return it to: the holding container
    /// loses it, the item row is queued for deletion and its id released. A player lot's item
    /// sits in the seller's auction container; a system lot's is loose.
    fn delete_lot_item(&self, server: &GameServer, lot: &AuctionLot) {
        let Some(item) = lot.escrowed_item(server) else {
            tracing::warn!(lot_id = lot.id, "Discarding stale auction attachment");
            return;
        };
        if let Some((container, _)) =
            server
                .items
                .escrowed_item(lot.client_id, slot_type::AUCTION, item.id)
        {
            container
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove_item(item.id);
        }
        server.items.release_id(item.id, &server.ids.item);
    }

    /// A lot whose escrow item's own lifetime ran out before settlement: nothing can be
    /// delivered, so the winner is refunded in full through the normal bid-fail mail and the
    /// item is deleted. No seller share is paid and no `AUCTION_BUY`/`AUCTION_SOLD` record is
    /// credited. The refund mail is delivered before any state changes: a refused mail keeps
    /// the lot for the next tick instead of losing the refund (a pending settlement would not
    /// survive a restart). A winner that no longer resolves to a character cannot be mailed;
    /// the item is released with an error instead of retrying a permanent failure.
    fn refund_expired_lot(
        &self,
        server: &GameServer,
        lot: &AuctionLot,
        item: &Item,
        buyer_id: u32,
        sold_amount: i32,
    ) {
        if buyer_id != 0 && server.names.get_character_name(buyer_id).is_some() {
            let refund = AuctionMail::BidFail {
                item_template_id: item.template_id,
                seller_id: lot.client_id,
                buyout_price: lot.direct_money,
                listing_fee: 0,
                previous_buyer_id: buyer_id,
                previous_bid: sold_amount,
            };
            if !self.deliver_mail(server, &refund) {
                tracing::warn!(
                    "Auction lot {}: the item expired but the refund mail was not delivered; keeping the lot for the next tick",
                    lot.id
                );
                return;
            }
        } else {
            tracing::error!(
                "Auction lot {}: item {} expired in auction escrow and the winner {buyer_id} cannot receive a refund mail; deleting it",
                lot.id,
                item.template_id
            );
        }
        tracing::warn!(
            "Auction lot {}: item {} expired in auction escrow; deleted it",
            lot.id,
            item.template_id
        );
        self.delete_lot_item(server, lot);
        self.remove_auction_lot(server, lot.id);
    }

    /// Sends the settlement now; when a mail fails the lot (or refund) stays pending for the
    /// next `update_auction_house`. Returns whether it completed.
    fn queue_settlement(&self, server: &GameServer, mut settlement: PendingSettlement) -> bool {
        let lot_id = settlement.lot.id;
        if self.deliver_settlement(server, &mut settlement) {
            self.complete_settlement(server, &settlement);
            return true;
        }
        tracing::warn!(
            "Auction lot {lot_id}: settlement mail not delivered, keeping it and retrying"
        );
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(settlement);
        false
    }

    /// Delivers an outbid refund; keeps it for the next tick when the mail cannot be sent.
    /// The lot itself keeps running with its new bidder.
    fn queue_refund(&self, server: &GameServer, lot: &AuctionLot, mail: AuctionMail) {
        let duplicate = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p.mails.iter().any(|m| !m.sent && m.mail == mail));
        if duplicate {
            return;
        }
        self.queue_settlement(
            server,
            PendingSettlement {
                lot: lot.clone(),
                remove_lot: false,
                buyer_id: None,
                retries: 0,
                mails: vec![PendingAuctionMail { mail, sent: false }],
            },
        );
    }

    /// Gives up a settlement whose mail was refused `MAX_SETTLEMENT_RETRIES` times: the unsent
    /// mails are lost, but a lot-removing settlement no longer keeps its lot alive forever.
    fn abandon_settlement(&self, server: &GameServer, settlement: &PendingSettlement) {
        let unsent: Vec<&AuctionMail> = settlement
            .mails
            .iter()
            .filter(|m| !m.sent)
            .map(|m| &m.mail)
            .collect();
        tracing::error!(
            "Auction lot {}: giving up the settlement after {} failed mail retries (seller {}, remove lot {}); undelivered mails dropped: {unsent:?}",
            settlement.lot.id,
            settlement.retries,
            settlement.lot.client_id,
            settlement.remove_lot
        );
        if settlement.remove_lot {
            self.remove_auction_lot(server, settlement.lot.id);
        }
    }

    /// Retries the settlements whose mails failed (`AuctionHouseTask`).
    fn retry_pending_settlements(&self, server: &GameServer) {
        let queued = std::mem::take(&mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()));
        let mut failed = Vec::new();
        for mut settlement in queued {
            if self.deliver_settlement(server, &mut settlement) {
                self.complete_settlement(server, &settlement);
            } else {
                settlement.retries = settlement.retries.saturating_add(1);
                let settling_refund = settlement.remove_lot
                    && settlement
                        .mails
                        .iter()
                        .any(|mail| !mail.sent && matches!(mail.mail, AuctionMail::BidFail { .. }));
                if settlement.retries >= MAX_SETTLEMENT_RETRIES && !settling_refund {
                    self.abandon_settlement(server, &settlement);
                } else {
                    failed.push(settlement);
                }
            }
        }
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(failed);
    }

    /// Serialises auction operations inside the item operation scope. Mail callbacks may
    /// start ItemTxn while this lock is held, so mutating entries acquire the scope first.
    fn op(&self) -> MutexGuard<'_, ()> {
        self.op.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn operation_lock(&self) -> MutexGuard<'_, ()> {
        self.op()
    }

    #[cfg(test)]
    pub(super) fn try_operation_lock(&self) -> std::sync::TryLockResult<MutexGuard<'_, ()>> {
        self.op.try_lock()
    }

    pub(crate) fn prepare_save(&self, server: &GameServer) -> AuctionSaveBatch {
        let ids = self.deleted_ids();
        let versions = self
            .deletion_versions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        AuctionSaveBatch {
            deleted: ids
                .into_iter()
                .filter_map(|id| versions.get(&id).cloned().map(|v| (id, v)))
                .collect(),
            dirty: self
                .lots()
                .values()
                .filter(|lot| lot.dirty)
                .map(|lot| lot.with_live_item(server))
                .collect(),
        }
    }

    pub fn commit_save(&self) {
        let Some(batch) = self
            .pending_save
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return;
        };
        let mut versions = self
            .deletion_versions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut deleted = self.deleted.lock().unwrap_or_else(|e| e.into_inner());
        for (id, version) in batch.deleted {
            if versions.get(&id).is_some_and(|v| Arc::ptr_eq(v, &version)) {
                versions.remove(&id);
                deleted.retain(|pending| *pending != id);
            }
        }
        drop(deleted);
        drop(versions);
        let mut lots = self.lots();
        for snapshot in batch.dirty {
            if let Some(live) = lots.get_mut(&snapshot.id) {
                if *live == snapshot {
                    live.dirty = false;
                }
            }
        }
    }

    /// `RemoveAuctionLotSold(itemToRemove, buyer, soldAmount)`.
    fn remove_auction_lot_sold(
        &self,
        server: &GameServer,
        lot: &AuctionLot,
        buyer_id: u32,
        sold_amount: i32,
    ) {
        if !self.lots().contains_key(&lot.id) || self.is_settling(lot.id) {
            return;
        }
        let Some(new_item) = lot.escrowed_item(server) else {
            tracing::warn!(lot_id = lot.id, "Discarding stale auction attachment");
            if buyer_id == 0 {
                self.remove_auction_lot(server, lot.id);
                return;
            }
            self.queue_settlement(
                server,
                PendingSettlement {
                    lot: lot.clone(),
                    remove_lot: true,
                    buyer_id: None,
                    retries: 0,
                    mails: vec![PendingAuctionMail {
                        mail: AuctionMail::BidFail {
                            item_template_id: lot.item_template_id(),
                            seller_id: lot.client_id,
                            buyout_price: lot.direct_money,
                            listing_fee: 0,
                            previous_buyer_id: buyer_id,
                            previous_bid: sold_amount,
                        },
                        sent: false,
                    }],
                },
            );
            return;
        };
        // The item's own lifetime can end while it sits in escrow (no container timer visits
        // the auction container): never deliver it after that, refund the winner instead.
        if super::item_timers::expired_at(&new_item, Utc::now().timestamp()) {
            self.refund_expired_lot(server, lot, &new_item, buyer_id, sold_amount);
            return;
        }
        // 3.5 `AuctionManager`: active-premium sellers pay a 5% sale fee, others 10%.
        let sale_fee_rate = if server
            .world
            .character_by_id(lot.client_id)
            .is_some_and(|seller| seller.data().premium)
        {
            0.05
        } else {
            0.10
        };
        let money_after_fee = f64::from(sold_amount) * (1.0 - sale_fee_rate);
        let recalculated_fee = listing_fee(lot.direct_money, lot.start_money, lot.duration);
        if !lot.is_system_lot() {
            notify_seller(
                server,
                lot.client_id,
                auction_message::BOUGHT_BY_SOMEONE,
                new_item.template_id,
                sold_amount,
            );
        }
        let mut mails = Vec::new();
        if !lot.is_system_lot() {
            mails.push(AuctionMail::SaleSeller {
                item: new_item.clone(),
                seller_id: lot.client_id,
                buyout_price: sold_amount,
                listing_fee: recalculated_fee,
                seller_share: money_after_fee as i32,
                trade_tax_fee: (f64::from(sold_amount) - money_after_fee) as i32,
            });
        }
        mails.push(AuctionMail::SaleBuyer {
            item: new_item,
            seller_id: lot.client_id,
            buyout_price: sold_amount,
            listing_fee: recalculated_fee,
            buyer_id,
        });
        self.queue_settlement(
            server,
            PendingSettlement {
                lot: lot.clone(),
                remove_lot: true,
                buyer_id: Some(buyer_id),
                retries: 0,
                mails: mails
                    .into_iter()
                    .map(|mail| PendingAuctionMail { mail, sent: false })
                    .collect(),
            },
        );
    }

    /// `RemoveAuctionLotFail(itemToRemove)`.
    fn remove_auction_lot_fail(&self, server: &GameServer, lot: &AuctionLot) {
        if !self.lots().contains_key(&lot.id) || self.is_settling(lot.id) {
            return;
        }
        if lot.bidder_id != 0 || !lot.bidder_name.is_empty() {
            // Player won the bid
            let buyer_id = if lot.bidder_id != 0 {
                lot.bidder_id
            } else {
                server.names.get_character_id(&lot.bidder_name)
            };
            self.remove_auction_lot_sold(server, lot, buyer_id, lot.bid_money);
            return;
        }
        if lot.is_system_lot() {
            // No seller to return an unsold system lot to: the item is destroyed with it.
            self.delete_lot_item(server, lot);
            self.remove_auction_lot(server, lot.id);
            return;
        }
        // Item did not sell by end of the timer.
        let Some(new_item) = lot.escrowed_item(server) else {
            tracing::warn!(lot_id = lot.id, "Discarding stale auction attachment");
            self.remove_auction_lot(server, lot.id);
            return;
        };
        let recalculated_fee = listing_fee(lot.direct_money, lot.start_money, lot.duration);
        self.queue_settlement(
            server,
            PendingSettlement {
                lot: lot.clone(),
                remove_lot: true,
                buyer_id: None,
                retries: 0,
                mails: vec![PendingAuctionMail {
                    mail: AuctionMail::Fail {
                        item: new_item,
                        seller_id: lot.client_id,
                        buyout_price: lot.direct_money,
                        listing_fee: recalculated_fee,
                    },
                    sent: false,
                }],
            },
        );
    }

    /// `CancelAuctionLot(player, auctionId)`: only the seller may cancel a lot without bids.
    /// Return the original escrow item, preserving its ID and details.
    pub fn cancel_auction_lot(&self, server: &GameServer, player: &PlayerRef, auction_id: u64) {
        let _items = server.systems.economy.operation_scope();
        let _op = self.op();
        let Some(mut lot) = self.lot(auction_id) else {
            tracing::debug!("AuctionLot with ID {auction_id} not found.");
            return;
        };
        if lot.client_id != player.character_id {
            return;
        }
        if !lot.bidder_name.is_empty() || lot.bidder_id != 0 {
            // Someone has already bid on the item, and we do not want to remove it
            tracing::debug!("AuctionLot with ID {auction_id} has already been bid on.");
            return;
        }
        if lot.end_time <= Utc::now() {
            tracing::debug!("AuctionLot with ID {auction_id} has already expired.");
            return;
        }
        if self.is_settling(lot.id) {
            // An earlier cancel's refund mail is still queued for the next tick.
            return;
        }
        let created = lot.escrowed_item(server);
        if let Some(new_item) = created {
            lot.item = Some(new_item.clone());
            let recalculated_fee = listing_fee(lot.direct_money, lot.start_money, lot.duration);
            let completed = self.queue_settlement(
                server,
                PendingSettlement {
                    lot: lot.clone(),
                    remove_lot: true,
                    buyer_id: None,
                    retries: 0,
                    mails: vec![PendingAuctionMail {
                        mail: AuctionMail::Cancel {
                            item: new_item,
                            seller_id: lot.client_id,
                            buyout_price: lot.direct_money,
                            listing_fee: recalculated_fee,
                        },
                        sent: false,
                    }],
                },
            );
            if !completed {
                // The lot stays listed; the next tick retries the refund mail.
                return;
            }
        } else {
            tracing::warn!(lot_id = lot.id, "Discarding stale auction attachment");
            self.remove_auction_lot(server, lot.id);
        }
        player.send(SCAuctionCanceledPacket { lot });
    }

    /// `BidOnAuctionLot(player, auctioneerId, auctioneerId2, lot, bid)`.
    pub fn bid_on_auction_lot(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        lot_id: u64,
        mut bid: AuctionBid,
    ) {
        let _items = server.systems.economy.operation_scope();
        let _op = self.op();
        let Some(mut lot) = self.lot(lot_id) else {
            tracing::debug!("AuctionLot with ID {lot_id} not found in the list.");
            return;
        };
        if self.is_settling(lot_id) {
            tracing::debug!("AuctionLot with ID {lot_id} is awaiting its settlement mails.");
            return;
        }
        let (player_id, player_name, world_id) = {
            let c = player.data();
            (c.id, c.unit.name.clone(), c.unit.transform.world_id as u8)
        };
        let required = if lot.direct_money > 0 && bid.money >= lot.direct_money {
            lot.direct_money
        } else {
            bid.money
        };
        if player_id == lot.client_id
            || bid.money <= 0
            || bid.money < lot.start_money
            || lot.end_time <= Utc::now()
            || bid.money <= lot.bid_money
        {
            return;
        }
        // An expired escrow item cannot be sold. Refuse before any money moves: a buyout would
        // otherwise debit the buyer and refund the previous bidder, and the expired-lot
        // settlement can only refund that already-refunded old bidder again (the buyout money
        // would be lost and the refund duplicated). Same client code as the listing guard.
        let escrowed_item = lot.escrowed_item(server);
        if escrowed_item.is_none() && (lot.direct_money == 0 || bid.money < lot.direct_money) {
            self.remove_auction_lot_fail(server, &lot);
            return;
        }
        let expired = escrowed_item
            .is_some_and(|item| super::item_timers::expired_at(&item, Utc::now().timestamp()));
        if expired {
            let buyout = lot.direct_money > 0 && bid.money >= lot.direct_money;
            tracing::debug!(
                "Auction lot {lot_id}: refusing a {} for an item that expired in escrow",
                if buyout { "buyout" } else { "bid" }
            );
            let mut txn = ItemTxn::begin(server);
            inventory::send_error_message_to(
                &mut txn.out(),
                player,
                error_message::CAN_NOT_PUTUP_ITEM,
            );
            return;
        }

        // `#114`/`#172`: self-outbid / self-buyout charges only the additional delta above the
        // bidder's own escrowed bid instead of full price + refund mail.
        let self_outbid = lot.bidder_id == player_id && lot.bid_money > 0;
        let debit = if self_outbid {
            required.saturating_sub(lot.bid_money)
        } else {
            required
        };
        if debit > 0 {
            let mut txn = ItemTxn::begin(server);
            let task = if lot.direct_money > 0 && bid.money >= lot.direct_money {
                task_type::DEPOSIT_MONEY
            } else {
                task_type::AUCTION
            };
            if player.data().money < i64::from(debit) {
                return;
            }
            if !inventory::subtract_money(&mut txn.out(), player, slot_type::INVENTORY, debit, task)
            {
                return;
            }
        }

        if bid.money >= lot.direct_money && lot.direct_money != 0 {
            // Buy now
            if lot.bidder_id != 0 && !self_outbid {
                // send mail to person who bid if item was bought at full price.
                self.queue_refund(
                    server,
                    &lot,
                    AuctionMail::BidFail {
                        item_template_id: lot.item_template_id(),
                        seller_id: lot.client_id,
                        buyout_price: lot.direct_money,
                        listing_fee: 0,
                        previous_buyer_id: lot.bidder_id,
                        previous_bid: lot.bid_money,
                    },
                );
            }
            self.remove_auction_lot_sold(server, &lot, player_id, lot.direct_money);
            player.send(SCAuctionBidPacket {
                bid: AuctionBid {
                    lot_id: lot.id,
                    world_id,
                    bidder_id: player_id,
                    bidder_name: player_name,
                    money: lot.direct_money,
                },
                is_buyout: true,
                item_id: lot.item_template_id(),
            });
        } else if bid.money > lot.bid_money {
            // Bid
            if !lot.bidder_name.is_empty() && lot.bidder_id != 0 && !self_outbid {
                // Send mail to old bidder.
                let recalculated_fee = listing_fee(lot.direct_money, lot.start_money, lot.duration);
                self.queue_refund(
                    server,
                    &lot,
                    AuctionMail::BidFail {
                        item_template_id: lot.item_template_id(),
                        seller_id: lot.client_id,
                        buyout_price: lot.direct_money,
                        listing_fee: recalculated_fee,
                        previous_buyer_id: lot.bidder_id,
                        previous_bid: lot.bid_money,
                    },
                );
            }

            // Set info to new bidders info
            lot.bidder_name = player_name.clone();
            lot.bidder_id = player_id;
            lot.bid_world_id = world_id;
            lot.bid_money = bid.money;

            bid.bidder_name = player_name;
            bid.bidder_id = player_id;
            bid.world_id = world_id;

            player.send(SCAuctionBidPacket {
                bid,
                is_buyout: false,
                item_id: lot.item_template_id(),
            });
            lot.dirty = true;

            // Updating Data in the AuctionLots List
            self.update_auction_lot_in_list(&lot);

            // The seller sees the bid live; the lot stays listed. A system lot has none.
            if !lot.is_system_lot() {
                notify_seller(
                    server,
                    lot.client_id,
                    auction_message::BIDDEN,
                    lot.item_template_id(),
                    lot.bid_money,
                );
            }
        }
    }

    /// `UpdateAuctionLotInList(auctionLot)`.
    fn update_auction_lot_in_list(&self, lot: &AuctionLot) {
        let mut lots = self.lots();
        match lots.get_mut(&lot.id) {
            Some(existing) => {
                existing.bidder_name = lot.bidder_name.clone();
                existing.bidder_id = lot.bidder_id;
                existing.bid_world_id = lot.bid_world_id;
                existing.bid_money = lot.bid_money;
                existing.item = lot.item.clone();
                existing.dirty = lot.dirty;
            }
            None => tracing::warn!("AuctionLot with ID {} not found in the list.", lot.id),
        }
    }

    /// Sends one result page (`SplitArray(articles, 9)` + the out-of-bounds guard).
    fn send_page(
        server: &GameServer,
        player: &PlayerRef,
        articles: Vec<AuctionLot>,
        page: i32,
        tag: &str,
    ) {
        let now = Utc::now();
        if articles.is_empty() {
            player.send(SCAuctionSearchedPacket {
                page: 0,
                count: 0,
                lots: Vec::new(),
                error_msg: error_message::NO_ERROR_MESSAGE,
                server_time: now,
            });
            return;
        }
        let pages = articles.len().div_ceil(PAGE_SIZE);
        if page < 0 || page as usize >= pages {
            // Stops client DC when requesting an out-of-bounds page
            let name = player.data().unit.name.clone();
            tracing::warn!(
                "[{tag}] {name} requested an out-of-bounds page: {page}/{}",
                pages as i64 - 1
            );
            player.send(SCAuctionSearchedPacket {
                page,
                count: 0,
                lots: Vec::new(),
                error_msg: error_message::NO_ERROR_MESSAGE,
                server_time: now,
            });
            return;
        }
        let lots: Vec<AuctionLot> = articles
            .into_iter()
            .skip(page as usize * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|l| l.with_live_item(server))
            .collect();
        player.send(SCAuctionSearchedPacket {
            page,
            count: lots.len() as i32,
            lots,
            error_msg: error_message::NO_ERROR_MESSAGE,
            server_time: now,
        });
    }

    /// `GetBidAuctionLots(player, page)`.
    pub fn get_bid_auction_lots(&self, server: &GameServer, player: &PlayerRef, page: i32) {
        let player_id = player.data().id;
        let now = Utc::now();
        let searched: Vec<AuctionLot> = self
            .lots_read()
            .values()
            .filter(|l| l.bidder_id == player_id && l.item.is_some() && l.end_time > now)
            .cloned()
            .collect();
        let articles = sort_articles(server, searched, sort_kind::DEFAULT, sort_order::ASC);
        Self::send_page(server, player, articles, page, "AH-BIDS");
    }

    /// `GetCheapestAuctionLot(templateId, itemGrade)` (active lot with the lowest positive
    /// `DirectMoney` matching template and grade).
    pub fn get_cheapest_auction_lot(&self, template_id: u32, item_grade: u8) -> Option<AuctionLot> {
        let now = Utc::now();
        let lots = self.lots_read();
        let mut best: Option<&AuctionLot> = None;
        for l in lots.values().filter(|l| {
            l.end_time > now
                && l.direct_money > 0
                && l.item
                    .as_ref()
                    .is_some_and(|i| i.template_id == template_id && i.grade == item_grade)
        }) {
            if best.is_none_or(|b| l.direct_money < b.direct_money) {
                best = Some(l);
            }
        }
        best.cloned()
    }

    /// `CheapestAuctionLot(player, templateId, itemGrade)`.
    pub fn cheapest_auction_lot(&self, player: &PlayerRef, template_id: u32, item_grade: u8) {
        let money_amount = self
            .get_cheapest_auction_lot(template_id, item_grade)
            .map_or(0, |l| l.direct_money);
        player.send(SCAuctionLowestPricePacket {
            item_template_id: template_id,
            item_grade,
            money_amount,
        });
    }

    /// `UpdateAuctionHouse()` (`AuctionHouseTask`).
    pub fn update_auction_house(&self, server: &GameServer, now: DateTime<Utc>) {
        tracing::trace!("Updating Auction House!");
        // Fast path: avoid acquiring the global economy `operation_scope()` every 5 s when
        // there are no pending settlement retries and no expired lots.
        let has_pending = !self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        let has_expired = self.lots_read().values().any(|l| now > l.end_time);
        if !has_pending && !has_expired {
            return;
        }
        let _items = server.systems.economy.operation_scope();
        let _op = self.op();
        self.retry_pending_settlements(server);
        let expired: Vec<AuctionLot> = self
            .lots_read()
            .values()
            .filter(|l| now > l.end_time)
            .cloned()
            .collect();
        for lot in &expired {
            if self.is_settling(lot.id) {
                continue;
            }
            if lot.bidder_id != 0 {
                self.remove_auction_lot_sold(server, lot, lot.bidder_id, lot.bid_money);
            } else {
                self.remove_auction_lot_fail(server, lot);
            }
        }
    }

    /// `CreateAuctionLot(playerId, playerName, itemToList, startPrice, buyoutPrice, duration)`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_auction_lot(
        server: &GameServer,
        player_id: u32,
        player_name: &str,
        item_to_list: Item,
        start_price: i32,
        buyout_price: i32,
        duration: u8,
        now: DateTime<Utc>,
    ) -> Option<AuctionLot> {
        let time_left = match duration {
            auction_duration::HOURS_6 => 6,
            auction_duration::HOURS_12 => 12,
            auction_duration::HOURS_24 => 24,
            auction_duration::HOURS_48 => 48,
            _ => 6, // default to 6 hours
        };
        let id = match server.ids.auction.get_next_id() {
            Ok(id) => u64::from(id),
            Err(e) => {
                tracing::error!("{e}");
                return None;
            }
        };
        Some(AuctionLot {
            id,
            duration,
            item: Some(item_to_list),
            end_time: now + Duration::hours(time_left),
            world_id: 1,
            client_id: player_id,
            client_name: player_name.to_string(),
            start_money: start_price,
            direct_money: buyout_price,
            post_date: now,
            charge_percent: 1000,
            bid_world_id: 255,
            bidder_id: 0,
            bidder_name: String::new(),
            bid_money: 0,
            extra: 0,
            dirty: true,
        })
    }

    /// Creates a lot sold by the server itself (`client_id = 0`, empty name): the item is
    /// created once and kept in the auction escrow (loose, `SlotType.Auction`) so the normal
    /// bid / settlement paths can deliver it. The caller serialises economy operations and adds
    /// the returned lot; on `None` no item is left behind. The 1.2 client carries the GM command
    /// `auction_post_siege_items`, which posts the six `siege_zones.declare_item_id` camps.
    pub fn create_system_lot(
        server: &GameServer,
        item_template_id: u32,
        start_price: i32,
        buyout_price: i32,
        duration: u8,
        now: DateTime<Utc>,
    ) -> Option<AuctionLot> {
        let mut item = server.items.create(
            item_template_id,
            1,
            0,
            1,
            &server.game_data.items,
            &server.ids.item,
            now.timestamp(),
        )?;
        item.slot_type = slot_type::AUCTION;
        item.owner_id = 0;
        item.dirty = true;
        match Self::create_auction_lot(
            server,
            0,
            "",
            item.clone(),
            start_price,
            buyout_price,
            duration,
            now,
        ) {
            Some(lot) => {
                server.items.add_loose(item);
                Some(lot)
            }
            None => {
                server.items.release_id(item.id, &server.ids.item);
                None
            }
        }
    }

    /// GM `auction_cancel`: withdraws an unbid system lot and deletes its item. Player lots are
    /// untouched (their item belongs to a player) and a lot with a bid is refused, as with the
    /// seller cancel. The retail command's arguments are UNKNOWN: the lot id is assumed.
    pub fn cancel_system_lot(
        &self,
        server: &GameServer,
        lot_id: u64,
    ) -> std::result::Result<AuctionLot, &'static str> {
        let _items = server.systems.economy.operation_scope();
        let _op = self.op();
        let Some(lot) = self.lot(lot_id) else {
            return Err("no such auction lot");
        };
        if !lot.is_system_lot() {
            return Err("only system lots can be cancelled this way");
        }
        if lot.bidder_id != 0 || !lot.bidder_name.is_empty() {
            return Err("the lot has a bid");
        }
        if self.is_settling(lot.id) {
            return Err("the lot is awaiting its settlement mails");
        }
        self.delete_lot_item(server, &lot);
        self.remove_auction_lot(server, lot.id);
        Ok(lot)
    }

    /// `PostLotOnAuction(player, npcId, npcId2, itemId, startPrice, buyoutPrice, duration)`.
    pub fn post_lot_on_auction(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        item_id: u64,
        start_price: i32,
        buyout_price: i32,
        duration: u8,
    ) {
        let _items = server.systems.economy.operation_scope();
        let _op = self.op();
        let mut txn = ItemTxn::begin(server);
        // 3.5 `AuctionManager.PostLotOnAuction`: with the `AuctionPostBuff` feature enabled,
        // posting requires account-level authority or a buff-triggered posting authority.
        if server
            .game_data
            .features
            .check(crate::data::features::Feature::AuctionPostBuff)
        {
            let authority = server
                .systems
                .economy
                .account_attributes
                .has_account_attribute(
                    player.data().account_id,
                    super::account_attributes::KIND_AUCTION_POST_AUTHORITY,
                )
                || super::account_attributes::has_auction_post_buff_authority(server, player);
            if !authority {
                inventory::send_error_message_to(
                    &mut txn.out(),
                    player,
                    error_message::AUC_POST_NON_AUTHORITY,
                );
                return;
            }
        }
        // Only the player's own unbound inventory item can enter auction escrow.
        let Some(item) = server.items.item_by_id(item_id) else {
            return;
        };
        let (player_id, player_name) = {
            let c = player.data();
            (c.id, c.unit.name.clone())
        };
        if super::item_security::refuse_if_locked(player, &item) {
            return;
        }
        if start_price <= 0 {
            inventory::send_error_message_to(
                &mut txn.out(),
                player,
                error_message::AUCTION_INVALID_START_PRICE,
            );
            return;
        }
        let template_bop = server
            .game_data
            .items
            .template(item.template_id)
            .is_some_and(|t| {
                t.bind_type == crate::data::items::bind_type::BIND_ON_PICKUP
                    || t.bind_type == crate::data::items::bind_type::BIND_ON_PICKUP_PACK
            });
        if item.owner_id != u64::from(player_id)
            || item.slot_type != slot_type::INVENTORY
            || item.flags & crate::models::item::ITEM_FLAG_SOUL_BOUND != 0
            || template_bop
            || !<GameServer as crate::models::container::ItemRules>::can_destroy(server, &item)
            || buyout_price < 0
            || (buyout_price > 0 && buyout_price < start_price)
            || duration > auction_duration::HOURS_48
        {
            return;
        }
        // An already expired item must not enter escrow: no container timer visits the auction
        // container, so it could otherwise be sold and delivered after its lifetime ended.
        if super::item_timers::expired_at(&item, Utc::now().timestamp()) {
            inventory::send_error_message_to(
                &mut txn.out(),
                player,
                error_message::CAN_NOT_PUTUP_ITEM,
            );
            return;
        }
        // Timed / lifespan items cannot be listed on the auction house.
        if item.expiration_time > 0 || item.expiration_online_minutes_left > 0.0 {
            inventory::send_error_message_to(
                &mut txn.out(),
                player,
                error_message::AUC_LIFESPAN_ITEM,
            );
            return;
        }
        let Some(mut lot) = Self::create_auction_lot(
            server,
            player_id,
            &player_name,
            item,
            start_price,
            buyout_price,
            duration,
            Utc::now(),
        ) else {
            return;
        };

        let auction_fee = listing_fee(lot.direct_money, lot.start_money, duration);

        let Some(auction) = Inv::of(player).get(slot_type::AUCTION) else {
            server.ids.auction.release_id(lot.id as u32);
            return;
        };
        if player.data().money < i64::from(auction_fee)
            || !super::mail::add_or_move_existing_item(
                &mut txn,
                &auction,
                task_type::AUCTION,
                item_id,
                -1,
            )
        {
            server.ids.auction.release_id(lot.id as u32);
            inventory::send_error_message_to(
                &mut txn.out(),
                player,
                error_message::CAN_NOT_PUTUP_MONEY,
            );
            return;
        }
        inventory::change_money_at(
            &mut txn.out(),
            player,
            slot_type::INVENTORY,
            -auction_fee,
            task_type::DEPOSIT_MONEY,
        );
        lot.item = auction
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_item_by_id(item_id)
            .cloned();

        let packet = SCAuctionPostedPacket { lot: lot.clone() };
        self.add_auction_lot(lot);
        txn.env.fx.send(player.character_id, packet);
    }

    /// `SearchAuctionLots(player, search)`.
    pub fn search_auction_lots(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        search: &AuctionSearch,
    ) {
        fn sort_by<K: Ord>(lots: &mut [&AuctionLot], order: u8, key: impl Fn(&AuctionLot) -> K) {
            if order == sort_order::ASC {
                lots.sort_by_cached_key(|lot| key(lot));
            } else {
                lots.sort_by_cached_key(|lot| std::cmp::Reverse(key(lot)));
            }
        }

        let names = &server.game_data.systems.economy.auction;
        let keyword = search.keyword.to_lowercase();
        let has_keyword = !keyword.trim().is_empty();
        let words: Vec<_> = keyword
            .split(' ')
            .filter(|w| !w.trim().is_empty())
            .collect();
        let lots = self.lots_read();
        // `SearchDeclareSiege` is the same search packet with `filter = 1`: the declare tab
        // lists only the siege camps. The normal tab (`filter == 0`) is unchanged; no other
        // value is known from the 1.2 client, so it is treated as 0.
        if search.filter != 0 && search.filter != SEARCH_FILTER_DECLARE_SIEGE {
            tracing::debug!(
                "Auction search filter {} is unknown; treating it as 0",
                search.filter
            );
        }
        let now = Utc::now();
        let mut searched = Vec::new();
        for lot in lots.values() {
            if lot.end_time <= now {
                continue;
            }
            // C#: lot.Item.Template throws for lots without item / template.
            let Some(item) = &lot.item else { continue };
            let Some(template) = server.game_data.items.template(item.template_id) else {
                continue;
            };
            if search.filter == SEARCH_FILTER_DECLARE_SIEGE
                && template.auction_category_a != DECLARE_SIEGE_CATEGORY
            {
                continue;
            }
            // Check by ClientId
            if search.client_id != 0 && lot.client_id != search.client_id {
                continue;
            }
            // Check by category and other criteria
            if template.auction_category_a != i32::from(search.category_a) && search.category_a != 0
            {
                continue;
            }
            if template.auction_category_b != i32::from(search.category_b) && search.category_b != 0
            {
                continue;
            }
            if template.auction_category_c != i32::from(search.category_c) && search.category_c != 0
            {
                continue;
            }
            if item.grade != search.grade && search.grade != 0 {
                continue;
            }
            if template.level > i32::from(search.max_item_level) && search.max_item_level != 0 {
                continue;
            }
            if template.level < i32::from(search.min_item_level) && search.min_item_level != 0 {
                continue;
            }
            // Match the lower-cased words against a single locale, as MatchItemName does.
            if has_keyword
                && !names.item_name_cache.iter().any(|(_, localized)| {
                    localized.get(&i64::from(template.id)).is_some_and(|name| {
                        !name.trim().is_empty()
                            && if search.exact_match {
                                *name == keyword
                            } else {
                                words.iter().all(|word| name.contains(word))
                            }
                    })
                })
            {
                continue;
            }
            searched.push(lot);
        }
        let pages = searched.len().div_ceil(PAGE_SIZE);
        let page = if pages == 0 { 0 } else { search.page };
        let mut page_lots = Vec::new();
        if pages > 0 {
            if page < 0 || page as usize >= pages {
                tracing::debug!(page, pages, "Auction search page out of bounds");
            } else {
                let order = search.sort_order;
                match search.sort_kind {
                    sort_kind::BID_PRICE => sort_by(&mut searched, order, |lot| {
                        lot.start_money.max(lot.bid_money)
                    }),
                    sort_kind::DIRECT_PRICE => {
                        sort_by(&mut searched, order, |lot| lot.direct_money)
                    }
                    sort_kind::EXPIRE_DATE => sort_by(&mut searched, order, |lot| lot.end_time),
                    sort_kind::ITEM_LEVEL => sort_by(&mut searched, order, |lot| {
                        server
                            .game_data
                            .items
                            .template(lot.item_template_id())
                            .map_or(0, |t| t.level)
                    }),
                    _ => {}
                }
                page_lots = searched
                    .into_iter()
                    .skip(page as usize * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .cloned()
                    .collect();
            }
        }
        drop(lots);
        for lot in &mut page_lots {
            if let Some(live) = lot
                .item
                .as_ref()
                .and_then(|i| server.items.item_by_id(i.id))
            {
                lot.item = Some(live);
            }
        }
        player.send(SCAuctionSearchedPacket {
            page,
            count: page_lots.len() as i32,
            lots: page_lots,
            error_msg: error_message::NO_ERROR_MESSAGE,
            server_time: Utc::now(),
        });
    }

    /// `Load()`: the `auction_house` rows (the `AuctionHouseTask` is started separately by
    /// [`AuctionManager::start_timer`]). Errors are logged, as in C#; returns whether the load
    /// succeeded (the C# only schedules the task then).
    pub async fn load(&self, server: &GameServer) -> bool {
        self.lots().clear();
        self.deleted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.deletion_versions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        *self.pending_save.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        match self.try_load(server).await {
            Ok(()) => true,
            Err(e) => {
                tracing::error!("Failed to load auction data: {e}");
                false
            }
        }
    }

    async fn try_load(&self, server: &GameServer) -> Result<()> {
        let rows = sqlx::query(
            "SELECT CAST(id AS UNSIGNED) AS id, CAST(duration AS SIGNED) AS duration, \
             CAST(item_id AS UNSIGNED) AS item_id, post_date, end_time, \
             CAST(world_id AS SIGNED) AS world_id, CAST(client_id AS SIGNED) AS client_id, \
             client_name, CAST(start_money AS SIGNED) AS start_money, \
             CAST(direct_money AS SIGNED) AS direct_money, \
             CAST(bid_world_id AS SIGNED) AS bid_world_id, CAST(bidder_id AS SIGNED) AS bidder_id, \
             bidder_name, CAST(bid_money AS SIGNED) AS bid_money, CAST(extra AS SIGNED) AS extra \
             FROM auction_house",
        )
        .fetch_all(&server.db)
        .await?;
        let to_utc = |t: Option<NaiveDateTime>| t.unwrap_or_else(min_value).and_utc();
        for r in rows {
            let item_id: u64 = r.try_get("item_id")?;
            let lot = AuctionLot {
                id: r.try_get::<u64, _>("id")?,
                duration: int(&r, "duration")? as u8,
                item: server.items.item_by_id(item_id),
                post_date: to_utc(dt(&r, "post_date")),
                end_time: to_utc(dt(&r, "end_time")),
                world_id: int(&r, "world_id")? as u8,
                client_id: int(&r, "client_id")? as u32,
                client_name: r.try_get("client_name")?,
                start_money: int(&r, "start_money")? as i32,
                direct_money: int(&r, "direct_money")? as i32,
                charge_percent: 1000,
                bid_world_id: int(&r, "bid_world_id")? as u8,
                bidder_id: int(&r, "bidder_id")? as u32,
                bidder_name: r.try_get("bidder_name")?,
                bid_money: int(&r, "bid_money")? as i32,
                extra: int(&r, "extra")? as i32,
                dirty: false,
            };
            self.add_auction_lot(lot);
        }
        tracing::info!("Loaded {} auction lots", self.lots().len());
        Ok(())
    }

    /// Schedules `AuctionHouseTask` (first run after 5 s, then every 5 s).
    pub fn start_timer(server: &Arc<GameServer>) {
        let weak = Arc::downgrade(server);
        tokio::spawn(async move {
            let period = std::time::Duration::from_secs(5);
            let mut iv = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            loop {
                iv.tick().await;
                let Some(server) = weak.upgrade() else { break };
                let s = server.clone();
                // Item operations block (std mutexes): run them off the async workers.
                let _ = tokio::task::spawn_blocking(move || {
                    s.systems
                        .economy
                        .auction
                        .update_auction_house(&s, Utc::now());
                })
                .await;
            }
        });
    }

    /// `Save(connection, transaction)` -> `(updatedCount, deletedCount)`.
    pub async fn save(
        &self,
        server: &GameServer,
        tx: &mut Transaction<'_, MySql>,
    ) -> Result<(usize, usize)> {
        let batch = {
            let _op = self.op();
            self.prepare_save(server)
        };
        self.write_prepared(tx, batch).await
    }

    pub(crate) async fn write_prepared(
        &self,
        tx: &mut Transaction<'_, MySql>,
        batch: AuctionSaveBatch,
    ) -> Result<(usize, usize)> {
        *self.pending_save.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut deleted_count = 0;
        let deleted = &batch.deleted;
        if !deleted.is_empty() {
            let list = deleted
                .iter()
                .map(|(id, _)| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            deleted_count = sqlx::query(&format!("DELETE FROM auction_house WHERE `id` IN({list})"))
                .execute(&mut **tx)
                .await?
                .rows_affected() as usize;
        }

        let mut updated_count = 0;
        for lot in &batch.dirty {
            let Some(item) = &lot.item else { continue };
            let item_slot_type = item.slot_type;
            if !slot_type::ALL.contains(&item_slot_type) {
                tracing::warn!(
                    "Found SlotType.{item_slot_type} in itemslist, skipping ID:{} - Template:{}",
                    item.id,
                    item.template_id
                );
                continue;
            }

            let r = sqlx::query(
                "REPLACE INTO auction_house(`id`, `duration`, `item_id`, `post_date`, `stack_size`, `end_time`, \
                 `world_id`, `client_id`, `client_name`, `start_money`, `direct_money`, \
                 `bid_world_id`, `bidder_id`, `bidder_name`, `bid_money`, `extra`\
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(lot.id)
            .bind(lot.duration)
            .bind(item.id)
            .bind(lot.post_date.naive_utc())
            .bind(item.count)
            .bind(lot.end_time.naive_utc())
            .bind(lot.world_id)
            .bind(lot.client_id)
            .bind(crate::db::utf8mb4_column(&lot.client_name, 45).as_ref())
            .bind(lot.start_money)
            .bind(lot.direct_money)
            .bind(lot.bid_world_id)
            .bind(lot.bidder_id)
            .bind(crate::db::utf8mb4_column(&lot.bidder_name, 45).as_ref())
            .bind(lot.bid_money)
            .bind(lot.extra)
            .execute(&mut **tx)
            .await?;
            updated_count += r.rows_affected() as usize;
        }
        *self.pending_save.lock().unwrap_or_else(|e| e.into_inner()) = Some(batch);
        Ok((updated_count, deleted_count))
    }
}
