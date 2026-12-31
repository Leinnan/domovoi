//! Signed asset URLs: the token each one carries, and why one could not be made.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::path::Path;

pub type HmacSha256 = hmac::Hmac<Sha256>;

/// A failed call about attachments, written as its tagged error.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "_tag")]
pub enum Failure {
    /// The key upload URLs are signed with could not be read or made (`AttachmentUploadSigningKeyError`).
    #[error("the attachment upload signing key could not be loaded: {cause}")]
    #[serde(rename = "AttachmentUploadSigningKeyError")]
    SigningKey { cause: String },

    /// No URL was made for an attachment. t3code has no error of this name:
    /// its `assets.createUrl` fails with one of `AssetAccessError`.
    #[error("{message}")]
    #[serde(rename = "AssetUrlError")]
    AssetUrl { message: String },

    #[error("{message}")]
    #[serde(rename = "PersistChatAttachmentsError")]
    Persist { message: String },
}

pub fn signing_key(userdata: &Path) -> std::io::Result<Vec<u8>> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::const_mutex(());
    let _guard = LOCK.lock();
    let path = userdata.join("attachment-signing-key");
    match std::fs::read(&path) {
        Ok(k) if k.len() >= 32 => Ok(k),
        _ => {
            let key = crate::util::random_bytes::<32>().to_vec();
            // Whoever reads it can sign upload and asset URLs.
            std::io::Write::write_all(&mut crate::util::create_private(&path, false)?, &key)?;
            Ok(key)
        }
    }
}

pub fn sign(key: &[u8], payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("any key length");
    mac.update(payload.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

pub fn sign_asset_claims(userdata: &Path, claims: &impl Serialize) -> std::io::Result<String> {
    let key = signing_key(userdata)?;
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?);
    Ok(format!("{payload}.{}", sign(&key, &payload)))
}

pub fn verify_asset_claims<T: serde::de::DeserializeOwned>(
    userdata: &Path,
    token: &str,
) -> Option<T> {
    let (payload, signature) = token.split_once('.')?;
    let key = std::fs::read(userdata.join("attachment-signing-key")).ok()?;
    let mut mac = HmacSha256::new_from_slice(&key).ok()?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?)
        .ok()?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}
