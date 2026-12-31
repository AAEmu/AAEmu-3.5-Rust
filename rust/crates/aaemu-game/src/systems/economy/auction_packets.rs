//! The auction packets: `CSAuctionPostPacket`, `CSAuctionSearchPacket`, `CSBidAuctionPacket`,
//! `CSCancelAuctionPacket`, `CSAuctionMyBidListPacket`, `CSAuctionLowestPricePacket`,
//! `SCAuctionPostedPacket`, `SCAuctionSearchedPacket`, `SCAuctionBidPacket`,
//! `SCAuctionCanceledPacket`, `SCAuctionLowestPricePacket`, `SCAuctionMessagePacket`.

use aaemu_commons::{Marshal, PacketStream};
use chrono::{DateTime, Utc};

use crate::data::features::Feature;
use crate::error::Result;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::{cs, sc};
use crate::packets::packet_def;
use crate::server::GameServer;
use crate::world::PlayerRef;

use super::auction::{AuctionBid, AuctionLot, AuctionSearch, ClientAuctionLot};
use super::error_message;
use super::inventory;
use super::item_handlers::{active, sync_client_packet};
use super::store::{near_service, Service};

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSAuctionPostPacket>(LEVEL_ENCRYPTED, cs::CSAuctionPostPacket);
    reg.register::<CSAuctionSearchPacket>(LEVEL_ENCRYPTED, cs::CSAuctionSearchPacket);
    reg.register::<CSBidAuctionPacket>(LEVEL_ENCRYPTED, cs::CSBidAuctionPacket);
    reg.register::<CSCancelAuctionPacket>(LEVEL_ENCRYPTED, cs::CSCancelAuctionPacket);
    reg.register::<CSAuctionMyBidListPacket>(LEVEL_ENCRYPTED, cs::CSAuctionMyBidListPacket);
    reg.register::<CSAuctionLowestPricePacket>(LEVEL_ENCRYPTED, cs::CSAuctionLowestPricePacket);
}

// ---------------------------------------------------------------------------------------------
// C->S
// ---------------------------------------------------------------------------------------------

/// The auction house is normally only reachable at an auctioneer: one of the packet's ids (or
/// the object the player is interacting with) must be an NPC with the auctioneer flag within
/// [`SERVICE_RANGE`](super::store::SERVICE_RANGE), or an auction doodad (the Fellowship
/// Plaza's "Auctioneer/Warehouse") must be in range ([`near_service`]). With `hudAuctionButton`
/// (feature bit 81) on, the 1.2 client's HUD button opens the auction window away from an
/// auctioneer (`right_button_set.alb` `CreateAuctionToggleBtn` / `ToggleAuctionWindow`; owner
/// recollection, 2026-11-11: the remote button was usable by everyone, not Patron-only; no 1.2
/// server evidence), so the request is accepted without one; with the bit off the guard stays.
/// The C# ignored both ids.
fn at_auctioneer(server: &GameServer, p: &PlayerRef, id: u32, id2: u32) -> bool {
    if server
        .systems
        .services
        .features(server)
        .check(Feature::HudAuctionButton)
    {
        return true;
    }
    let interaction = p.data().unit.current_interaction_object;
    let ok = [id, id2, interaction]
        .into_iter()
        .any(|obj| near_service(server, p, obj, Service::Auction));
    if !ok {
        tracing::warn!(
            "{}: rejected auction request: no auctioneer in range (ids {id}/{id2})",
            p.data().unit.name
        );
        inventory::send_error_message(p, error_message::AUC_AUCTIONEER_TOO_FAR_AWAY, 0, true);
    }
    ok
}

/// `CSAuctionPostPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSAuctionPostPacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub item_id: u64,
    pub start_price: i32,
    pub buyout_price: i32,
    pub duration: u8,
}

impl CSAuctionPostPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            item_id: s.read_u64()?,
            start_price: s.read_i32()?,
            buyout_price: s.read_i32()?,
            duration: s.read_u8()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionPost, auctioneerId: {}, auctioneerId2: {}, itemId: {}, startPrice: {}, buyoutPrice: {}, duration: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.item_id,
            self.start_price,
            self.buyout_price,
            self.duration
        );
        let Some(p) = active(conn) else { return };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server.systems.economy.auction.post_lot_on_auction(
            server,
            &p,
            self.item_id,
            self.start_price,
            self.buyout_price,
            self.duration,
        );
    }
}
sync_client_packet!(CSAuctionPostPacket);

/// `CSAuctionSearchPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSAuctionSearchPacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub search: AuctionSearch,
}

impl CSAuctionSearchPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            search: AuctionSearch::read(s)?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionSearch, auctioneerId: {}, auctioneerId: {}, Keyword: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.search.keyword
        );
        let Some(p) = active(conn) else { return };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server
            .systems
            .economy
            .auction
            .search_auction_lots(server, &p, &self.search);
    }
}
sync_client_packet!(CSAuctionSearchPacket);

/// `CSBidAuctionPacket` (`AuctionDisplay` + `AuctionBid`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSBidAuctionPacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub lot: ClientAuctionLot,
    pub bid: AuctionBid,
}

impl CSBidAuctionPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            lot: ClientAuctionLot::read(s)?,
            bid: AuctionBid::read(s)?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionBid, auctioneerId: {}, auctioneerId2: {}, BidderName: {}, LotId: {}:{}, Money: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.bid.bidder_name,
            self.lot.id,
            self.bid.lot_id,
            self.bid.money
        );
        let Some(p) = active(conn) else {
            tracing::warn!("Invalid arguments passed to BidOnAuctionLot.");
            return;
        };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server
            .systems
            .economy
            .auction
            .bid_on_auction_lot(server, &p, self.lot.id, self.bid);
    }
}
sync_client_packet!(CSBidAuctionPacket);

/// `CSCancelAuctionPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSCancelAuctionPacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub lot: ClientAuctionLot,
}

impl CSCancelAuctionPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            lot: ClientAuctionLot::read(s)?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionCancel, auctioneerId: {}, auctioneerId2: {}, ClientName: {}, LotId: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.lot.client_name,
            self.lot.id
        );
        let Some(p) = active(conn) else { return };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server
            .systems
            .economy
            .auction
            .cancel_auction_lot(server, &p, self.lot.id);
    }
}
sync_client_packet!(CSCancelAuctionPacket);

/// `CSAuctionMyBidListPacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSAuctionMyBidListPacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub page: i32,
}

impl CSAuctionMyBidListPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            page: s.read_i32()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionMyBidList, auctioneerId: {}, auctioneerId2: {}, Page: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.page
        );
        let Some(p) = active(conn) else { return };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server
            .systems
            .economy
            .auction
            .get_bid_auction_lots(server, &p, self.page);
    }
}
sync_client_packet!(CSAuctionMyBidListPacket);

/// `CSAuctionLowestPricePacket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSAuctionLowestPricePacket {
    pub auctioneer_id: u32,
    pub auctioneer_id2: u32,
    pub item_template_id: u32,
    pub item_grade: u8,
}

impl CSAuctionLowestPricePacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            auctioneer_id: s.read_bc()?,
            auctioneer_id2: s.read_bc()?,
            item_template_id: s.read_u32()?,
            item_grade: s.read_u8()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "AuctionLowestPrice, auctioneerId: {}, auctioneerId2: {}, TemplateId: {}, Grade: {}",
            self.auctioneer_id,
            self.auctioneer_id2,
            self.item_template_id,
            self.item_grade
        );
        let Some(p) = active(conn) else { return };
        if !at_auctioneer(server, &p, self.auctioneer_id, self.auctioneer_id2) {
            return;
        }
        server.systems.economy.auction.cheapest_auction_lot(
            &p,
            self.item_template_id,
            self.item_grade,
        );
    }
}
sync_client_packet!(CSAuctionLowestPricePacket);

// ---------------------------------------------------------------------------------------------
// S->C
// ---------------------------------------------------------------------------------------------

/// `SCAuctionPostedPacket(auctionLot)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCAuctionPostedPacket {
    pub lot: AuctionLot,
}
packet_def!(
    SCAuctionPostedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionPostedPacket
);
impl Marshal for SCAuctionPostedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.lot.write(s);
    }
}

/// `SCAuctionSearchedPacket(page, count, lots, errorMsg, serverTime)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCAuctionSearchedPacket {
    pub page: i32,
    pub count: i32,
    pub lots: Vec<AuctionLot>,
    pub error_msg: i16,
    pub server_time: DateTime<Utc>,
}
packet_def!(
    SCAuctionSearchedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionSearchedPacket
);
impl Marshal for SCAuctionSearchedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.page).write_i32(self.count);
        for lot in &self.lots {
            lot.write(s);
        }
        s.write_i16(self.error_msg)
            .write_date_time(self.server_time);
    }
}

/// `SCAuctionBidPacket(bid, isBuyout, itemId)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCAuctionBidPacket {
    pub bid: AuctionBid,
    pub is_buyout: bool,
    /// The item template id.
    pub item_id: u32,
}
packet_def!(
    SCAuctionBidPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionBidPacket
);
impl Marshal for SCAuctionBidPacket {
    fn write(&self, s: &mut PacketStream) {
        self.bid.write(s);
        s.write_bool(self.is_buyout).write_u32(self.item_id);
    }
}

/// `SCAuctionCanceledPacket(auctionLot)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCAuctionCanceledPacket {
    pub lot: AuctionLot,
}
packet_def!(
    SCAuctionCanceledPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionCanceledPacket
);
impl Marshal for SCAuctionCanceledPacket {
    fn write(&self, s: &mut PacketStream) {
        self.lot.write(s);
    }
}

/// `SCAuctionMessagePacket(msgType, itemType, moneyAmount)`.
///
/// The 1.2 client reader `FUN_397b56f0` reads `msgType` (u8, stream slot 0x44), `itemType`
/// (u32, slot 0x3c) and `moneyAmount` (i32, slot 0x4c); its handler `FUN_39182150` passes them
/// to `FUN_394cf660`, which raises ui event 0x1fc (`AUCTION_BIDDEN`) for `msgType` 0 and 0x1fd
/// (`AUCTION_BOUGHT_BY_SOMEONE`) for 1, with the item name and the money as arguments. The
/// client texts are 3047 `bidden_message` and 3048 `bought_by_someone_message`, both addressed
/// to the seller ("Your listed item was bid on / was sold").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCAuctionMessagePacket {
    pub msg_type: u8,
    pub item_type: u32,
    pub money_amount: i32,
}
packet_def!(
    SCAuctionMessagePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionMessagePacket
);
impl Marshal for SCAuctionMessagePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.msg_type)
            .write_u32(self.item_type)
            .write_i32(self.money_amount);
    }
}

/// `SCAuctionLowestPricePacket(itemTemplateId, itemGrade, moneyAmount)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCAuctionLowestPricePacket {
    pub item_template_id: u32,
    pub item_grade: u8,
    pub money_amount: i32,
}
packet_def!(
    SCAuctionLowestPricePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionLowestPricePacket
);
impl Marshal for SCAuctionLowestPricePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.item_template_id)
            .write_u8(self.item_grade)
            .write_i32(self.money_amount);
    }
}

/// One `SCAuctionSoldRecordSearchedPacket` row (`sub_3C488970`):
/// `u32 field1, u32 field2, u64 bidMoney, u64 minCopper, u64 maxCopper, u32 count,
/// u8 flags, u64 avgCopper`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuctionSoldRecord {
    pub field1: u32,
    pub field2: u32,
    pub bid_money: u64,
    pub min_copper: u64,
    pub max_copper: u64,
    pub count: u32,
    pub flags: u8,
    pub avg_copper: u64,
}

impl AuctionSoldRecord {
    fn write_row(&self, s: &mut PacketStream) {
        s.write_u32(self.field1)
            .write_u32(self.field2)
            .write_u64(self.bid_money)
            .write_u64(self.min_copper)
            .write_u64(self.max_copper)
            .write_u32(self.count)
            .write_u8(self.flags)
            .write_u64(self.avg_copper);
    }
}

/// `SCAuctionSoldRecordSearchedPacket(type, kind, records[14])` (`sub_3C40F8D0`,
/// `0x075`): `u32 type`, `u8 type2`, then 14 fixed rows from `sub_3C488970`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCAuctionSoldRecordSearchedPacket {
    pub type_: u32,
    pub kind: u8,
    pub records: [AuctionSoldRecord; 14],
}
packet_def!(
    SCAuctionSoldRecordSearchedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionSoldRecordSearchedPacket
);
impl Marshal for SCAuctionSoldRecordSearchedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_).write_u8(self.kind);
        for r in &self.records {
            r.write_row(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(p: &dyn Marshal) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    #[test]
    fn auction_sold_record_searched_matches_x2game() {
        let mut records = std::array::from_fn(|_| AuctionSoldRecord::default());
        records[0] = AuctionSoldRecord {
            field1: 1,
            field2: 2,
            bid_money: 3,
            min_copper: 4,
            max_copper: 5,
            count: 6,
            flags: 7,
            avg_copper: 8,
        };
        let p = SCAuctionSoldRecordSearchedPacket {
            type_: 0x1122_3344,
            kind: 9,
            records,
        };
        let mut want = PacketStream::new();
        want.write_u32(0x1122_3344)
            .write_u8(9)
            .write_u32(1)
            .write_u32(2)
            .write_u64(3)
            .write_u64(4)
            .write_u64(5)
            .write_u32(6)
            .write_u8(7)
            .write_u64(8);
        for _ in 0..13 {
            want.write_raw(&[0u8; 45]);
        }
        assert_eq!(body(&p), want.into_bytes());
        assert_eq!(body(&p).len(), 5 + 14 * 45);
    }
}
