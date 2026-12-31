//! 3.5 game-channel encryption (`AAEmu.Commons.Cryptography.EncryptionManager`, `ConnectionKeychain`).
//!
//! Ports the C# 3.5 `AAC3500` crypto primitives that are needed for the level-5 game channel:
//! RSA-1024 key exchange (`WriteKeyParams` / `StoreClientKeys`), S->C `StoCEncrypt`, C->S
//! `Decode` (XOR + AES-128-CBC), `Crc8` and the per-connection message counters.
//!
//! Not yet wired into [`super::packet`] / [`super::listener`] — this module is the standalone
//! ported core with test vectors checked against the C# implementation.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
use rand::rngs::OsRng;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};

use aaemu_commons::PacketStream;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// `EncryptionManager.DefaultXorKeyConstant1` (3.5.3.0 AAClassic).
pub const DEFAULT_XOR_KEY_CONSTANT_1: u32 = 0x7535_357E;
/// `EncryptionManager.DefaultXorKeyConstant2`.
pub const DEFAULT_XOR_KEY_CONSTANT_2: u32 = 0xDBE3_545C;

/// `ConnectionKeychain` (per-connection RSA/AES/XOR state).
pub struct ConnectionKeychain {
    pub connection_id: u32,
    pub rsa_key_pair: RsaPrivateKey,
    pub received_keys: bool,
    pub aes_key: Vec<u8>,
    pub iv: [u8; 16],
    pub xor_key: u32,
    pub xor_key_constant1: u32,
    pub xor_key_constant2: u32,
    pub sc_message_count: u8,
    pub cs_message_count: u8,
    pub cs_offset_sequence: u8,
    pub cs_secondary_offset_sequence: u32,
}

impl ConnectionKeychain {
    pub fn new(connection_id: u32) -> Self {
        let rsa_key_pair =
            RsaPrivateKey::new(&mut OsRng, 1024).expect("1024-bit RSA key generation failed");
        Self {
            connection_id,
            rsa_key_pair,
            received_keys: false,
            aes_key: vec![0u8; 16],
            iv: [0u8; 16],
            xor_key: 0,
            xor_key_constant1: 0,
            xor_key_constant2: 0,
            sc_message_count: 0,
            cs_message_count: 0,
            cs_offset_sequence: 0,
            cs_secondary_offset_sequence: 0,
        }
    }
}

/// `EncryptionManager` (singleton map by connection id).
pub struct EncryptionManager {
    keys: Mutex<HashMap<u32, ConnectionKeychain>>,
}

impl EncryptionManager {
    fn global() -> &'static EncryptionManager {
        static MANAGER: OnceLock<EncryptionManager> = OnceLock::new();
        MANAGER.get_or_init(|| EncryptionManager {
            keys: Mutex::new(HashMap::new()),
        })
    }

    /// `EncryptionManager.Instance`.
    pub fn instance() -> &'static EncryptionManager {
        Self::global()
    }

    fn with_keys<R>(&self, connection_id: u32, f: impl FnOnce(&mut ConnectionKeychain) -> R) -> R {
        let mut map = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        let keys = map
            .entry(connection_id)
            .or_insert_with(|| ConnectionKeychain::new(connection_id));
        f(keys)
    }

    pub fn remove_connection_keys(&self, connection_id: u32) {
        let mut map = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&connection_id);
    }

    /// `WriteKeyParams`: 128-byte modulus + 125 zero bytes + 3-byte exponent (256 bytes).
    pub fn write_key_params(&self, connection_id: u32, stream: &mut PacketStream) {
        self.with_keys(connection_id, |keys| {
            let public = RsaPublicKey::from(&keys.rsa_key_pair);
            let mut modulus = public.n().to_bytes_be();
            if modulus.len() < 128 {
                let mut padded = vec![0u8; 128 - modulus.len()];
                padded.extend_from_slice(&modulus);
                modulus = padded;
            }
            let exponent = public.e().to_bytes_be();
            stream
                .write_raw(&modulus)
                .write_raw(&[0u8; 125])
                .write_raw(&exponent);
        });
    }

    /// `StoreClientKeys`: RSA-decrypts the client AES key and XOR seed, derives `XorKey`.
    pub fn store_client_keys(
        &self,
        connection_id: u32,
        aes_key_encrypted: &[u8],
        xor_key_encrypted: &[u8],
    ) -> bool {
        self.with_keys(connection_id, |keys| {
            let xor_raw = match keys
                .rsa_key_pair
                .decrypt(Pkcs1v15Encrypt, xor_key_encrypted)
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!(
                        "StoreClientKeys: XOR RSA decrypt failed for connection {connection_id}: {e}"
                    );
                    return false;
                }
            };
            let aes_key = match keys
                .rsa_key_pair
                .decrypt(Pkcs1v15Encrypt, aes_key_encrypted)
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!(
                        "StoreClientKeys: AES RSA decrypt failed for connection {connection_id}: {e}"
                    );
                    return false;
                }
            };
            if xor_raw.len() < 4 {
                tracing::error!("StoreClientKeys: decrypted XOR seed is too short");
                return false;
            }
            let mut head = u32::from_le_bytes([xor_raw[0], xor_raw[1], xor_raw[2], xor_raw[3]]);
            // 3.5.3.0 AAClassic derivation.
            head = ((head ^ 0x1535_1715u32).wrapping_mul(head)) ^ 0x070F_1F23u32;
            keys.xor_key = head.wrapping_mul(head);
            keys.aes_key = aes_key;
            keys.iv = [0u8; 16];
            keys.received_keys = true;
            if keys.xor_key_constant1 == 0 || keys.xor_key_constant2 == 0 {
                keys.xor_key_constant1 = DEFAULT_XOR_KEY_CONSTANT_1;
                keys.xor_key_constant2 = DEFAULT_XOR_KEY_CONSTANT_2;
            }
            true
        })
    }

    pub fn get_sc_message_count(&self, connection_id: u32) -> u8 {
        self.with_keys(connection_id, |keys| keys.sc_message_count)
    }

    pub fn inc_sc_message_count(&self, connection_id: u32) {
        self.with_keys(connection_id, |keys| {
            keys.sc_message_count = keys.sc_message_count.wrapping_add(1);
        });
    }

    pub fn get_and_inc_sc_message_count(&self, connection_id: u32) -> u8 {
        self.with_keys(connection_id, |keys| {
            let v = keys.sc_message_count;
            keys.sc_message_count = keys.sc_message_count.wrapping_add(1);
            v
        })
    }

    /// `EncryptionManager.Crc8(byte[])`.
    pub fn crc8(data: &[u8]) -> u8 {
        let mut checksum: u32 = 0;
        for &b in data {
            checksum = checksum.wrapping_mul(0x13).wrapping_add(u32::from(b));
        }
        checksum as u8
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

    /// `EncryptionManager.StoCEncrypt(byte[] bodyPacket)`: the S->C level-5 body cipher
    /// (note: it is a keystream XOR, not an encryption; `Decode` does not invert it).
    pub fn sto_c_encrypt(body: &[u8]) -> Vec<u8> {
        let length = body.len();
        let mut array = vec![0u8; length];
        let mut cry = (length as u32) ^ 0x1F21_75A0;
        let n = 4 * (length / 4);
        if n > 0 {
            for i in (0..n).rev() {
                array[i] = body[i] ^ Self::inline_add(&mut cry);
            }
        }
        for i in n..length {
            array[i] = body[i] ^ Self::inline_add(&mut cry);
        }
        array
    }

    fn make_seq(keys: &mut ConnectionKeychain) -> u8 {
        let mut seq = keys.cs_secondary_offset_sequence;
        seq = seq.wrapping_add(0x002F_A245);
        let mut result = ((seq >> 0xE) as u8) & 0x73;
        if result == 0 {
            result = 0xFE;
        }
        keys.cs_secondary_offset_sequence = seq;
        result
    }

    fn decode_xor(body_packet: &[u8], keys: &mut ConnectionKeychain) -> Vec<u8> {
        if body_packet.len() < 4 {
            return Vec::new();
        }
        let xor_key = keys.xor_key;
        let m_body_packet = &body_packet[3..];
        let msg_key = (((body_packet.len() / 16) as u32).wrapping_sub(1) << 4)
            .wrapping_add(u32::from(body_packet[2].wrapping_sub(47)));
        let mul = msg_key.wrapping_mul(xor_key);
        let seq = Self::make_seq(keys);
        let mut cry =
            mul ^ u32::from(seq).wrapping_add(keys.xor_key_constant1) ^ keys.xor_key_constant2;

        let seq_offset = keys.cs_offset_sequence;
        let offset: usize = if seq_offset != 0 {
            if !seq_offset.is_multiple_of(3) {
                if !seq_offset.is_multiple_of(5) {
                    if !seq_offset.is_multiple_of(7) {
                        if !seq_offset.is_multiple_of(9) {
                            if seq_offset.is_multiple_of(11) {
                                7
                            } else {
                                4
                            }
                        } else {
                            3
                        }
                    } else {
                        11
                    }
                } else {
                    2
                }
            } else {
                5
            }
        } else {
            9
        };

        let mut array = vec![0u8; m_body_packet.len()];
        let n = offset * (m_body_packet.len() / offset);
        for i in (0..n).rev() {
            array[i] = m_body_packet[i] ^ Self::inline_add(&mut cry);
        }
        for i in n..m_body_packet.len() {
            array[i] = m_body_packet[i] ^ Self::inline_add(&mut cry);
        }

        // C#: keys.CSOffsetSequence += MakeSeq(keys); keys.CSOffsetSequence += 1;
        let add_seq = Self::make_seq(keys);
        keys.cs_offset_sequence = keys
            .cs_offset_sequence
            .wrapping_add(add_seq)
            .wrapping_add(1);
        array
    }

    fn decode_aes(cipher: &[u8], aes_key: &[u8], iv: &mut [u8; 16]) -> Option<Vec<u8>> {
        if cipher.is_empty() || !cipher.len().is_multiple_of(16) || aes_key.len() != 16 {
            return None;
        }
        let old_iv = *iv;
        let last = cipher.len() - 16;
        iv.copy_from_slice(&cipher[last..]);
        let mut buf = cipher.to_vec();
        let key: [u8; 16] = aes_key.try_into().ok()?;
        let dec = Aes128CbcDec::new(&key.into(), &old_iv.into());
        let plain = dec.decrypt_padded_mut::<NoPadding>(&mut buf).ok()?;
        Some(plain.to_vec())
    }

    /// `EncryptionManager.Decode`: decrypts a C->S level-5 body for `connection_id`.
    pub fn decode(&self, data: &[u8], connection_id: u32) -> Vec<u8> {
        self.with_keys(connection_id, |keys| {
            let cipher = Self::decode_xor(data, keys);
            let plain = Self::decode_aes(&cipher, &keys.aes_key, &mut keys.iv).unwrap_or_default();
            keys.cs_message_count = keys.cs_message_count.wrapping_add(1);
            plain
        })
    }

    /// Wraps an encoded level-5 placeholder frame (`[0xDD][0x05][opcode u16][body]`) the way
    /// `GamePacket.EncodeFrame` does: `[count u8][opcode/body]` + Crc8, then `StoCEncrypt`,
    /// yielding `[0xDD][0x05][encrypted]`. Returns `None` for non-level-5 frames.
    pub fn maybe_encode_sc_frame(&self, connection_id: u32, frame: &[u8]) -> Option<Vec<u8>> {
        if frame.len() < 4 || frame[0] != 0xDD || frame[1] != 5 {
            return None;
        }
        let payload = &frame[2..];
        let count = self.get_and_inc_sc_message_count(connection_id);
        let mut body = Vec::with_capacity(1 + payload.len());
        body.push(count);
        body.extend_from_slice(payload);
        let crc = Self::crc8(&body);
        let mut data = Vec::with_capacity(1 + body.len());
        data.push(crc);
        data.extend_from_slice(&body);
        let encrypted = Self::sto_c_encrypt(&data);
        let mut out = Vec::with_capacity(2 + encrypted.len());
        out.push(0xDD);
        out.push(5);
        out.extend_from_slice(&encrypted);
        Some(out)
    }

    /// Test/helper: install raw key material without RSA (used by flow tests).
    #[cfg(test)]
    fn set_raw_keys(&self, connection_id: u32, aes_key: [u8; 16], xor_key: u32) {
        self.with_keys(connection_id, |keys| {
            keys.aes_key = aes_key.to_vec();
            keys.xor_key = xor_key;
            keys.xor_key_constant1 = DEFAULT_XOR_KEY_CONSTANT_1;
            keys.xor_key_constant2 = DEFAULT_XOR_KEY_CONSTANT_2;
            keys.received_keys = true;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sto_c_encrypt_matches_csharp_vectors() {
        // Vectors generated by the C# 3.5 `StoCEncrypt` implementation.
        let data = [
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
            0x0f, 0x10, 0x11, 0x12,
        ];
        assert_eq!(
            hex::encode(EncryptionManager::sto_c_encrypt(&data)),
            "17e4b5825221f0cf9e7a4b1cedbe8e415467"
        );
        assert!(EncryptionManager::sto_c_encrypt(&[]).is_empty());
        assert_eq!(
            hex::encode(EncryptionManager::sto_c_encrypt(&[0xdd, 0x05, 0x11, 0x22])),
            "3db59073"
        );
    }

    #[test]
    fn crc8_reference() {
        // checksum = checksum * 0x13 + byte (mod 256) over the 2-byte body [0x05, 0x00]
        assert_eq!(EncryptionManager::crc8(&[0x05, 0x00]), 0x5F);
        assert_eq!(EncryptionManager::crc8(&[]), 0);
    }

    #[test]
    fn rsa_key_exchange_and_key_derivation() {
        let em = EncryptionManager::instance();
        let conn = 9001;
        em.remove_connection_keys(conn);
        let mut s = PacketStream::new();
        em.write_key_params(conn, &mut s);
        let params = s.into_bytes();
        assert_eq!(params.len(), 256);

        // Re-encrypt test keys with this connection's public key.
        let public = {
            let map = em.keys.lock().unwrap();
            let k = map.get(&conn).unwrap();
            let public = RsaPublicKey::from(&k.rsa_key_pair);
            assert_eq!(params[..128], public.n().to_bytes_be()[..]);
            assert_eq!(params[128..253], [0u8; 125]);
            assert_eq!(params[253..], public.e().to_bytes_be()[..]);
            public
        };

        let aes_plain = [0xAAu8; 16];
        let xor_seed = 0x1122_3344u32.to_le_bytes();
        let enc_aes = public
            .encrypt(&mut OsRng, Pkcs1v15Encrypt, &aes_plain)
            .unwrap();
        let enc_xor = public
            .encrypt(&mut OsRng, Pkcs1v15Encrypt, &xor_seed)
            .unwrap();
        assert!(em.store_client_keys(conn, &enc_aes, &enc_xor));
        let mut expected_head =
            ((0x1122_3344u32 ^ 0x1535_1715u32).wrapping_mul(0x1122_3344u32)) ^ 0x070F_1F23u32;
        expected_head = expected_head.wrapping_mul(expected_head);
        {
            let map = em.keys.lock().unwrap();
            let k = map.get(&conn).unwrap();
            assert!(k.received_keys);
            assert_eq!(k.aes_key, aes_plain.to_vec());
            assert_eq!(k.xor_key, expected_head);
            assert_eq!(k.xor_key_constant1, DEFAULT_XOR_KEY_CONSTANT_1);
            assert_eq!(k.xor_key_constant2, DEFAULT_XOR_KEY_CONSTANT_2);
        }
        em.remove_connection_keys(conn);
    }

    #[test]
    fn counters_and_aes_roundtrip() {
        let em = EncryptionManager::instance();
        let conn = 9002;
        em.remove_connection_keys(conn);
        assert_eq!(em.get_and_inc_sc_message_count(conn), 0);
        assert_eq!(em.get_and_inc_sc_message_count(conn), 1);
        assert_eq!(em.get_sc_message_count(conn), 2);

        // CBC decrypt with NoPadding updates IV to the last ciphertext block.
        let key = [0x11u8; 16];
        let iv = [0x22u8; 16];
        let plain = vec![0x33u8; 32];
        use aes::cipher::BlockEncryptMut;
        type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
        let mut buf = plain.clone();
        let enc = Aes128CbcEnc::new(&key.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buf, plain.len())
            .unwrap()
            .to_vec();
        let mut current_iv = iv;
        let out = EncryptionManager::decode_aes(&enc, &key, &mut current_iv).unwrap();
        assert_eq!(out, plain);
        assert_eq!(current_iv, enc[16..32]);
        em.remove_connection_keys(conn);
    }
}
