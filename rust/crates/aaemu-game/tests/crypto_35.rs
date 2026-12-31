//! 3.5 game-crypto tests (public API only; runnable without the 1.2 unit-test fixtures).

use aaemu_commons::PacketStream;
use aaemu_game::net::crypto::EncryptionManager;
use rand::rngs::OsRng;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, RsaPublicKey};

#[test]
fn sto_c_encrypt_matches_csharp_vectors() {
    let data = [
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
        0x10, 0x11, 0x12,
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
    assert_eq!(EncryptionManager::crc8(&[0x05, 0x00]), 0x5F);
    assert_eq!(EncryptionManager::crc8(&[]), 0);

    // Level-5 frame placeholder [DD][05][opcode=3][body AA BB] with counter starting at 0:
    // expected produced by the C# 3.5 Crc8 + StoCEncrypt.
    let em = EncryptionManager::instance();
    let conn = 0xCAFE_3503;
    em.remove_connection_keys(conn);
    let frame = em
        .maybe_encode_sc_frame(conn, &[0xdd, 0x05, 0x03, 0x00, 0xaa, 0xbb])
        .unwrap();
    assert_eq!(hex::encode(&frame), "dd055ab08251bafb");
    // Non-level-5 frames pass through untouched.
    assert!(em
        .maybe_encode_sc_frame(conn, &[0xdd, 0x01, 0, 0, 1, 0])
        .is_none());
    em.remove_connection_keys(conn);
}

#[test]
fn rsa_key_params_and_store_client_keys() {
    let em = EncryptionManager::instance();
    let conn = 0xCAFE_3501;
    em.remove_connection_keys(conn);

    let mut s = PacketStream::new();
    em.write_key_params(conn, &mut s);
    let params = s.into_bytes();
    assert_eq!(params.len(), 256);
    assert_eq!(params[128..253], [0u8; 125]);

    let modulus = BigUint::from_bytes_be(&params[..128]);
    let exponent = BigUint::from_bytes_be(&params[253..]);
    let public = RsaPublicKey::new(modulus, exponent).unwrap();
    assert_eq!(public.e().to_bytes_be(), vec![1, 0, 1]);

    let aes_plain = [0x5Au8; 16];
    let xor_seed = 0x0102_0304u32.to_le_bytes();
    let enc_aes = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &aes_plain)
        .unwrap();
    let enc_xor = public
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, &xor_seed)
        .unwrap();
    assert!(em.store_client_keys(conn, &enc_aes, &enc_xor));
    assert!(!em.store_client_keys(conn, &[1, 2, 3], &[4, 5, 6]));

    assert_eq!(em.get_and_inc_sc_message_count(conn), 0);
    assert_eq!(em.get_and_inc_sc_message_count(conn), 1);
    assert_eq!(em.get_sc_message_count(conn), 2);
    em.remove_connection_keys(conn);
}
