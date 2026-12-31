//! S->C game packets used by the lobby / enter-world flow (`AAEmu.Game.Core.Packets.G2C`).
//! Field order and widths follow the 1.2 C# `Write` methods exactly; every one of them is a
//! level-1 packet.

use aaemu_commons::{Marshal, PacketStream};

use super::packet_def;
use crate::config::RestrictionFlags;
use crate::data::FeatureSet;
use crate::models::character::Character;
use crate::models::item::UnixTime;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;

/// `X2EnterWorldResponsePacket` (3.5 / C# 3.5): `reason i16`, `token u32`, `port u16`,
/// `worldTime i64`, `300 u32`, `pubKeySize i16 = 260`, `pubKeySize i16 = 260`,
/// `dwKeySize i32 = 1024`, `WriteKeyParams` (256 bytes RSA modulus/exponent), NAT address
/// `0x0100007F u32`, NAT port `37180 u16`, `authority i32 = 1`.
/// The 3.5 client packet level is 5 (level-5 framing is a separate pending step).
#[derive(Debug, Clone)]
pub struct X2EnterWorldResponsePacket {
    pub reason: i16,
    /// Stream token (`cs`): the game connection id.
    pub token: u32,
    /// Stream port (`cp`).
    pub port: u16,
    /// `wf`: `Helpers.UnixTimeNow()` at encode time.
    pub world_time: i64,
    /// Connection id used by `EncryptionManager.WriteKeyParams`.
    pub connection_id: u32,
}
packet_def!(
    X2EnterWorldResponsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::X2EnterWorldResponsePacket
);

impl Marshal for X2EnterWorldResponsePacket {
    fn write(&self, s: &mut PacketStream) {
        const PUB_KEY_SIZE: i16 = 260;
        const DW_KEY_SIZE: i32 = 1024;
        const NAT_ADDRESS: u32 = 0x0100_007F;
        const NAT_PORT: u16 = 37180;
        const AUTHORITY: i32 = 1;
        s.write_i16(self.reason)
            .write_u32(self.token) // Stream Token // cs
            .write_u16(self.port) // Stream Port // cp
            .write_i64(self.world_time) // wf
            .write_u32(300) // TZ
            .write_i16(PUB_KEY_SIZE) // H, Public Key Size
            .write_i16(PUB_KEY_SIZE) // H, Pub key len
            .write_i32(DW_KEY_SIZE);
        crate::net::crypto::EncryptionManager::instance().write_key_params(self.connection_id, s);
        s.write_u32(NAT_ADDRESS)
            .write_u16(NAT_PORT)
            .write_i32(AUTHORITY);
    }
}

/// `SCReconnectAuthPacket(uint token)`.
#[derive(Clone)]
pub struct SCReconnectAuthPacket {
    pub token: u32,
}
packet_def!(
    SCReconnectAuthPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCReconnectAuthPacket
);

impl std::fmt::Debug for SCReconnectAuthPacket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SCReconnectAuthPacket")
            .finish_non_exhaustive()
    }
}

impl Marshal for SCReconnectAuthPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.token);
    }
}

/// `SCGetSlotCountPacket(byte sc)`.
#[derive(Debug, Clone)]
pub struct SCGetSlotCountPacket {
    pub sc: u8,
}
packet_def!(
    SCGetSlotCountPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGetSlotCountPacket
);

impl Marshal for SCGetSlotCountPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.sc);
    }
}

/// `SCAccountInfoPacket(int payMethod, int payLocation, DateTime payStart, DateTime payEnd)`.
/// 3.5 layout: `payMethod i32, payLocation i32, payStart u64, payEnd u64, realPayTime i64,
/// buyPremiumCount i32`.
#[derive(Debug, Clone)]
pub struct SCAccountInfoPacket {
    pub pay_method: i32,
    pub pay_location: i32,
    pub pay_start: UnixTime,
    pub pay_end: UnixTime,
    pub buy_premium_count: i32,
}
packet_def!(
    SCAccountInfoPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountInfoPacket
);

impl Marshal for SCAccountInfoPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.pay_method)
            .write_i32(self.pay_location)
            .write_i64(self.pay_start)
            .write_i64(self.pay_end)
            .write_i64(0) // realPayTime
            .write_i32(self.buy_premium_count);
    }
}

/// `SCRaceCongestionPacket()`: nine `RACE_CONGESTION.LOW` bytes.
#[derive(Debug, Clone, Default)]
pub struct SCRaceCongestionPacket;
packet_def!(
    SCRaceCongestionPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRaceCongestionPacket
);

impl Marshal for SCRaceCongestionPacket {
    fn write(&self, s: &mut PacketStream) {
        for _ in 0..9 {
            s.write_u8(0);
        }
    }
}

/// `CharacterListPacket(bool last, Character[] characters)` (3.5 client class name; kept
/// `SCCharacterListPacket` as an alias for the rest of the not-yet-renamed code).
#[derive(Debug, Clone)]
pub struct CharacterListPacket {
    pub last: bool,
    pub characters: Vec<Character>,
}
pub type SCCharacterListPacket = CharacterListPacket;
packet_def!(
    CharacterListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterListPacket
);

impl Marshal for SCCharacterListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.last)
            .write_u8(self.characters.len() as u8);
        for c in &self.characters {
            c.write(s);
        }
    }
}

impl SCCharacterListPacket {
    /// The chunking done by `CSListCharacterPacket`: an empty list is sent as one `last = true`
    /// packet, otherwise in pairs with `last` set on the final chunk.
    pub fn chunked(characters: &[Character]) -> Vec<Self> {
        if characters.is_empty() {
            return vec![Self {
                last: true,
                characters: Vec::new(),
            }];
        }
        characters
            .chunks(2)
            .enumerate()
            .map(|(i, chunk)| Self {
                last: characters.len() - i * 2 <= 2,
                characters: chunk.to_vec(),
            })
            .collect()
    }
}

/// `SCInitialConfigPacket()`.
#[derive(Debug, Clone)]
pub struct SCInitialConfigPacket {
    /// `FeaturesManager.Fsets`.
    pub fsets: FeatureSet,
    /// `Account:Restrictions:<effective payment method>` (Rust only, WP-J). The seven flags are
    /// the ones the client reader `FUN_397b1fb0` names; all `true` by default.
    pub restrictions: RestrictionFlags,
    /// `Account:IdleKickTime` (raw `u16`, 0 = off; Rust only, WP-J). Unit UNKNOWN: the client
    /// reader `FUN_397b2a00` reads it as a `u16` and the client performs the kick itself.
    pub idle_kick_time: u16,
}
packet_def!(
    SCInitialConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInitialConfigPacket
);

impl SCInitialConfigPacket {
    pub const HOST: &'static str = "aaemu.local";
}

impl Marshal for SCInitialConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        // 3.5 (x2game-verified, `AAC3500_LoginSequence_Sync.md`): host, fset, count, initLp,
        // seven restriction bools, secondPasswordMaxFailCount u8, idleKickTime i32, enable bool,
        // pcbang u8, premium u8, maxch u8, honorPointDuringWarPercent u16, uccver u8,
        // memberType u8.
        s.write_str(Self::HOST); // host
        self.fsets.write(s); // fset
        s.write_i32(0) // count // candidatelist.lua
            .write_i32(0); // initLp
        s.write_bool(self.restrictions.can_place_house)
            .write_bool(self.restrictions.can_pay_tax)
            .write_bool(self.restrictions.can_use_auction)
            .write_bool(self.restrictions.can_trade)
            .write_bool(self.restrictions.can_send_mail)
            .write_bool(self.restrictions.can_use_bank)
            .write_bool(self.restrictions.can_use_copper);
        s.write_u8(0) // secondPasswordMaxFailCount
            .write_i32(i32::from(self.idle_kick_time)) // idleKickTime
            .write_bool(false) // enable
            .write_u8(0) // pcbang
            .write_u8(0) // premium
            .write_u8(0) // maxch
            .write_u16(400) // honorPointDuringWarPercent
            .write_u8(0) // uccver
            .write_u8(1); // memberType
    }
}

/// `SCTrionConfigPacket(bool activate, string platformUrl, string commerceUrl, string wikiUrl,
/// string csUrl)` — x2game 3.5 serializer `sub_3C48CEC0`: five fields, four strings.
#[derive(Debug, Clone)]
pub struct SCTrionConfigPacket {
    pub activate: bool,
    pub platform_url: String,
    pub commerce_url: String,
    pub wiki_url: String,
    pub cs_url: String,
}
packet_def!(
    SCTrionConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTrionConfigPacket
);

impl Marshal for SCTrionConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.activate)
            .write_str(&self.platform_url)
            .write_str(&self.commerce_url)
            .write_str(&self.wiki_url)
            .write_str(&self.cs_url);
    }
}

/// `SCChatSpamConfigPacket` (`sub_3C48DF50`, `0x2D6`): 3.5 layout `u8 version (2),
/// u16 reportDelay (60), [u8;17] reportDelay, [f32;17] chatGroupDelay,
/// u8 whisperChatGroup (1), sized bytes[1] applyConfig, sized bytes[19] detectConfig`.
/// x2game writes fixed lengths 1 and 19 (`+448`), regardless of stored contents.
#[derive(Debug, Clone, PartialEq)]
pub struct SCChatSpamConfigPacket {
    pub version: u8,
    pub report_delay_seconds: i16,
    pub report_delay: [u8; 17],
    pub chat_group_delay: [f32; 17],
    pub whisper_chat_group: u8,
    pub apply_config: [u8; 1],
    pub detect_config: [u8; 19],
}
packet_def!(
    SCChatSpamConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCChatSpamConfigPacket
);

impl Default for SCChatSpamConfigPacket {
    /// The C# 3.5 defaults (`SCChatSpamDelayPacket()`).
    fn default() -> Self {
        Self {
            version: 2,
            report_delay_seconds: 60,
            report_delay: [
                0x00, 0x00, 0x02, 0x02, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
                0x03, 0x00, 0x00,
            ],
            chat_group_delay: [
                0.0, 1.0, 3.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            whisper_chat_group: 1,
            apply_config: [0x00],
            detect_config: [
                0x00, 0x00, 0x70, 0x42, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x43, 0xCD, 0xCC,
                0x4C, 0x3F, 0x0A, 0xFF, 0x01,
            ],
        }
    }
}

impl Marshal for SCChatSpamConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.version)
            .write_i16(self.report_delay_seconds)
            .write_raw(&self.report_delay);
        for delay in self.chat_group_delay {
            s.write_f32(delay);
        }
        s.write_u8(self.whisper_chat_group)
            .write_bytes_sized(&self.apply_config)
            .write_bytes_sized(&self.detect_config);
    }
}

/// `SCAccountAttributeConfigPacket(bool[] used)`: 3.5 writes three entries (two in 1.2).
#[derive(Debug, Clone)]
pub struct SCAccountAttributeConfigPacket {
    pub used: [bool; 3],
}
packet_def!(
    SCAccountAttributeConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttributeConfigPacket
);

impl Marshal for SCAccountAttributeConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        for u in self.used {
            s.write_bool(u);
        }
    }
}

/// `SCLevelRestrictionConfigPacket(searchLevel, bidLevel, postLevel, trade, mail, limitLevels)`:
/// 3.5 writes 17 `limitLevels` (15 in 1.2).
#[derive(Debug, Clone)]
pub struct SCLevelRestrictionConfigPacket {
    pub search_level: u8,
    pub bid_level: u8,
    pub post_level: u8,
    pub trade: u8,
    pub mail: u8,
    pub limit_levels: [u8; 17],
}
packet_def!(
    SCLevelRestrictionConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLevelRestrictionConfigPacket
);

impl Marshal for SCLevelRestrictionConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.search_level)
            .write_u8(self.bid_level)
            .write_u8(self.post_level)
            .write_u8(self.trade)
            .write_u8(self.mail)
            .write_raw(&self.limit_levels);
    }
}

/// `SCRefreshInCharacterListPacket()`: nine zero bytes in 3.5.
#[derive(Debug, Clone, Default)]
pub struct SCRefreshInCharacterListPacket;
packet_def!(
    SCRefreshInCharacterListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRefreshInCharacterListPacket
);

impl Marshal for SCRefreshInCharacterListPacket {
    fn write(&self, s: &mut PacketStream) {
        for _ in 0..9 {
            s.write_u8(0);
        }
    }
}

/// `SCTaxItemConfigPacket(ulong convertRatioToAAPoint)`.
#[derive(Debug, Clone)]
pub struct SCTaxItemConfigPacket {
    pub convert_ratio_to_aa_point: u64,
}
packet_def!(
    SCTaxItemConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTaxItemConfigPacket
);

impl Marshal for SCTaxItemConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.convert_ratio_to_aa_point);
    }
}

/// `SCInGameShopConfigPacket(byte version, byte secondPriceType, byte askBuyLaborPowerPotion)`.
#[derive(Debug, Clone)]
pub struct SCInGameShopConfigPacket {
    pub ingame_shop_version: u8,
    pub second_price_type: u8,
    pub ask_buy_labor_power_potion: bool,
}
packet_def!(
    SCInGameShopConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInGameShopConfigPacket
);

impl Marshal for SCInGameShopConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.ingame_shop_version)
            .write_u8(self.second_price_type)
            .write_bool(self.ask_buy_labor_power_potion);
    }
}

/// `SCGameRuleConfigPacket(uint indunCount, uint conflictCount)`.
/// 3.5: `indunCount u32, [type u16, pvp bool, duel bool] x count,
/// conflictCount u32, [type u16, peaceMin i32] x count`. The C# zero-initialises all entries.
#[derive(Debug, Clone, Default)]
pub struct SCGameRuleConfigPacket {
    pub indun_count: u32,
    pub conflict_count: u32,
}
packet_def!(
    SCGameRuleConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGameRuleConfigPacket
);

impl Marshal for SCGameRuleConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.indun_count);
        for _ in 0..self.indun_count {
            s.write_u16(0).write_bool(false).write_bool(false);
        }
        s.write_u32(self.conflict_count);
        for _ in 0..self.conflict_count {
            s.write_u16(0).write_i32(0);
        }
    }
}

/// `SCTaxItemConfig2Packet(uint count)`: 3.5 layout `count i32, [type u16,
/// declareDominion bool] x count` (zero-initialised in C#).
#[derive(Debug, Clone, Default)]
pub struct SCTaxItemConfig2Packet {
    pub count: u32,
}
packet_def!(
    SCTaxItemConfig2Packet,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTaxItemConfig2Packet
);

impl Marshal for SCTaxItemConfig2Packet {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.count);
        for _ in 0..self.count {
            s.write_u16(0).write_bool(false);
        }
    }
}

/// `SCAccountAttributeListPacket(IReadOnlyList<AccountAttribute>)`.
#[derive(Debug, Clone)]
pub struct AccountAttribute {
    pub kind_id: u32,
    pub kind_value: u32,
    pub granted_at: UnixTime,
    pub expires_at: UnixTime,
}
#[derive(Debug, Clone)]
pub struct SCAccountAttributeListPacket {
    pub attributes: Vec<AccountAttribute>,
}
packet_def!(
    SCAccountAttributeListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttributeListPacket
);

impl Marshal for SCAccountAttributeListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.attributes.len() as u32);
        for a in &self.attributes {
            s.write_u32(a.kind_id)
                .write_u32(a.kind_value)
                .write_u8(0xFF)
                .write_u32(0)
                .write_i64(a.granted_at)
                .write_i64(a.expires_at);
        }
    }
}

/// `SCUpdatePremiumPointPacket(int point, byte oldPg, byte pg)`.
#[derive(Debug, Clone)]
pub struct SCUpdatePremiumPointPacket {
    pub point: i32,
    pub old_pg: u8,
    pub pg: u8,
}
packet_def!(
    SCUpdatePremiumPointPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUpdatePremiumPointPacket
);

impl Marshal for SCUpdatePremiumPointPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.point)
            .write_u8(self.old_pg)
            .write_u8(self.pg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::{encode, ServerPacket, LEVEL_ENCRYPTED};

    fn body(p: &dyn ServerPacket) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write_body(&mut s);
        s.into_bytes()
    }

    pub(crate) fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    #[test]
    fn enter_world_response_has_35_rsa_layout() {
        let conn = 0xABCD_3502u32;
        crate::net::crypto::EncryptionManager::instance().remove_connection_keys(conn);
        let p = X2EnterWorldResponsePacket {
            reason: 0,
            token: 0x11223344,
            port: 1250,
            world_time: 0x0102030405060708,
            connection_id: conn,
        };
        let bytes = body(&p);
        assert_eq!(
            &bytes[..24],
            &hex("00 00  44 33 22 11  E2 04  08 07 06 05 04 03 02 01  2C 01 00 00  04 01  04 01")
        );
        assert_eq!(&bytes[24..28], &hex("00 04 00 00"));
        assert_eq!(bytes.len(), 28 + 256 + 4 + 2 + 4);
        assert_eq!(&bytes[28 + 128..28 + 253], &[0u8; 125]);
        assert_eq!(&bytes[28 + 253..28 + 256], &hex("01 00 01"));
        assert_eq!(&bytes[284..], &hex("7F 00 00 01  3C 91  01 00 00 00"));
        crate::net::crypto::EncryptionManager::instance().remove_connection_keys(conn);
    }

    #[test]
    fn lobby_packet_frames_are_byte_exact() {
        assert_eq!(
            encode(&SCGetSlotCountPacket { sc: 0 }),
            hex("DD 05 66 02 00")
        );
        assert_eq!(
            encode(&SCGetSlotCountPacket { sc: 2 }),
            hex("DD 05 66 02 02")
        );
        assert_eq!(
            encode(&SCAccountInfoPacket {
                pay_method: 1,
                pay_location: 1,
                pay_start: 0,
                pay_end: 1_893_456_000,
                buy_premium_count: 0,
            }),
            hex("DD 05 F9 01  01 00 00 00  01 00 00 00  00 00 00 00 00 00 00 00  80 D8 DB 70 00 00 00 00  00 00 00 00 00 00 00 00  00 00 00 00")
        );
        assert_eq!(
            encode(&SCRaceCongestionPacket),
            hex("DD 05 5C 00  00 00 00 00 00 00 00 00 00")
        );
        assert_eq!(
            encode(&SCAccountAttributeConfigPacket {
                used: [false, false, false]
            }),
            hex("DD 05 70 00 00 00 00")
        );
        assert_eq!(
            encode(&SCLevelRestrictionConfigPacket {
                search_level: 10,
                bid_level: 10,
                post_level: 10,
                trade: 10,
                mail: 10,
                limit_levels: [0, 15, 15, 15, 0, 0, 15, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0],
            }),
            hex("DD 05 63 02  0A 0A 0A 0A 0A  00 0F 0F 0F 00 00 0F 00 00 00 00 00 00 00 0F 00 00")
        );
        assert_eq!(
            encode(&SCUpdatePremiumPointPacket {
                point: 1,
                old_pg: 1,
                pg: 1
            }),
            hex("DD 05 78 02  01 00 00 00 01 01")
        );
        assert_eq!(
            encode(&SCReconnectAuthPacket { token: 7 }),
            hex("DD 05 3A 01 07 00 00 00")
        );
        assert_eq!(
            encode(&SCCharacterListPacket::chunked(&[])[0]),
            hex("DD 05 76 00 01 00")
        );
        assert_eq!(
            encode(&SCRefreshInCharacterListPacket),
            hex("DD 05 03 00 00 00 00 00 00 00 00 00 00")
        );
        assert_eq!(
            encode(&SCTaxItemConfigPacket {
                convert_ratio_to_aa_point: 0
            }),
            hex("DD 05 B8 00 00 00 00 00 00 00 00 00")
        );
        assert_eq!(
            encode(&SCInGameShopConfigPacket {
                ingame_shop_version: 1,
                second_price_type: 2,
                ask_buy_labor_power_potion: true,
            }),
            hex("DD 05 4F 01 01 02 01")
        );
        assert_eq!(
            encode(&SCGameRuleConfigPacket {
                indun_count: 1,
                conflict_count: 1
            }),
            hex("DD 05 79 02  01 00 00 00  00 00 00 00  01 00 00 00  00 00 00 00 00 00")
        );
        assert_eq!(
            encode(&SCTaxItemConfig2Packet { count: 1 }),
            hex("DD 05 29 02  01 00 00 00  00 00 00")
        );
    }

    #[test]
    fn chat_spam_config_layout() {
        let p = SCChatSpamConfigPacket::default();
        let mut want = hex("DD 05 D6 02  02  3C 00");
        want.extend_from_slice(&[
            0x00, 0x00, 0x02, 0x02, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
            0x03, 0x00, 0x00,
        ]);
        for d in p.chat_group_delay {
            want.extend_from_slice(&d.to_le_bytes());
        }
        want.extend_from_slice(&hex(
            "01  01 00 00  13 00  00 00 70 42 05 00 00 00 00 00 34 43 CD CC 4C 3F 0A FF 01",
        ));
        assert_eq!(encode(&p), want);
    }

    #[test]
    fn trion_config_layout() {
        let p = SCTrionConfigPacket {
            activate: true,
            platform_url: "p".into(),
            commerce_url: "c".into(),
            wiki_url: "w".into(),
            cs_url: "s".into(),
        };
        assert_eq!(
            encode(&p),
            hex("DD 05 8A 00  01  01 00 70  01 00 63  01 00 77  01 00 73")
        );
    }

    #[test]
    fn initial_config_layout() {
        let f = FeatureSet::initialized(55, 50);
        let b = encode(&SCInitialConfigPacket {
            fsets: f.clone(),
            restrictions: RestrictionFlags::default(),
            idle_kick_time: 0,
        });
        let mut want = hex("DD 05 3D 00");
        want.extend_from_slice(&hex("0B 00"));
        want.extend_from_slice(b"aaemu.local");
        want.extend_from_slice(&hex("1A 00")); // 26-byte fset (3.5)
        want.extend_from_slice(f.bytes());
        want.extend_from_slice(&hex(
            "00 00 00 00  00 00 00 00  01 01 01 01 01 01 01  00  00 00 00 00  00  00  00  00  90 01  00  01",
        ));
        assert_eq!(b, want);
    }

    /// 3.5 layout: seven restriction booleans, `secondPasswordMaxFailCount` u8,
    /// `idleKickTime` i32, enable/pcbang/premium/maxch, honorPointDuringWarPercent u16,
    /// uccver, memberType.
    #[test]
    fn initial_config_carries_configured_restrictions_and_idle_kick_time() {
        let restrictions = RestrictionFlags {
            can_place_house: false,
            can_pay_tax: true,
            can_use_auction: false,
            can_trade: true,
            can_send_mail: false,
            can_use_bank: true,
            can_use_copper: false,
        };
        let b = encode(&SCInitialConfigPacket {
            fsets: FeatureSet::initialized(0, 0),
            restrictions,
            idle_kick_time: 0x1234,
        });
        assert_eq!(
            &b[b.len() - 20..],
            &[
                0, 1, 0, 1, 0, 1, 0, // restrictions
                0, // secondPasswordMaxFailCount
                0x34, 0x12, 0, 0, // idleKickTime i32
                0, 0, 0, 0, // enable, pcbang, premium, maxch
                0x90, 0x01, // honorPointDuringWarPercent = 400
                0, 1, // uccver, memberType
            ]
        );
    }

    #[test]
    fn character_list_chunking() {
        let chars: Vec<Character> = (1..=5)
            .map(|id| Character::new(id, 1, Default::default()))
            .collect();
        let shape = |v: Vec<SCCharacterListPacket>| -> Vec<(bool, usize)> {
            v.iter().map(|c| (c.last, c.characters.len())).collect()
        };
        assert_eq!(
            shape(SCCharacterListPacket::chunked(&chars)),
            vec![(false, 2), (false, 2), (true, 1)]
        );
        assert_eq!(
            shape(SCCharacterListPacket::chunked(&chars[..4])),
            vec![(false, 2), (true, 2)]
        );
        assert_eq!(
            shape(SCCharacterListPacket::chunked(&chars[..2])),
            vec![(true, 2)]
        );
    }
}

#[cfg(test)]
#[path = "sc_character_list_packet_tests.rs"]
mod sc_character_list_packet_tests;
