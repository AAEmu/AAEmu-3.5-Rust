//! C->G lobby packets (`AAEmu.Game.Core.Packets.C2G`) and their behaviour
//! (`EnterWorldManager.Login`, the key-exchange lobby burst, `CSLeaveWorldPacket`).
//! `CSListCharacterPacket` (`0xFFF`) is kept for parity but never registered: C# 3.5
//! `GameNetwork.RegisterPacket` drops the `0xFFF` placeholder, so the client never sends it;
//! the character list is sent by `CSAesXorKey` / `CSAesXorKey_05` (`after_key_exchange`).

use std::time::{Duration, Instant};

use aaemu_commons::helpers::unix_time_now;
use aaemu_commons::PacketStream;
use futures::future::BoxFuture;

use crate::error::{GameError, Result};
use crate::login::packets::GLPlayerReconnectPacket;
use crate::managers::LoginDecision;
use crate::models::character::Character;
use crate::net::connection::{GameConnection, GameState};
use crate::net::registry::ClientPacket;
use crate::packets::g2c::*;
use crate::packets::proxy::ChangeStatePacket;
use crate::packets::world::SCAccountAttendancePacket;
use crate::server::GameServer;

/// `X2EnterWorldPacket` (level 1, 0x000).
/// 3.5 layout (C# 3.5, x2game-verified): `u32 pFrom, u32 pTo, u64 accountId, u32 cookie,
/// i32 zoneId, i16 tb, u32 revision, u32 index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X2EnterWorldPacket {
    pub p_from: u32,
    pub p_to: u32,
    /// Database accounts are `u32`; the 3.5 wire field is `u64`.
    pub account_id: u32,
    pub cookie: u32,
    pub zone_id: i32,
    pub tb: i16,
    pub revision: u32,
    pub index: u32,
}

impl ClientPacket for X2EnterWorldPacket {
    const NAME: &'static str = "X2EnterWorldPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let p_from = s.read_u32()?;
        let p_to = s.read_u32()?;
        let account_id = u32::try_from(s.read_u64()?)
            .map_err(|_| GameError::Protocol("X2EnterWorld accountId does not fit u32".into()))?;
        Ok(Self {
            p_from,
            p_to,
            account_id,
            cookie: s.read_u32()?,
            zone_id: s.read_i32()?,
            tb: s.read_i16()?,
            revision: s.read_u32()?,
            index: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { enter_world_login(server, conn, self.account_id, self.cookie).await })
    }
}

/// `EnterWorldManager.Login(connection, accountId, token)`.
pub async fn enter_world_login(
    server: &GameServer,
    conn: &mut GameConnection,
    account_id: u32,
    token: u32,
) -> Result<()> {
    // Deviation from the C#: a connection enters the world once. A second `X2EnterWorld` would
    // rewrite the account id and leave the first account registered for ever.
    if conn.account_id() != 0 {
        tracing::warn!(
            "session {}: X2EnterWorld on a connection that already entered (account {}), IP: {}",
            conn.id,
            conn.account_id(),
            conn.ip
        );
        conn.shutdown();
        return Ok(());
    }
    if server.is_shutting_down() {
        crate::world::session::refuse_during_shutdown(conn);
        return Ok(());
    }
    // Deviation from the C#: an IP that failed the cookie check too often is refused unchecked
    // (see `Network.EnterWorldFailureLimit`), so (account id, cookie) pairs cannot be guessed.
    let net = &server.config.network;
    let throttle = &server.enter_world_throttle;
    if throttle.is_blocked(conn.ip.ip(), net.enter_world_failure_limit, Instant::now()) {
        tracing::debug!(
            "session {}: X2EnterWorld from blocked IP {}, closing",
            conn.id,
            conn.ip
        );
        conn.shutdown();
        return Ok(());
    }
    let refused = match server.enter_world.login(account_id, token) {
        LoginDecision::Accepted => None,
        LoginDecision::AccountMismatch { expected } => {
            // TODO (C#): Token did not match the expected account (phishing attempt?)
            Some(format!(
                "Token does not match expected account, AccountId: {account_id}, Expected AccountId: {expected}, IP: {}",
                conn.ip
            ))
        }
        LoginDecision::InvalidToken => {
            // TODO (C#): Invalid token (hacking attempt?)
            Some(format!(
                "Invalid token during login attempt, AccountId: {account_id}, IP: {}",
                conn.ip
            ))
        }
    };
    if let Some(message) = refused {
        tracing::debug!("{message}");
        if throttle.record_failure(
            conn.ip.ip(),
            net.enter_world_failure_limit,
            Duration::from_secs(net.enter_world_failure_window_seconds.into()),
            Duration::from_secs(net.enter_world_block_seconds.into()),
            Instant::now(),
        ) {
            tracing::debug!(
                "Too many failed X2EnterWorld attempts from {}, blocked for {} s",
                conn.ip.ip(),
                net.enter_world_block_seconds
            );
        }
        conn.shutdown();
        return Ok(());
    }

    crate::net::admission::world_cookie_accepted();
    conn.set_account_id(account_id);
    conn.state = GameState::Lobby;

    // Keep the cookie's occupancy slot until the account registration finishes.
    let registration = server.enter_world.registration(token);
    let added = account_manager_add(server, conn).await;
    drop(registration);
    if !added {
        let owner = server.accounts.connection_of(account_id).unwrap_or(0);
        tracing::warn!(
            "Enter world refused: account {account_id} is already connected on session {owner} (session {}); the existing session keeps the account",
            conn.id
        );
        conn.shutdown();
        return Ok(());
    }
    // The stream join ticket is random, not the connection id (see `StreamManager`).
    let Some(stream_ticket) = server.streams.add_token(account_id, conn.id) else {
        // StreamManager.AddToken: Dictionary.Add throws for a connection that already entered.
        return Err(GameError::Protocol(format!(
            "stream token for connection {} already registered",
            conn.id
        )));
    };

    // 3.5 handshake: RSA key params (256 bytes) are generated per connection.
    conn.send(&X2EnterWorldResponsePacket {
        reason: 0,
        token: stream_ticket,
        port: server.config.stream_network.port,
        world_time: unix_time_now(),
        connection_id: conn.id,
    });
    conn.send(&ChangeStatePacket { state: 0 });
    Ok(())
}

/// `AccountManager.Add(connection)` (timed rewards included: `systems::services::accounts`).
/// `false` = the account is already registered on another connection.
async fn account_manager_add(server: &GameServer, conn: &mut GameConnection) -> bool {
    crate::systems::services::accounts::add(server, conn).await
}

/// Sends `SCAccountInfoPacket` built from `Connection.Payment`.
fn send_account_info(conn: &mut GameConnection) {
    let p = conn.payment.clone();
    conn.send(&SCAccountInfoPacket {
        pay_method: p.method as i32,
        pay_location: p.location,
        pay_start: p.start_time,
        pay_end: p.end_time,
        buy_premium_count: 0,
    });
}

/// The character-list part of the C# 3.5 key-exchange burst (`CSAesXorKeyPacket` /
/// `CSAesXorKey_05_Packet`): `SCRaceCongestion` after the chunks of `SCCharacterListPacket`
/// (two characters per packet, at most `last = true` on the final one).
pub fn send_character_list(conn: &mut GameConnection, characters: &[Character]) {
    for packet in SCCharacterListPacket::chunked(characters) {
        conn.send(&packet);
    }
    conn.send(&SCRaceCongestionPacket);
}

/// C# 3.5 `CSListCharacterPacket`: opcode `0xFFF` (placeholder), never registered/dispatched
/// (`GameNetwork.RegisterPacket` returns immediately for `0xFFF`). The real character list
/// arrives from the key-exchange handler instead; `handle` mirrors the C# `Read` side effect
/// (`ChangeStatePacket(0)`) and is kept for reference/tests only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSListCharacterPacket {
    pub size: i32,
    pub data: Vec<u8>,
}

impl ClientPacket for CSListCharacterPacket {
    const NAME: &'static str = "CSListCharacterPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            size: s.read_i32()?,         // TODO (C#) max size 4096
            data: s.read_bytes_sized()?, // TODO (C#) or string?
        })
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let _ = (self.size, self.data);
            conn.send(&ChangeStatePacket { state: 0 });
            Ok(())
        })
    }
}

/// `LeaveWorldTargetType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveWorldTargetType {
    QuitGame,
    CharacterSelect,
    ServerSelect,
    Unknown(u8),
}

impl From<u8> for LeaveWorldTargetType {
    fn from(v: u8) -> Self {
        match v {
            0 => Self::QuitGame,
            1 => Self::CharacterSelect,
            2 => Self::ServerSelect,
            o => Self::Unknown(o),
        }
    }
}

/// `CSLeaveWorldPacket` (level 1, 0x001) -> `EnterWorldManager.Leave`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSLeaveWorldPacket {
    pub target: LeaveWorldTargetType,
}

impl ClientPacket for CSLeaveWorldPacket {
    const NAME: &'static str = "CSLeaveWorldPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            target: s.read_u8()?.into(),
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match self.target {
                LeaveWorldTargetType::QuitGame => {
                    crate::world::session::leave(server, conn, 0);
                }
                LeaveWorldTargetType::CharacterSelect => {
                    crate::world::session::leave(server, conn, 1);
                }
                LeaveWorldTargetType::ServerSelect => {
                    if conn.state == GameState::Lobby {
                        let token = server.new_reconnect_token();
                        conn.set_reconnect_token(token);
                        server.login.send(&GLPlayerReconnectPacket {
                            gs_id: server.config.id,
                            account_id: conn.account_id(),
                            token,
                        });
                    }
                }
                LeaveWorldTargetType::Unknown(v) => tracing::warn!("[Leave] Unknown type: {v}"),
            }
            Ok(())
        })
    }
}

/// After `CSAesXorKeyPacket` / `CSAesXorKey_05_Packet`: the exact C# 3.5 order:
/// `LoadAccountState` (slots/premium/attributes), `SCGetSlotCount`, `SCAccountInfo`,
/// `SCAccountAttendance`, `Connection.LoadAccount` (characters), `CharacterListPacket`s,
/// `SCRaceCongestion`, `SendAuctionPostingAccess` (`SCAccountAttributeList`).
async fn after_key_exchange(server: &GameServer, conn: &mut GameConnection) -> Result<()> {
    let account_id = conn.account_id();
    let extra_slots = crate::db::extra_character_slots(&server.db, account_id).await;
    // LoadAccountState + AccountInfo: refresh payment first, then send slot count/account info.
    let state = crate::systems::services::accounts::refresh_state(server, account_id).await;
    conn.payment = state.payment.clone();
    conn.send(&SCGetSlotCountPacket { sc: extra_slots });
    send_account_info(conn);
    let now = chrono::Utc::now();
    let days = crate::db::load_account_attendance(
        &server.db,
        account_id,
        chrono::Datelike::year(&now),
        chrono::Datelike::month(&now),
    )
    .await;
    conn.send(&SCAccountAttendancePacket { days });

    // Connection.LoadAccount(): characters (+ deletion notices); no account-info resend.
    conn.characters.clear();
    let (characters, packets) =
        crate::db_character::load_account_characters(server, account_id).await?;
    for p in &packets {
        conn.send(p.as_ref());
    }

    // Characters load into `Connection.Characters`; `Connection.Houses` is loaded too, but the
    // C# 3.5 `SCLoginCharInfoHousePacket` is never sent anywhere (`CSListCharacterPacket` is a
    // dropped 0xFFF placeholder), so no house packets are emitted here.
    for packet in SCCharacterListPacket::chunked(&characters) {
        conn.send(&packet);
    }
    conn.send(&SCRaceCongestionPacket);
    let attributes =
        crate::db::load_login_account_attributes(&server.db, account_id, unix_time_now()).await;
    conn.send(&SCAccountAttributeListPacket { attributes });
    conn.characters = characters;
    Ok(())
}

/// `CSAesXorKeyPacket` (level 1, 0x094): `i32 len`, `i16 len2`, 128-byte encrypted AES key,
/// 128-byte encrypted XOR seed.
#[derive(Debug, Clone)]
pub struct CSAesXorKeyPacket {
    pub len: i32,
    pub len2: i16,
    pub enc_aes: Vec<u8>,
    pub enc_xor: Vec<u8>,
}

impl ClientPacket for CSAesXorKeyPacket {
    const NAME: &'static str = "CSAesXorKeyPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let len = s.read_i32()?;
        let len2 = s.read_i16()?;
        Ok(Self {
            len,
            len2,
            enc_aes: s.read_bytes(128)?,
            enc_xor: s.read_bytes(128)?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let ok = crate::net::crypto::EncryptionManager::instance().store_client_keys(
                conn.id,
                &self.enc_aes,
                &self.enc_xor,
            );
            if !ok {
                tracing::warn!(
                    "CSAesXorKeyPacket: failed to store client keys (session {})",
                    conn.id
                );
            }
            after_key_exchange(server, conn).await
        })
    }
}

/// `CSAesXorKey_05_Packet` (level 5, 0x094): same fields but key lengths are `len / 2` and
/// `len2 / 2`; keys are stored only when both lengths are non-zero.
#[derive(Debug, Clone)]
pub struct CSAesXorKey05Packet {
    pub len: i32,
    pub len2: i16,
    pub enc_aes: Vec<u8>,
    pub enc_xor: Vec<u8>,
}

impl ClientPacket for CSAesXorKey05Packet {
    const NAME: &'static str = "CSAesXorKey_05_Packet";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let len = s.read_i32()?;
        let len2 = s.read_i16()?;
        let (enc_aes, enc_xor) = if len != 0 && len2 != 0 {
            let aes_len = (len / 2).max(0) as usize;
            let xor_len = (len2 / 2).max(0) as usize;
            (s.read_bytes(aes_len)?, s.read_bytes(xor_len)?)
        } else {
            (Vec::new(), Vec::new())
        };
        Ok(Self {
            len,
            len2,
            enc_aes,
            enc_xor,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if self.len != 0 && self.len2 != 0 {
                let ok = crate::net::crypto::EncryptionManager::instance().store_client_keys(
                    conn.id,
                    &self.enc_aes,
                    &self.enc_xor,
                );
                if !ok {
                    tracing::warn!(
                        "CSAesXorKey_05_Packet: failed to store client keys (session {})",
                        conn.id
                    );
                }
            }
            after_key_exchange(server, conn).await
        })
    }
}

/// `CSResturnAddrsPacket` (level 1) / `CSResturnAddrs_05_Packet` (level 5), opcode 0x010:
/// `u32 codeBase, u32 codeSize, u32 fn`; C# only logs them.
macro_rules! cs_resturn_addrs {
    ($ty:ident, $name:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $ty {
            pub code_base: u32,
            pub code_size: u32,
            pub func: u32,
        }
        impl ClientPacket for $ty {
            const NAME: &'static str = $name;
            fn read(s: &mut PacketStream) -> Result<Self> {
                Ok(Self {
                    code_base: s.read_u32()?,
                    code_size: s.read_u32()?,
                    func: s.read_u32()?,
                })
            }
            fn handle<'a>(
                self,
                _server: &'a GameServer,
                _conn: &'a mut GameConnection,
            ) -> BoxFuture<'a, Result<()>> {
                Box::pin(async move {
                    tracing::warn!(
                        "CSResturnAddrs: CodeBase: {}, CodeSize: {}, Fn: {}",
                        self.code_base,
                        self.code_size,
                        self.func
                    );
                    Ok(())
                })
            }
        }
    };
}
cs_resturn_addrs!(CSResturnAddrsPacket, "CSResturnAddrsPacket");
cs_resturn_addrs!(CSResturnAddrs05Packet, "CSResturnAddrs_05_Packet");

/// `CSHgResponsePacket` (level 1, 0x090) / `CSHgResponse_05_Packet` (level 5, 0x0AF):
/// `u8 unk`, `string`, `string dir`; C# only logs `dir`.
macro_rules! cs_hg_response {
    ($ty:ident, $name:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $ty {
            pub unk: u8,
            pub value: String,
            pub dir: String,
        }
        impl ClientPacket for $ty {
            const NAME: &'static str = $name;
            fn read(s: &mut PacketStream) -> Result<Self> {
                Ok(Self {
                    unk: s.read_u8()?,
                    value: s.read_string()?,
                    dir: s.read_string()?,
                })
            }
            fn handle<'a>(
                self,
                _server: &'a GameServer,
                _conn: &'a mut GameConnection,
            ) -> BoxFuture<'a, Result<()>> {
                Box::pin(async move {
                    tracing::info!("CSHgResponsePacket, dir: {}", self.dir);
                    Ok(())
                })
            }
        }
    };
}
cs_hg_response!(CSHgResponsePacket, "CSHgResponsePacket");
cs_hg_response!(CSHgResponse05Packet, "CSHgResponse_05_Packet");

/// Registers the C->S packets of this module (enter world, leave world, character list).
pub fn register(r: &mut crate::net::registry::PacketRegistry) {
    use crate::net::packet::{LEVEL_ENCRYPTED, LEVEL_PLAIN};
    use crate::opcodes::cs;
    r.register::<X2EnterWorldPacket>(LEVEL_PLAIN, cs::X2EnterWorldPacket)
        .register::<CSLeaveWorldPacket>(LEVEL_ENCRYPTED, cs::CSLeaveWorldPacket)
        .register::<CSAesXorKeyPacket>(LEVEL_PLAIN, cs::CSAesXorKeyPacket)
        .register::<CSAesXorKey05Packet>(LEVEL_ENCRYPTED, cs::CSAesXorKey_05_Packet)
        .register::<CSResturnAddrsPacket>(LEVEL_PLAIN, cs::CSResturnAddrsPacket)
        .register::<CSResturnAddrs05Packet>(LEVEL_ENCRYPTED, cs::CSResturnAddrs_05_Packet)
        .register::<CSHgResponsePacket>(LEVEL_PLAIN, cs::CSHgResponsePacket)
        .register::<CSHgResponse05Packet>(LEVEL_ENCRYPTED, cs::CSHgResponse_05_Packet);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_enter_world() {
        let mut s = PacketStream::new();
        s.write_u32(1)
            .write_u32(2)
            .write_u64(3)
            .write_u32(4)
            .write_i32(-1)
            .write_i16(5)
            .write_u32(6)
            .write_u32(7);
        let p = X2EnterWorldPacket::read(&mut s).unwrap();
        assert_eq!(
            p,
            X2EnterWorldPacket {
                p_from: 1,
                p_to: 2,
                account_id: 3,
                cookie: 4,
                zone_id: -1,
                tb: 5,
                revision: 6,
                index: 7
            }
        );
    }

    #[test]
    fn reads_list_character() {
        let mut s = PacketStream::new();
        s.write_i32(3).write_bytes_sized(&[7, 8, 9]);
        assert_eq!(
            CSListCharacterPacket::read(&mut s).unwrap(),
            CSListCharacterPacket {
                size: 3,
                data: vec![7, 8, 9]
            }
        );
    }
}
