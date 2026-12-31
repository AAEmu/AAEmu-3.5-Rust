//! 3.5 incoming level-5 framing: AES-128-CBC + XOR `Decode` and the encrypted
//! `CSAesXorKey_05_Packet` key-exchange handler.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_commons::PacketStream;
use aaemu_game::config::AppConfig;
use aaemu_game::data::GameData;
use aaemu_game::error::Result;
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::crypto::{
    EncryptionManager, DEFAULT_XOR_KEY_CONSTANT_1, DEFAULT_XOR_KEY_CONSTANT_2,
};
use aaemu_game::net::outbox::outbox;
use aaemu_game::net::packet::LEVEL_ENCRYPTED;
use aaemu_game::net::registry::{ClientPacket, PacketRegistry};
use aaemu_game::opcodes::cs;
use aaemu_game::packets::c2g;
use aaemu_game::server::GameServer;
use aes::cipher::{block_padding::NoPadding, BlockEncryptMut, KeyIvInit};
use futures::future::BoxFuture;
use rand::rngs::OsRng;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::{BigUint, RsaPublicKey};
use tokio::sync::mpsc;

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

const PROBE_OPCODE: u16 = 0x401;

struct ProbePacket {
    value: u32,
}

impl ClientPacket for ProbePacket {
    const NAME: &'static str = "ProbePacket35";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            value: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            conn.payment.location = self.value as i32;
            Ok(())
        })
    }
}

fn test_server() -> GameServer {
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let mut server = GameServer::new(config, db, GameData::empty());
    let mut registry = PacketRegistry::new();
    c2g::register(&mut registry);
    registry.register::<ProbePacket>(LEVEL_ENCRYPTED, PROBE_OPCODE);
    server.registry = registry;
    server
}

fn client_conn(id: u32, account: u32) -> GameConnection {
    let (out_tx, _out) = outbox();
    let (cmd_tx, _cmd): (mpsc::UnboundedSender<ConnCommand>, _) = mpsc::unbounded_channel();
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let (mut conn, _handle) = GameConnection::new(id, peer, out_tx, cmd_tx);
    conn.set_account_id(account);
    conn
}

fn rsa_public(conn_id: u32) -> RsaPublicKey {
    let em = EncryptionManager::instance();
    em.remove_connection_keys(conn_id);
    let mut s = PacketStream::new();
    em.write_key_params(conn_id, &mut s);
    let params = s.into_bytes();
    assert_eq!(params.len(), 256);
    let modulus = BigUint::from_bytes_be(&params[..128]);
    let exponent = BigUint::from_bytes_be(&params[253..]);
    RsaPublicKey::new(modulus, exponent).expect("rsa public key")
}

fn derive_xor_key(seed: u32) -> u32 {
    let head = ((seed ^ 0x1535_1715u32).wrapping_mul(seed)) ^ 0x070F_1F23u32;
    head.wrapping_mul(head)
}

fn install_keys(
    em: &EncryptionManager,
    conn_id: u32,
    public: &RsaPublicKey,
    aes: [u8; 16],
    seed: u32,
) -> u32 {
    let enc_aes = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &aes)
        .expect("encrypt aes");
    let enc_xor = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &seed.to_le_bytes())
        .expect("encrypt xor");
    assert!(em.store_client_keys(conn_id, &enc_aes, &enc_xor));
    derive_xor_key(seed)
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

/// The client half of `EncryptionManager.DecodeXor` (XOR is symmetric).
fn encode_xor(
    body: &[u8],
    xor_key: u32,
    offset_sequence: &mut u8,
    secondary_sequence: &mut u32,
) -> Vec<u8> {
    let m_body = &body[3..];
    let msg_key = (((body.len() / 16) as u32).wrapping_sub(1) << 4)
        .wrapping_add(u32::from(body[2].wrapping_sub(47)));
    let mut cry = msg_key.wrapping_mul(xor_key)
        ^ u32::from(make_seq(secondary_sequence)).wrapping_add(DEFAULT_XOR_KEY_CONSTANT_1)
        ^ DEFAULT_XOR_KEY_CONSTANT_2;
    let offset = match *offset_sequence {
        0 => 9,
        seq if seq % 3 == 0 => 5,
        seq if seq % 5 == 0 => 2,
        seq if seq % 7 == 0 => 11,
        seq if seq % 9 == 0 => 3,
        seq if seq % 11 == 0 => 7,
        _ => 4,
    };
    let n = offset * (m_body.len() / offset);
    let mut out = vec![0u8; m_body.len()];
    for i in (0..n).rev() {
        out[i] = m_body[i] ^ inline_add(&mut cry);
    }
    for i in n..m_body.len() {
        out[i] = m_body[i] ^ inline_add(&mut cry);
    }
    let add_seq = make_seq(secondary_sequence);
    *offset_sequence = (*offset_sequence).wrapping_add(add_seq).wrapping_add(1);
    out
}

struct ClientCrypto {
    aes: [u8; 16],
    iv: [u8; 16],
    xor_key: u32,
    offset_sequence: u8,
    secondary_sequence: u32,
}

impl ClientCrypto {
    fn new(aes: [u8; 16], xor_key: u32) -> Self {
        Self {
            aes,
            iv: [0u8; 16],
            xor_key,
            offset_sequence: 0,
            secondary_sequence: 0,
        }
    }

    fn reset_keys(&mut self, aes: [u8; 16], xor_key: u32) {
        self.aes = aes;
        self.iv = [0u8; 16];
        self.xor_key = xor_key;
    }

    fn frame(&mut self, opcode: u16, body: &[u8], count: u8) -> Vec<u8> {
        self.frame_with_header(0xDD, 0x30, opcode, body, count)
    }

    fn frame_with_header(
        &mut self,
        unk: u8,
        salt: u8,
        opcode: u16,
        body: &[u8],
        count: u8,
    ) -> Vec<u8> {
        // Plaintext: [hash?, count][opcode u16 LE][body], zero-padded to an AES block.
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
            .expect("aes encrypt")
            .to_vec();
        self.iv.copy_from_slice(&cipher[cipher.len() - 16..]);

        let mut wire_body = Vec::with_capacity(3 + cipher.len());
        wire_body.extend_from_slice(&[unk, LEVEL_ENCRYPTED, salt]);
        wire_body.extend_from_slice(&cipher);
        let encrypted = encode_xor(
            &wire_body,
            self.xor_key,
            &mut self.offset_sequence,
            &mut self.secondary_sequence,
        );
        let mut frame = Vec::with_capacity(3 + encrypted.len());
        frame.extend_from_slice(&[unk, LEVEL_ENCRYPTED, salt]);
        frame.extend_from_slice(&encrypted);
        frame
    }
}

#[tokio::test]
async fn level_five_decode_dispatches_frames_across_sequence_and_iv_updates() {
    let server = test_server();
    let conn_id = 0x3505_0001;
    let em = EncryptionManager::instance();
    let public = rsa_public(conn_id);
    let aes = [0x11u8; 16];
    let seed = 0x1122_3344;
    let xor_key = install_keys(em, conn_id, &public, aes, seed);
    let mut crypto = ClientCrypto::new(aes, xor_key);
    let mut conn = client_conn(conn_id, 1001);

    let first = crypto.frame(PROBE_OPCODE, &101u32.to_le_bytes(), 0);
    server
        .handle_frame(&mut conn, &first)
        .await
        .expect("first level-5 frame");
    assert_eq!(conn.payment.location, 101);

    // Second frame in the same AES-CBC stream and XOR sequence state.
    let second = crypto.frame(PROBE_OPCODE, &202u32.to_le_bytes(), 1);
    server
        .handle_frame(&mut conn, &second)
        .await
        .expect("second level-5 frame");
    assert_eq!(conn.payment.location, 202);

    // Truncated level-5 frames must be rejected without panicking.
    for short in [
        &[0xDD, 0x05][..],
        &[0xDD, 0x05, 0x30][..],
        &[0xDD, 0x05, 0x30, 0][..],
    ] {
        assert!(server.handle_frame(&mut conn, short).await.is_err());
    }
    em.remove_connection_keys(conn_id);
}

#[tokio::test]
async fn csaes_xor_key_05_frame_stores_new_aes_and_xor_keys() {
    let server = test_server();
    let conn_id = 0x3505_0002;
    let em = EncryptionManager::instance();
    let public = rsa_public(conn_id);
    let initial_aes = [0x11u8; 16];
    let initial_seed = 0x1122_3344;
    let initial_xor = install_keys(em, conn_id, &public, initial_aes, initial_seed);
    let mut crypto = ClientCrypto::new(initial_aes, initial_xor);
    let mut conn = client_conn(conn_id, 1001);

    let new_aes = [0x22u8; 16];
    let new_seed = 0x5566_7788u32;
    let enc_aes = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &new_aes)
        .expect("encrypt new aes");
    let enc_xor = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &new_seed.to_le_bytes())
        .expect("encrypt new xor");
    let mut body = PacketStream::new();
    body.write_i32(256)
        .write_i16(256)
        .write_raw(&enc_aes)
        .write_raw(&enc_xor);
    let key_frame = crypto.frame(cs::CSAesXorKey_05_Packet, body.as_bytes(), 0);
    // The key packet stores the keys before the lobby burst; the burst itself needs MySQL,
    // so only the key-store half is observable in this fixture.
    let _ = server.handle_frame(&mut conn, &key_frame).await;

    crypto.reset_keys(new_aes, derive_xor_key(new_seed));
    let probe = crypto.frame(PROBE_OPCODE, &777u32.to_le_bytes(), 1);
    server
        .handle_frame(&mut conn, &probe)
        .await
        .expect("frame encrypted with exchanged keys");
    assert_eq!(conn.payment.location, 777);
    em.remove_connection_keys(conn_id);
}

/// The 3.5 client's C->S "unk" byte is not `0xDD` (the C# reader ignores it). Level-5
/// decryption must be selected by the level byte so real client packets are not parsed as
/// plaintext unknown opcodes.
#[tokio::test]
async fn level_five_decode_accepts_a_non_dd_client_header_byte() {
    let server = test_server();
    let conn_id = 0x3505_0003;
    let em = EncryptionManager::instance();
    let public = rsa_public(conn_id);
    let aes = [0x33u8; 16];
    let seed = 0x5566_7788;
    let xor_key = install_keys(em, conn_id, &public, aes, seed);
    let mut crypto = ClientCrypto::new(aes, xor_key);
    let mut conn = client_conn(conn_id, 1003);

    // The real client also writes a non-constant salt byte that enters the XOR key formula.
    let frame = crypto.frame_with_header(0x00, 0x37, PROBE_OPCODE, &303u32.to_le_bytes(), 0);
    server
        .handle_frame(&mut conn, &frame)
        .await
        .expect("real-client-style level-5 frame");
    assert_eq!(conn.payment.location, 303);
    em.remove_connection_keys(conn_id);
}
