//! Images inside a tool call's result (an MCP tool's `{type: "image", data,
//! mimeType}` parts), served by a signed URL (`tool-output-image`): the
//! clients load the preview independently of the tool row. An item written
//! now holds no bytes: they are in the image store (`crate::blobs`), and the
//! part names them (`blob`); an older item's are moved there when first asked for.

use crate::{attachments, blobs, store::Store, util::sha256_hex};
use base64::Engine;
use domovoi_model::typed::{AssetCreateUrlResult, TurnItem};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const ROUTE_PREFIX: &str = "/api/assets/tool-image";
const KIND: &str = "tool-output-image-v1";
/// The largest image served (decoded).
const MAX_BYTES: usize = 20 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    kind: String,
    thread_id: String,
    item_id: String,
    index: usize,
    digest: String,
    expires_at: i64,
}

/// The `index`th image in a tool call's result: its type and bytes, read
/// from the image store (`crate::blobs`) when the item was written with the
/// image moved there, else decoded from the item.
#[expect(
    clippy::disallowed_types,
    reason = "a tool's result is whatever shape the tool defines (MCP `CallToolResult` here)"
)]
fn image_of(userdata: &Path, item: &TurnItem, index: usize) -> Option<(&'static str, Vec<u8>)> {
    let part = item.image_parts().nth(index)?;
    if let Some(sha) = part.get("blob").and_then(serde_json::Value::as_str) {
        let (path, mime) = blobs::find(userdata, sha)?;
        return Some((mime, std::fs::read(path).ok()?));
    }
    let mime = blobs::web_mime(part.get("mimeType").and_then(|m| m.as_str())?)?;
    let data = part.get("data")?.as_str()?.trim();
    if data.len() / 4 * 3 > MAX_BYTES {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    (bytes.len() <= MAX_BYTES).then_some((mime, bytes))
}

/// The `index`th image of a tool call's result as a blob: where the item
/// names one, that; for an item written before images were moved out, its
/// bytes stored now.
#[expect(
    clippy::disallowed_types,
    reason = "a tool's result is whatever shape the tool defines (MCP `CallToolResult` here)"
)]
fn blob_of(userdata: &Path, item: &TurnItem, index: usize) -> Option<blobs::Blob> {
    let part = item.image_parts().nth(index)?;
    if let Some(blob) = part
        .get("blob")
        .and_then(serde_json::Value::as_str)
        .and_then(|sha| blobs::get(userdata, sha))
    {
        return Some(blob);
    }
    let (mime, bytes) = image_of(userdata, item, index)?;
    blobs::put(userdata, &bytes, mime).ok()
}

fn load(
    userdata: &Path,
    store: &Store,
    thread_id: &str,
    item_id: &str,
    index: usize,
) -> Option<(&'static str, Vec<u8>)> {
    let item = store.record::<TurnItem>(thread_id, item_id).ok()??;
    image_of(userdata, &item, index)
}

/// A URL for the `index`th image in item `item_id`'s result, or why there is
/// none: the image store's (`crate::blobs`), with a thumbnail and the
/// image's size. Reads the database and may decode and write the image: run
/// it off the async threads.
pub fn issue(
    userdata: &Path,
    store: &Store,
    thread_id: &str,
    item_id: &str,
    index: usize,
) -> Result<AssetCreateUrlResult, attachments::Failure> {
    let err = |message: &str| attachments::Failure::AssetUrl {
        message: message.to_owned(),
    };
    let item = store
        .record::<TurnItem>(thread_id, item_id)
        .ok()
        .flatten()
        .ok_or_else(|| err("Tool output image was not found."))?;
    let blob =
        blob_of(userdata, &item, index).ok_or_else(|| err("Tool output image was not found."))?;
    blobs::asset(userdata, &blob, None, None).map_err(|_| err("Could not sign the URL."))
}

/// The image behind a URL an earlier build handed out, while it is valid and unchanged.
pub fn read(userdata: &Path, store: &Store, token: &str) -> Option<(&'static str, Vec<u8>)> {
    let claims: Claims = attachments::verify_asset_claims(userdata, token)?;
    if claims.kind != KIND || claims.expires_at <= crate::time_fmt::now_millis() {
        return None;
    }
    let (mime, bytes) = load(
        userdata,
        store,
        &claims.thread_id,
        &claims.item_id,
        claims.index,
    )?;
    (sha256_hex(&bytes) == claims.digest).then_some((mime, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_nth_image_part_is_decoded() {
        let item: TurnItem = serde_json::from_value(json!({
            "type": "dynamic_tool", "id": "i", "threadId": "t", "runId": null, "nodeId": null, "providerThreadId": null, "providerTurnId": null,
            "nativeItemRef": null, "parentItemId": null, "ordinal": 1, "status": "completed", "title": null, "startedAt": null,
            "completedAt": null, "updatedAt": "2026-01-01T00:00:00.000Z", "toolName": "mcp__cua__js", "input": {},
            "output": { "content": [{ "type": "text", "text": "x" }, { "type": "image", "mimeType": "image/png", "data": "aGk=" }, { "type": "image", "mimeType": "image/svg+xml", "data": "aGk=" }] },
        }))
        .expect("a tool item");
        let u = std::env::temp_dir();
        assert_eq!(image_of(&u, &item, 0), Some(("image/png", b"hi".to_vec())));
        assert_eq!(image_of(&u, &item, 1), None, "only raster types are served");
        assert_eq!(image_of(&u, &item, 2), None);
    }
}
