//! Headless 3.5 game-server wire client: level-1 `X2EnterWorld`, RSA key exchange
//! (`CSAesXorKey_05`), encrypted level-5 C->S frames and the StoC-encrypted S->C frames.

use std::time::Duration;

use aaemu_commons::PacketStream;
use aaemu_game::opcodes::{cs, name_of, pp, sc};
use aes::cipher::{block_padding::NoPadding, BlockEncryptMut, KeyIvInit};
use anyhow::{anyhow, bail, Context};
use futures::{SinkExt, StreamExt};
use rand::rngs::OsRng;
use rand::RngCore;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::{BigUint, RsaPublicKey};
use tokio::net::TcpStream;
use tokio_util::codec::Framed;

use aaemu_commons::net::FrameCodec;

use crate::record::{Channel, Dir, Recorder};

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

/// 3.5 `EncryptionManager.DefaultXorKeyConstant1`.
pub const XOR_KEY_CONSTANT_1: u32 = 0x7535_357E;
/// 3.5 `EncryptionManager.DefaultXorKeyConstant2`.
pub const XOR_KEY_CONSTANT_2: u32 = 0xDBE3_545C;

/// One decoded S->C game packet (level 5 body after StoC decoding, level 2 proxy body).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub level: u8,
    pub opcode: u16,
    pub body: Vec<u8>,
}

/// Decoded `X2EnterWorldResponsePacket` (3.5, level 5, 294-byte body).
#[derive(Debug, Clone)]
pub struct EnterWorldResponse {
    pub reason: i16,
    pub token: u32,
    pub port: u16,
    pub world_time: i64,
    pub public_key: RsaPublicKey,
}

/// `EncryptionManager.StoCEncrypt`: symmetric fixed-keystream XOR used on S->C level-5 frames.
pub fn sto_c_encrypt(body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let mut array = vec![0u8; length];
    let mut cry = (length as u32) ^ 0x1F21_75A0;
    let n = 4 * (length / 4);
    for i in (0..n).rev() {
        array[i] = body[i] ^ inline_add(&mut cry);
    }
    for i in n..length {
        array[i] = body[i] ^ inline_add(&mut cry);
    }
    array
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

/// `EncryptionManager.Crc8`.
pub fn crc8(data: &[u8]) -> u8 {
    let mut checksum: u32 = 0;
    for &b in data {
        checksum = checksum.wrapping_mul(0x13).wrapping_add(u32::from(b));
    }
    checksum as u8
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

/// `StoreClientKeys` XOR key derivation (3.5.3.0 AAClassic).
pub fn derive_xor_key(seed: u32) -> u32 {
    let head = ((seed ^ 0x1535_1715u32).wrapping_mul(seed)) ^ 0x070F_1F23u32;
    head.wrapping_mul(head)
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
    fn initial() -> Self {
        Self {
            aes: [0; 16],
            iv: [0; 16],
            xor_key: 0,
            offset_sequence: 0,
            secondary_sequence: 0,
            constant1: 0,
            constant2: 0,
        }
    }

    fn install(&mut self, aes: [u8; 16], xor_key: u32) {
        self.aes = aes;
        self.iv = [0; 16];
        self.xor_key = xor_key;
        self.constant1 = XOR_KEY_CONSTANT_1;
        self.constant2 = XOR_KEY_CONSTANT_2;
    }

    fn frame(&mut self, opcode: u16, body: &[u8], count: u8) -> Vec<u8> {
        let mut plain = Vec::with_capacity(4 + body.len());
        plain.extend_from_slice(&[0, count]);
        plain.extend_from_slice(&opcode.to_le_bytes());
        plain.extend_from_slice(body);
        let padded = plain.len().div_ceil(16) * 16;
        plain.resize(padded, 0);
        let len = plain.len();
        let mut buf = plain;
        let cipher = Aes128CbcEnc::new(&self.aes.into(), &self.iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buf, len)
            .expect("aes encrypt")
            .to_vec();
        self.iv.copy_from_slice(&cipher[cipher.len() - 16..]);

        let mut wire = Vec::with_capacity(3 + cipher.len());
        wire.extend_from_slice(&[0xDD, 5, 0x30]);
        wire.extend_from_slice(&cipher);
        let m = &wire[3..];
        let msg_key = (((wire.len() / 16) as u32).wrapping_sub(1) << 4)
            .wrapping_add(u32::from(wire[2].wrapping_sub(47)));
        let mut cry = msg_key.wrapping_mul(self.xor_key)
            ^ u32::from(make_seq(&mut self.secondary_sequence)).wrapping_add(self.constant1)
            ^ self.constant2;
        let offset = match self.offset_sequence {
            0 => 9,
            s if s.is_multiple_of(3) => 5,
            s if s.is_multiple_of(5) => 2,
            s if s.is_multiple_of(7) => 11,
            s if s.is_multiple_of(9) => 3,
            s if s.is_multiple_of(11) => 7,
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
        frame.extend_from_slice(&[0xDD, 5, 0x30]);
        frame.extend_from_slice(&out);
        frame
    }
}

/// Headless 3.5 game-session client.
pub struct GameClient35 {
    framed: Framed<TcpStream, FrameCodec>,
    rec: Recorder,
    crypto: Option<ClientCrypto>,
    pub timeout: Duration,
}

impl GameClient35 {
    pub async fn connect(addr: &str, rec: Recorder) -> anyhow::Result<Self> {
        let sock = TcpStream::connect(addr)
            .await
            .with_context(|| format!("connecting to game server {addr}"))?;
        sock.set_nodelay(true)?;
        Ok(Self {
            framed: Framed::new(sock, FrameCodec),
            rec,
            crypto: None,
            timeout: Duration::from_secs(15),
        })
    }

    async fn send(
        &mut self,
        level: u8,
        opcode: u16,
        payload: Vec<u8>,
        body: &[u8],
    ) -> anyhow::Result<()> {
        let name = if level == 2 {
            name_of(pp::NAMES, opcode)
        } else {
            name_of(cs::NAMES, opcode)
        }
        .unwrap_or("CSPacket");
        self.rec
            .push(Channel::Game, Dir::C2S, level, opcode, name, body);
        self.framed.send(payload).await?;
        Ok(())
    }

    fn level1_payload(opcode: u16, body: &[u8]) -> Vec<u8> {
        let mut v = vec![0xDD, 0x01, 0, 0];
        v.extend_from_slice(&opcode.to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn proxy_payload(opcode: u16, body: &[u8]) -> Vec<u8> {
        let mut v = vec![0xDD, 0x02];
        v.extend_from_slice(&opcode.to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    /// Sends level-1 `X2EnterWorldPacket` (3.5 layout: `pFrom u32, pTo u32, accountId u64,
    /// cookie u32, zoneId i32, tb i16, revision u32, index u32`).
    pub async fn enter_world(&mut self, account_id: u32, cookie: u32) -> anyhow::Result<()> {
        let mut s = PacketStream::new();
        s.write_u32(0)
            .write_u32(0)
            .write_u64(u64::from(account_id))
            .write_u32(cookie)
            .write_i32(0)
            .write_i16(0)
            .write_u32(0)
            .write_u32(0);
        let body = s.into_bytes();
        let payload = Self::level1_payload(cs::X2EnterWorldPacket, &body);
        self.send(1, cs::X2EnterWorldPacket, payload, &body).await
    }

    /// Sends proxy `FinishStatePacket(state)` (level 2, unencrypted).
    pub async fn finish_state(&mut self, state: i32) -> anyhow::Result<()> {
        let body = state.to_le_bytes();
        let payload = Self::proxy_payload(pp::FinishStatePacket, &body);
        self.send(2, pp::FinishStatePacket, payload, &body).await
    }

    /// Reads and decodes the next S->C game frame (StoC-decrypts level-5 frames, verifies Crc8).
    pub async fn recv(&mut self) -> anyhow::Result<Packet> {
        let frame = tokio::time::timeout(self.timeout, self.framed.next())
            .await
            .map_err(|_| anyhow!("timed out waiting for a game packet"))?
            .ok_or_else(|| anyhow!("game server closed the connection"))??;
        let packet = decode_sc_frame(&frame)?;
        let name = if packet.level == 2 {
            name_of(pp::NAMES, packet.opcode)
        } else {
            name_of(sc::NAMES, packet.opcode)
        }
        .unwrap_or("SCPacket");
        self.rec.push(
            Channel::Game,
            Dir::S2C,
            packet.level,
            packet.opcode,
            name,
            &packet.body,
        );
        Ok(packet)
    }

    /// Waits for the first packet with `(level, opcode)`.
    pub async fn wait_for(&mut self, level: u8, opcode: u16) -> anyhow::Result<Packet> {
        for _ in 0..64 {
            let p = self.recv().await?;
            if p.level == level && p.opcode == opcode {
                return Ok(p);
            }
        }
        bail!("packet 0x{opcode:03x} (level {level}) not seen in the first 64 frames")
    }

    /// Sends `CSAesXorKey_05_Packet` with RSA-encrypted AES key and XOR seed and installs the
    /// resulting client crypto state (initial frame uses the zero pre-key state, like the client).
    pub async fn exchange_keys(
        &mut self,
        public: &RsaPublicKey,
    ) -> anyhow::Result<([u8; 16], u32)> {
        let mut aes = [0u8; 16];
        OsRng.fill_bytes(&mut aes);
        let mut seed_bytes = [0u8; 4];
        OsRng.fill_bytes(&mut seed_bytes);
        let seed = u32::from_le_bytes(seed_bytes);
        let enc_aes = public
            .encrypt(&mut OsRng, Pkcs1v15Encrypt, &aes)
            .context("encrypt AES key")?;
        let enc_xor = public
            .encrypt(&mut OsRng, Pkcs1v15Encrypt, &seed.to_le_bytes())
            .context("encrypt XOR seed")?;
        let mut s = PacketStream::new();
        s.write_i32(256)
            .write_i16(256)
            .write_raw(&enc_aes)
            .write_raw(&enc_xor);
        let body = s.into_bytes();
        let mut crypto = ClientCrypto::initial();
        let payload = crypto.frame(cs::CSAesXorKey_05_Packet, &body, 0);
        self.send(5, cs::CSAesXorKey_05_Packet, payload, &body)
            .await?;
        let xor_key = derive_xor_key(seed);
        crypto.install(aes, xor_key);
        self.crypto = Some(crypto);
        Ok((aes, xor_key))
    }

    /// Sends an encrypted level-5 C->S packet (`count` is the client message counter byte).
    pub async fn send_encrypted(
        &mut self,
        opcode: u16,
        body: &[u8],
        count: u8,
    ) -> anyhow::Result<()> {
        let crypto = self
            .crypto
            .as_mut()
            .ok_or_else(|| anyhow!("keys not exchanged yet"))?;
        let payload = crypto.frame(opcode, body, count);
        self.send(5, opcode, payload, body).await
    }
}

/// Decodes one S->C frame payload (without the outer `u16` length).
pub fn decode_sc_frame(frame: &[u8]) -> anyhow::Result<Packet> {
    if frame.len() < 4 || frame[0] != 0xDD {
        bail!("bad game frame header");
    }
    match frame[1] {
        5 => {
            let data = sto_c_encrypt(&frame[2..]);
            if data.len() < 4 {
                bail!("short encrypted game frame");
            }
            if crc8(&data[1..]) != data[0] {
                bail!("level-5 Crc8 mismatch");
            }
            let _count = data[1];
            let opcode = u16::from_le_bytes([data[2], data[3]]);
            Ok(Packet {
                level: 5,
                opcode,
                body: data[4..].to_vec(),
            })
        }
        2 => Ok(Packet {
            level: 2,
            opcode: u16::from_le_bytes([frame[2], frame[3]]),
            body: frame[4..].to_vec(),
        }),
        1 => {
            if frame.len() < 6 {
                bail!("short level-1 frame");
            }
            Ok(Packet {
                level: 1,
                opcode: u16::from_le_bytes([frame[4], frame[5]]),
                body: frame[6..].to_vec(),
            })
        }
        other => bail!("unsupported game frame level {other}"),
    }
}

/// Parses a 3.5 `X2EnterWorldResponsePacket` (level 5, opcode 0, 294-byte body).
pub fn parse_enter_world_response(packet: &Packet) -> anyhow::Result<EnterWorldResponse> {
    if packet.level != 5 || packet.opcode != 0 {
        bail!(
            "expected X2EnterWorldResponse (level 5, 0x000), got level {} 0x{:03x}",
            packet.level,
            packet.opcode
        );
    }
    let body = &packet.body;
    if body.len() != 294 {
        bail!(
            "X2EnterWorldResponse body {} bytes, expected 294",
            body.len()
        );
    }
    let mut s = PacketStream::from_bytes(body.clone());
    let reason = s.read_i16()?;
    let token = s.read_u32()?;
    let port = s.read_u16()?;
    let world_time = s.read_i64()?;
    let tz = s.read_u32()?;
    let pub_size = s.read_i16()?;
    let pub_len = s.read_i16()?;
    let dw_size = s.read_i32()?;
    if reason != 0 {
        bail!("X2EnterWorldResponse refused: reason {reason}");
    }
    if tz != 300 || pub_size != 260 || pub_len != 260 || dw_size != 1024 {
        bail!("unexpected X2EnterWorldResponse RSA params: tz {tz}, pub {pub_size}/{pub_len}, dw {dw_size}");
    }
    let modulus = s.read_bytes(128)?;
    let _padding = s.read_bytes(125)?;
    let exponent = s.read_bytes(3)?;
    let _nat_ip = s.read_u32()?;
    let _nat_port = s.read_u16()?;
    let _authority = s.read_i32()?;
    let public_key = RsaPublicKey::new(
        BigUint::from_bytes_be(&modulus),
        BigUint::from_bytes_be(&exponent),
    )
    .context("X2EnterWorldResponse RSA public key")?;
    Ok(EnterWorldResponse {
        reason,
        token,
        port,
        world_time,
        public_key,
    })
}
