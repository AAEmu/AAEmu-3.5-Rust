//! Headless 3.5 client flow: key exchange over the 3.5 RSA/AES/XOR handshake, lobby burst,
//! encrypted character select/spawn/notify-in-game frames.
//!
//! The headless client speaks the real wire format (`X2EnterWorld` level 1, RSA key exchange via
//! `CSAesXorKey_05`, encrypted level-5 C->S frames, level-2 proxy `FinishState`). Character select
//! uses the post-load `select_loaded` path because the integration fixture has no MySQL.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_commons::{Marshal, PacketStream};
use aes::cipher::{block_padding::NoPadding, BlockEncryptMut, KeyIvInit};
use rand::rngs::OsRng;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::{BigUint, RsaPublicKey};
use sqlx::mysql::MySqlPoolOptions;
use tokio::sync::mpsc;

use crate::config::AppConfig;
use crate::data::world_templates::{WorldTemplate, WorldTemplates};
use crate::data::GameData;
use crate::models::character::{Character, Inventory};
use crate::net::connection::{ConnCommand, GameConnection, GameState};
use crate::net::crypto::{
    EncryptionManager, DEFAULT_XOR_KEY_CONSTANT_1, DEFAULT_XOR_KEY_CONSTANT_2,
};
use crate::net::outbox::outbox;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::{cs, pp, sc};
use crate::world::session::{self, SelectDbData};
use crate::GameServer;

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

fn server() -> GameServer {
    let mut config = AppConfig {
        id: 1,
        ..AppConfig::default()
    };
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    config.world.move_guard_enabled = false;
    let db = MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, 100)],
        Vec::new(),
    )
    .unwrap();
    let server = GameServer::new(config, db, data);
    server.time.set(12.0);
    server
}

struct Client {
    conn: GameConnection,
    out: crate::net::outbox::OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

impl Client {
    fn new(server: &GameServer, id: u32) -> Self {
        let (out_tx, out) = outbox();
        let (cmd_tx, cmd) = mpsc::unbounded_channel();
        let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let (mut conn, handle) = GameConnection::new(id, peer, out_tx, cmd_tx);
        conn.set_reply_delay(server.reply_delay.clone());
        server.connections.add(handle);
        Self {
            conn,
            out,
            _cmd: cmd,
        }
    }

    fn drain(&mut self) -> Vec<Vec<u8>> {
        let mut v = Vec::new();
        while let Ok(f) = self.out.try_recv() {
            v.push(f.to_vec());
        }
        v
    }
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

fn l1(opcode: u16, body: &[u8]) -> Vec<u8> {
    let mut v = vec![0xDD, 0x01, 0x5A, 0x03];
    v.extend_from_slice(&opcode.to_le_bytes());
    v.extend_from_slice(body);
    v
}

fn l2(opcode: u16, body: &[u8]) -> Vec<u8> {
    let mut v = vec![0xDD, 0x02];
    v.extend_from_slice(&opcode.to_le_bytes());
    v.extend_from_slice(body);
    v
}

fn derive_xor_key(seed: u32) -> u32 {
    let head = ((seed ^ 0x1535_1715u32).wrapping_mul(seed)) ^ 0x070F_1F23u32;
    head.wrapping_mul(head)
}

fn inline_add(cry: &mut u32) -> u8 {
    *cry = cry.wrapping_add(0x002F_CBD5);
    let n = ((*cry >> 0x10) as u8) & 0x0F7;
    if n == 0 {
        0x0FE
    } else {
        n
    }
}

fn make_seq(secondary: &mut u32) -> u8 {
    let seq = secondary.wrapping_add(0x002F_A245);
    *secondary = seq;
    let mut result = ((seq >> 0x0E) as u8) & 0x73;
    if result == 0 {
        result = 0xFE;
    }
    result
}

struct ClientCrypto {
    aes: [u8; 16],
    iv: [u8; 16],
    xor_key: u32,
    offset_sequence: u8,
    secondary_sequence: u32,
    constant1: u32,
    constant2: u32,
}

impl ClientCrypto {
    fn new(aes: [u8; 16], xor_key: u32) -> Self {
        Self {
            aes,
            iv: [0; 16],
            xor_key,
            offset_sequence: 0,
            secondary_sequence: 0,
            constant1: DEFAULT_XOR_KEY_CONSTANT_1,
            constant2: DEFAULT_XOR_KEY_CONSTANT_2,
        }
    }
    fn initial() -> Self {
        Self::new([0; 16], 0).with_constants(0, 0)
    }
    fn with_constants(mut self, c1: u32, c2: u32) -> Self {
        self.constant1 = c1;
        self.constant2 = c2;
        self
    }
    fn reset_keys(&mut self, aes: [u8; 16], xor_key: u32) {
        self.aes = aes;
        self.iv = [0; 16];
        self.xor_key = xor_key;
        self.constant1 = DEFAULT_XOR_KEY_CONSTANT_1;
        self.constant2 = DEFAULT_XOR_KEY_CONSTANT_2;
    }
    fn frame(&mut self, opcode: u16, body: &[u8], count: u8) -> Vec<u8> {
        let mut plain = Vec::with_capacity(2 + 2 + body.len());
        plain.extend_from_slice(&[0, count]);
        plain.extend_from_slice(&opcode.to_le_bytes());
        plain.extend_from_slice(body);
        let padded = (plain.len() + 15) / 16 * 16;
        plain.resize(padded, 0);
        let len = plain.len();
        let mut buf = plain;
        let cipher = Aes128CbcEnc::new(&self.aes.into(), &self.iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buf, len)
            .expect("aes")
            .to_vec();
        self.iv.copy_from_slice(&cipher[cipher.len() - 16..]);
        let mut wire = Vec::with_capacity(3 + cipher.len());
        wire.extend_from_slice(&[0xDD, LEVEL_ENCRYPTED, 0x30]);
        wire.extend_from_slice(&cipher);
        let m = &wire[3..];
        let msg_key = (((wire.len() / 16) as u32).wrapping_sub(1) << 4)
            .wrapping_add(u32::from(wire[2].wrapping_sub(47)));
        let mut cry = msg_key.wrapping_mul(self.xor_key)
            ^ u32::from(make_seq(&mut self.secondary_sequence)).wrapping_add(self.constant1)
            ^ self.constant2;
        let offset = match self.offset_sequence {
            0 => 9,
            s if s % 3 == 0 => 5,
            s if s % 5 == 0 => 2,
            s if s % 7 == 0 => 11,
            s if s % 9 == 0 => 3,
            s if s % 11 == 0 => 7,
            _ => 4,
        };
        let n = offset * (m.len() / offset);
        let mut out = vec![0u8; m.len()];
        for i in (0..n).rev() {
            out[i] = m[i] ^ inline_add(&mut cry);
        }
        for i in n..m.len() {
            out[i] = m[i] ^ inline_add(&mut cry);
        }
        let add_seq = make_seq(&mut self.secondary_sequence);
        self.offset_sequence = self.offset_sequence.wrapping_add(add_seq).wrapping_add(1);
        let mut frame = Vec::with_capacity(3 + out.len());
        frame.extend_from_slice(&[0xDD, LEVEL_ENCRYPTED, 0x30]);
        frame.extend_from_slice(&out);
        frame
    }
}

fn rsa_from_enter_response(frame: &[u8]) -> RsaPublicKey {
    assert_eq!(
        &frame[..4],
        &[0xDD, 5, 0x00, 0x00],
        "X2EnterWorldResponse header"
    );
    let body = &frame[4..];
    let modulus = BigUint::from_bytes_be(&body[28..28 + 128]);
    let exponent = BigUint::from_bytes_be(&body[28 + 253..28 + 256]);
    RsaPublicKey::new(modulus, exponent).expect("rsa public key")
}

fn character(id: u32, name: &str) -> Character {
    let mut c = Character::new(id, 1000 + id, Default::default());
    c.unit.name = name.into();
    c.race = 1;
    c.gender = 1;
    c.unit.level = 10;
    c.unit.faction_id = 101;
    c.ability1 = 1;
    c.ability2 = 11;
    c.ability3 = 11;
    c.num_inventory_slots = 50;
    c.num_bank_slots = 50;
    c.inventory = Inventory::standalone(id, 50, 50);
    c.unit.transform.x = 100.0;
    c.unit.transform.y = 100.0;
    c.unit.transform.z = 100.0;
    c.unit.transform.zone_id = 100;
    c
}

#[tokio::test]
async fn headless_35_client_key_exchange_lobby_select_spawn_notify() {
    let server = server();
    let cookie = server
        .enter_world
        .add_account(7, 1, || false)
        .cookie()
        .unwrap();
    let mut client = Client::new(&server, 0x35A1_0001);
    let conn_id = client.conn.id;
    EncryptionManager::instance().remove_connection_keys(conn_id);

    // 1. Login cookie -> X2EnterWorld (level 1) -> X2EnterWorldResponse (level 5 RSA key).
    let mut enter = [0u8; 34];
    enter[8..16].copy_from_slice(&7u64.to_le_bytes());
    enter[16..20].copy_from_slice(&cookie.to_le_bytes());
    server
        .handle_frame(&mut client.conn, &l1(cs::X2EnterWorldPacket, &enter))
        .await
        .unwrap();
    let frames = client.drain();
    assert_eq!(frames.len(), 2, "X2EnterWorldResponse + ChangeState");
    let public = rsa_from_enter_response(&frames[0]);
    assert_eq!(frames[1][1], 2);
    assert_eq!(
        u16::from_le_bytes([frames[1][2], frames[1][3]]),
        pp::ChangeStatePacket
    );

    // 2. Key exchange: the first CSAesXorKey_05 frame uses the zero pre-key state.
    let aes = [0x11u8; 16];
    let seed = 0x1122_3344u32;
    let enc_aes = public.encrypt(&mut OsRng, Pkcs1v15Encrypt, &aes).unwrap();
    let enc_xor = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &seed.to_le_bytes())
        .unwrap();
    let mut key_body = PacketStream::new();
    key_body
        .write_i32(256)
        .write_i16(256)
        .write_raw(&enc_aes)
        .write_raw(&enc_xor);
    let mut crypto = ClientCrypto::initial();
    let key_frame = crypto.frame(cs::CSAesXorKey_05_Packet, key_body.as_bytes(), 0);
    // The burst after key exchange needs MySQL; the keys are stored before that query.
    let _ = server.handle_frame(&mut client.conn, &key_frame).await;
    crypto.reset_keys(aes, derive_xor_key(seed));

    // 3. Encrypted level-5 request proves the exchanged keys are live.
    let mut addrs = PacketStream::new();
    addrs.write_u32(1).write_u32(2).write_u32(3);
    let probe = crypto.frame(cs::CSResturnAddrs_05_Packet, addrs.as_bytes(), 1);
    server
        .handle_frame(&mut client.conn, &probe)
        .await
        .expect("encrypted level-5 frame with exchanged keys");

    // 4. Lobby configuration burst: proxy FinishState(0) is unencrypted level 2.
    server
        .handle_frame(
            &mut client.conn,
            &l2(pp::FinishStatePacket, &0i32.to_le_bytes()),
        )
        .await
        .unwrap();
    let lobby = client.drain();
    let initial = lobby
        .iter()
        .find(|f| f.len() > 4 && f[..4] == [0xDD, 5, 0x3D, 0x00])
        .expect("SCInitialConfig in lobby burst");
    assert!(initial.len() > 20);

    // 5. Character select (DB-free post-load path), spawn and NotifyInGame over encrypted frames.
    client.conn.characters = vec![character(1, "Alpha")];
    let c = client.conn.characters[0].clone();
    session::select_loaded(&server, &mut client.conn, c, SelectDbData::default()).unwrap();
    let select_burst = client.drain();
    assert!(select_burst.iter().any(|f| f.len() > 4
        && f[..4]
            == [
                0xDD,
                5,
                sc::SCCharacterStatePacket.to_le_bytes()[0],
                sc::SCCharacterStatePacket.to_le_bytes()[1]
            ]));

    let spawn_body = hex("1F 01 02 03 04 05 06 01 00 00 00");
    let spawn = crypto.frame(cs::CSSpawnCharacterPacket, &spawn_body, 2);
    server.handle_frame(&mut client.conn, &spawn).await.unwrap();
    let spawn_out = client.drain();
    assert!(
        spawn_out.iter().any(|f| f.len() > 4
            && f[..4]
                == [
                    0xDD,
                    5,
                    sc::SCUnitStatePacket.to_le_bytes()[0],
                    sc::SCUnitStatePacket.to_le_bytes()[1]
                ]),
        "SCUnitStatePacket after spawn"
    );
    assert_eq!(client.conn.state, GameState::World);

    let notify = crypto.frame(cs::CSNotifyInGamePacket, &[], 3);
    server
        .handle_frame(&mut client.conn, &notify)
        .await
        .unwrap();
    assert!(
        !client.drain().is_empty(),
        "NotifyInGame replies (chat/bless)"
    );
    assert!(client.conn.in_game_notified);
    EncryptionManager::instance().remove_connection_keys(conn_id);
}
