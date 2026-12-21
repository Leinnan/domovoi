//! End-to-end encryption for APNs `mutable-content` alert payloads.
//!
//! Scheme (`v = 1`), matching Apple CryptoKit in `PushCrypto.swift`:
//! - Recipient public key: uncompressed P-256 point (65 bytes, `0x04 || X || Y`),
//!   base64url-encoded without padding.
//! - Ephemeral P-256 ECDH key agreement produces a 32-byte raw shared secret.
//! - HKDF-SHA256 with a random 16-byte `salt` and info `"domovoi-apns-e2ee-v1"`
//!   derives 28 bytes: `okm[0..16]` is the AES-128-GCM key, `okm[16..28]` is the
//!   12-byte GCM nonce.
//! - Plaintext JSON is sealed with AES-128-GCM (empty AAD), producing
//!   `ciphertext || tag` (16-byte tag), base64url-encoded without padding.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "APNs encrypted envelope JSON"
)]

use base64::Engine;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

const INFO: &[u8] = b"domovoi-apns-e2ee-v1";
const KEY_LEN: usize = 16;
const NONCE_LEN: usize = 12;

struct OkmLen(usize);

impl hkdf::KeyType for OkmLen {
    fn len(&self) -> usize {
        self.0
    }
}

fn b64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn b64_decode(text: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|e| format!("invalid base64url: {e}"))
}

/// Validates a base64url-encoded uncompressed P-256 public key (65 bytes, `0x04…`).
pub fn valid_public_key(key_b64: &str) -> bool {
    b64_decode(key_b64).is_ok_and(|bytes| bytes.len() == 65 && bytes[0] == 0x04)
}

/// Encrypts `plaintext` for `recipient_pub_b64` and returns the JSON envelope
/// placed under `"enc"` in the APNs payload.
pub fn encrypt(recipient_pub_b64: &str, plaintext: &[u8]) -> Result<Value, String> {
    let recipient_bytes = b64_decode(recipient_pub_b64)?;
    if recipient_bytes.len() != 65 || recipient_bytes[0] != 0x04 {
        return Err("E2EE push public key must be a 65-byte uncompressed P-256 point".into());
    }
    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    rng.fill(&mut salt)
        .map_err(|_| "failed generating salt".to_owned())?;

    let ephemeral = EphemeralPrivateKey::generate(&ECDH_P256, &rng)
        .map_err(|_| "failed generating ephemeral key".to_owned())?;
    let epk_bytes = ephemeral
        .compute_public_key()
        .map_err(|_| "failed computing ephemeral public key".to_owned())?;
    let peer_key = UnparsedPublicKey::new(&ECDH_P256, &recipient_bytes);
    let shared = agree_ephemeral(ephemeral, &peer_key, |secret| secret.to_vec())
        .map_err(|_| "ECDH agreement failed".to_owned())?;

    let (key_bytes, nonce_bytes) = derive_key_and_nonce(&salt, &shared)?;
    let unbound = UnboundKey::new(&AES_128_GCM, &key_bytes)
        .map_err(|_| "invalid AES-128-GCM key".to_owned())?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "AES-GCM encryption failed".to_owned())?;

    Ok(json!({
        "v": 1,
        "epk": b64_encode(epk_bytes.as_ref()),
        "salt": b64_encode(&salt),
        "ct": b64_encode(&in_out),
    }))
}

fn derive_key_and_nonce(
    salt: &[u8],
    shared_secret: &[u8],
) -> Result<([u8; KEY_LEN], [u8; NONCE_LEN]), String> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(shared_secret);
    let okm = prk
        .expand(&[INFO], OkmLen(KEY_LEN + NONCE_LEN))
        .map_err(|_| "HKDF expand failed".to_owned())?;
    let mut buf = [0u8; KEY_LEN + NONCE_LEN];
    okm.fill(&mut buf)
        .map_err(|_| "HKDF fill failed".to_owned())?;
    let mut key = [0u8; KEY_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    key.copy_from_slice(&buf[..KEY_LEN]);
    nonce.copy_from_slice(&buf[KEY_LEN..]);
    Ok((key, nonce))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decrypt(recipient: EphemeralPrivateKey, envelope: &Value) -> Result<Vec<u8>, String> {
        let epk = b64_decode(envelope["epk"].as_str().ok_or("missing epk")?)?;
        let salt = b64_decode(envelope["salt"].as_str().ok_or("missing salt")?)?;
        let mut ct = b64_decode(envelope["ct"].as_str().ok_or("missing ct")?)?;
        let peer = UnparsedPublicKey::new(&ECDH_P256, &epk);
        let shared = agree_ephemeral(recipient, &peer, |s| s.to_vec())
            .map_err(|_| "ECDH failed".to_owned())?;
        let (key_bytes, nonce_bytes) = derive_key_and_nonce(&salt, &shared)?;
        let unbound =
            UnboundKey::new(&AES_128_GCM, &key_bytes).map_err(|_| "invalid key".to_owned())?;
        let key = LessSafeKey::new(unbound);
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let plain = key
            .open_in_place(nonce, Aad::empty(), &mut ct)
            .map_err(|_| "decrypt failed".to_owned())?;
        Ok(plain.to_vec())
    }

    #[test]
    fn round_trips_and_rejects_bad_keys() {
        let rng = SystemRandom::new();
        let recipient = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let pub_bytes = recipient.compute_public_key().unwrap();
        let pub_b64 = b64_encode(pub_bytes.as_ref());
        assert!(valid_public_key(&pub_b64));
        assert!(!valid_public_key("not-a-key"));

        let message = json!({
            "title": "Secret refactor",
            "body": "Needs your approval",
            "threadId": "t1",
            "command": "rm -rf target",
        })
        .to_string();
        let env = encrypt(&pub_b64, message.as_bytes()).unwrap();
        assert_eq!(env["v"], 1);
        assert!(!env.to_string().contains("Secret refactor"));
        assert!(!env.to_string().contains("rm -rf"));

        let decrypted = decrypt(recipient, &env).unwrap();
        assert_eq!(String::from_utf8(decrypted).unwrap(), message);
    }

    #[test]
    fn encrypt_rejects_invalid_recipient_key() {
        assert!(encrypt(&b64_encode(&[0u8; 32]), b"hi").is_err());
        assert!(encrypt(&b64_encode(&[0x02; 65]), b"hi").is_err());
    }
}
