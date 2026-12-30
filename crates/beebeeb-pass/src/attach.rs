//! Attachments: 4 MiB chunks encrypted under a random per-attachment key (core `ChunkEncryptor` /
//! `open_chunk`: the AAD binds the attachment id, chunk index and last flag, so a swapped, reordered or
//! truncated chunk fails), sent as octet-stream via [`HttpDriver::request_bytes`]. The key and chunk count
//! live in the item JSON; the server sees ciphertext and sizes only.
use beebeeb_core::chunk_stream::{ChunkEncryptor, ChunkFormat, VERSION_ID_LEN, open_chunk};
use beebeeb_core::kdf::FileKey;
use uuid::Uuid;

use crate::api::{PassTransport, b64, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::sync::SyncClient;

/// The attachment entry stored in the item JSON (mirrors `Item.attachments[]`).
pub use crate::model::Attachment;

/// Plaintext chunk size.
pub const CHUNK_SIZE: usize = 4 * 1024 * 1024;
/// Largest attachment in v1.
pub const MAX_FILE_SIZE: usize = 100 * 1024 * 1024;
/// Per-frame overhead: nonce (12) + GCM tag (16).
const FRAME_OVERHEAD: usize = 28;

fn base(vault_id: &Uuid, item_id: &Uuid) -> String {
    format!("/v1/pass/vaults/{vault_id}/items/{item_id}/attachments")
}

fn crypto<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Encrypt(e.to_string())
}

fn check(status: u16, body: &[u8]) -> Result<(), PassError> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(TransportError::Http {
            status,
            body: String::from_utf8_lossy(body).into_owned(),
        }
        .into())
    }
}

async fn send_json<D: HttpDriver>(
    auth: &AuthSession<D>,
    method: &str,
    path: &str,
    body: Option<String>,
) -> Result<String, PassError> {
    let (status, text) = auth.driver().request(method, path, body).await?;
    check(status, text.as_bytes())?;
    Ok(text)
}

/// Loads the item as the server has it now: the cache can be behind on files another device added or removed.
async fn load_item<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<crate::model::Item, PassError> {
    client.pull(vault_id).await?;
    client
        .cache()
        .get_item(vault_id, item_id)?
        .map(|c| c.item)
        .ok_or_else(|| PassError::Format("unknown item".into()))
}

/// The entry of one attachment: from the cached item, else (added on another device since) from a fresh pull.
async fn load_entry<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<Attachment, PassError> {
    let find =
        |item: crate::model::Item| item.attachments.into_iter().find(|a| a.id == attachment_id);
    let cached = client.cache().get_item(vault_id, item_id)?;
    if let Some(a) = cached.and_then(|c| find(c.item)) {
        return Ok(a);
    }
    find(load_item(client, vault_id, item_id).await?)
        .ok_or_else(|| PassError::Format("unknown attachment".into()))
}

/// Encrypts `bytes` into frames for attachment `id`. Returns `(key, frames)`.
fn seal_all(id: &str, bytes: &[u8]) -> Result<(FileKey, Vec<Vec<u8>>), PassError> {
    let key = FileKey::generate().map_err(crypto)?;
    let frames = seal_frames(FileKey::from_bytes(*key.as_bytes()), id, bytes)?;
    Ok((key, frames))
}

/// Encrypts `bytes` under `key` into frames for attachment `id` (every frame binds the id).
pub(crate) fn seal_frames(key: FileKey, id: &str, bytes: &[u8]) -> Result<Vec<Vec<u8>>, PassError> {
    let mut enc =
        ChunkEncryptor::for_push_with_file_key(key, id, bytes.len() as u64, CHUNK_SIZE as u64)
            .map_err(crypto)?;
    let n = enc.chunk_plan().chunk_count as usize;
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let from = (i * CHUNK_SIZE).min(bytes.len());
        let to = ((i + 1) * CHUNK_SIZE).min(bytes.len());
        frames.push(enc.push_chunk(&bytes[from..to]).map_err(crypto)?.data);
    }
    enc.finish().map_err(crypto)?;
    Ok(frames)
}

/// Opens every frame (in order) of attachment `att` and returns the plaintext. `frame(i)` yields chunk `i`.
pub(crate) fn open_all(att: &Attachment, frames: &[Vec<u8>]) -> Result<Vec<u8>, PassError> {
    let kb: [u8; 32] = unb64(&att.key)?
        .try_into()
        .map_err(|_| PassError::Decrypt)?;
    let key = FileKey::from_bytes(kb);
    let n = att.chunks as usize;
    if n == 0 || frames.len() != n {
        return Err(PassError::Decrypt);
    }
    // Frame 0's nonce is this upload's version id; frame 0 authenticates it, every later frame binds it.
    let vid: [u8; VERSION_ID_LEN] = frames[0]
        .get(..VERSION_ID_LEN)
        .and_then(|s| s.try_into().ok())
        .ok_or(PassError::Decrypt)?;
    let mut out = Vec::with_capacity(att.size as usize);
    for (i, f) in frames.iter().enumerate() {
        let plain = open_chunk(
            &key,
            &att.id,
            &vid,
            i as u32,
            i + 1 == n,
            ChunkFormat::V2,
            f,
        )
        .map_err(|_| PassError::Decrypt)?;
        out.extend_from_slice(&plain);
        if out.len() as u64 > att.size {
            return Err(PassError::Decrypt);
        }
    }
    if out.len() as u64 != att.size {
        return Err(PassError::Decrypt);
    }
    Ok(out)
}

/// The item's save gave `e`. True when the server has the entry all the same: only the answer got lost. Otherwise
/// the blob may go, except when nobody can tell now: then this is the error, and the file stays in place.
async fn saved_anyway<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
    e: &PassError,
) -> Result<bool, PassError> {
    // Closed by a lock before it was sent: the item does not have the file, so the blob may go.
    if matches!(e, PassError::Transport(TransportError::Network(why)) if why == "locked") {
        return Ok(false);
    }
    let unclear = matches!(
        e,
        PassError::Transport(
            TransportError::Network(_)
                | TransportError::Http {
                    status: 408 | 500..,
                    ..
                }
        )
    );
    if !unclear {
        return Ok(false);
    }
    client.pull(vault_id).await?;
    let now = client.cache().get_item(vault_id, item_id)?;
    Ok(now.is_some_and(|c| c.item.attachments.iter().any(|a| a.id == attachment_id)))
}

/// Encrypts and uploads `bytes`, then saves the item with the new attachment entry.
/// `on_progress(done_chunks, total_chunks)` is called after each chunk.
#[allow(clippy::too_many_arguments)] // public API, flat args are the call-site contract
pub async fn attach_upload<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    name: &str,
    mime: &str,
    bytes: &[u8],
    on_progress: &mut dyn FnMut(u32, u32),
) -> Result<Attachment, PassError> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(PassError::Limit(format!(
            "attachments can be at most {} MB in this version",
            MAX_FILE_SIZE / (1024 * 1024)
        )));
    }
    let mut item = load_item(client, vault_id, item_id).await?;
    let id = Uuid::new_v4().to_string();
    let (key, frames) = seal_all(&id, bytes)?;
    let total = frames.len() as u32;
    let entry = Attachment {
        id: id.clone(),
        name: name.to_string(),
        mime: mime.to_string(),
        size: bytes.len() as u64,
        chunks: total,
        key: b64(key.as_bytes()),
    };

    let root = base(vault_id, item_id);
    let init = serde_json::json!({"attachment_id": id, "size": frames.iter().map(|f| f.len() as u64).sum::<u64>(), "chunks": total});
    send_json(auth, "POST", &root, Some(init.to_string())).await?;

    let uploaded: Result<(), PassError> = async {
        for (i, f) in frames.iter().enumerate() {
            let (st, body) = auth
                .driver()
                .request_bytes(
                    "PUT",
                    &format!("{root}/{id}/chunks/{i}"),
                    Some(f.clone()),
                    None,
                )
                .await?;
            check(st, &body)?;
            on_progress(i as u32 + 1, total);
        }
        send_json(auth, "POST", &format!("{root}/{id}/complete"), None).await?;
        Ok(())
    }
    .await;
    let saved = match uploaded {
        Ok(()) => {
            item.attachments.push(entry.clone());
            client.save_item(vault_id, item_id, item).await.map(|_| ())
        }
        Err(e) => {
            let _ = send_json(auth, "DELETE", &format!("{root}/{id}"), None).await;
            return Err(e);
        }
    };
    if let Err(e) = saved {
        match saved_anyway(client, vault_id, item_id, &id, &e).await {
            Ok(true) => return Ok(entry),
            Ok(false) => {}
            Err(_) => return Err(e),
        }
        // Do not leave an orphan blob (and its quota) behind.
        let _ = send_json(auth, "DELETE", &format!("{root}/{id}"), None).await;
        return Err(e);
    }
    Ok(entry)
}

pub async fn attach_download<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<Vec<u8>, PassError> {
    let att = load_entry(client, vault_id, item_id, attachment_id).await?;
    if att.size as usize > MAX_FILE_SIZE || att.chunks as usize > MAX_FILE_SIZE / CHUNK_SIZE + 1 {
        return Err(PassError::Decrypt);
    }
    let root = base(vault_id, item_id);
    let mut frames = Vec::with_capacity(att.chunks as usize);
    for i in 0..att.chunks {
        let (st, body) = auth
            .driver()
            .request_bytes(
                "GET",
                &format!("{root}/{attachment_id}/chunks/{i}"),
                None,
                None,
            )
            .await?;
        check(st, &body)?;
        if body.len() > CHUNK_SIZE + FRAME_OVERHEAD {
            return Err(PassError::Decrypt);
        }
        frames.push(body);
    }
    open_all(&att, &frames)
}

/// Removes the entry from the item (saved first, so no item points at a missing blob), then the blob.
pub async fn attach_delete<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<(), PassError> {
    let mut item = load_item(client, vault_id, item_id).await?;
    let before = item.attachments.len();
    item.attachments.retain(|a| a.id != attachment_id);
    if item.attachments.len() != before {
        client.save_item(vault_id, item_id, item).await?;
    }
    let path = format!("{}/{attachment_id}", base(vault_id, item_id));
    match send_json(auth, "DELETE", &path, None).await {
        // Already gone on the server: the goal is met.
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        r => r.map(|_| ()),
    }
}

fn too_big() -> PassError {
    PassError::Limit(format!(
        "attachments can be at most {} MB in this version",
        MAX_FILE_SIZE / (1024 * 1024)
    ))
}

/// Encrypts and uploads `bytes` through the client's transport, then saves the item with the new entry.
pub async fn upload<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    name: &str,
    mime: &str,
    bytes: &[u8],
    on_progress: &mut dyn FnMut(u32, u32),
) -> Result<Attachment, PassError> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(too_big());
    }
    let mut item = load_item(client, vault_id, item_id).await?;
    let id = Uuid::new_v4().to_string();
    let (key, frames) = seal_all(&id, bytes)?;
    let total = frames.len() as u32;
    let entry = Attachment {
        id: id.clone(),
        name: name.to_string(),
        mime: mime.to_string(),
        size: bytes.len() as u64,
        chunks: total,
        key: b64(key.as_bytes()),
    };
    let stored: u64 = frames.iter().map(|f| f.len() as u64).sum();
    client
        .transport()
        .attachment_create(vault_id, item_id, &id, stored, total)
        .await?;
    let uploaded: Result<(), PassError> = async {
        for (i, f) in frames.iter().enumerate() {
            client
                .transport()
                .attachment_put_chunk(vault_id, item_id, &id, i as u32, f)
                .await?;
            on_progress(i as u32 + 1, total);
        }
        client
            .transport()
            .attachment_complete(vault_id, item_id, &id)
            .await?;
        Ok(())
    }
    .await;
    let saved = match uploaded {
        Ok(()) => {
            item.attachments.push(entry.clone());
            client.save_item(vault_id, item_id, item).await.map(|_| ())
        }
        Err(e) => {
            let _ = client
                .transport()
                .attachment_delete(vault_id, item_id, &id)
                .await;
            return Err(e);
        }
    };
    if let Err(e) = saved {
        match saved_anyway(client, vault_id, item_id, &id, &e).await {
            Ok(true) => return Ok(entry),
            Ok(false) => {}
            Err(_) => return Err(e),
        }
        let _ = client
            .transport()
            .attachment_delete(vault_id, item_id, &id)
            .await;
        return Err(e);
    }
    Ok(entry)
}

/// Fetches, checks and decrypts attachment `attachment_id` through the client's transport.
pub async fn download<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<Vec<u8>, PassError> {
    let att = load_entry(client, vault_id, item_id, attachment_id).await?;
    if att.size as usize > MAX_FILE_SIZE || att.chunks as usize > MAX_FILE_SIZE / CHUNK_SIZE + 1 {
        return Err(PassError::Decrypt);
    }
    let mut frames = Vec::with_capacity(att.chunks as usize);
    for i in 0..att.chunks {
        let body = client
            .transport()
            .attachment_get_chunk(vault_id, item_id, attachment_id, i)
            .await?;
        if body.len() > CHUNK_SIZE + FRAME_OVERHEAD {
            return Err(PassError::Decrypt);
        }
        frames.push(body);
    }
    open_all(&att, &frames)
}

/// Removes the entry from the item (saved first, so no item points at a missing blob), then the blob.
pub async fn remove<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<(), PassError> {
    let mut item = load_item(client, vault_id, item_id).await?;
    let before = item.attachments.len();
    item.attachments.retain(|a| a.id != attachment_id);
    if item.attachments.len() != before {
        client.save_item(vault_id, item_id, item).await?;
    }
    client
        .transport()
        .attachment_delete(vault_id, item_id, attachment_id)
        .await?;
    Ok(())
}

/// The stored frames of `att`, as they are.
pub(crate) async fn read_frames<S: PassTransport>(
    from: &S,
    from_at: (&Uuid, &Uuid),
    att: &Attachment,
) -> Result<Vec<Vec<u8>>, PassError> {
    if att.size as usize > MAX_FILE_SIZE || att.chunks as usize > MAX_FILE_SIZE / CHUNK_SIZE + 1 {
        return Err(too_big());
    }
    let mut frames = Vec::with_capacity(att.chunks as usize);
    for i in 0..att.chunks {
        let f = from
            .attachment_get_chunk(from_at.0, from_at.1, &att.id, i)
            .await?;
        if f.len() > CHUNK_SIZE + FRAME_OVERHEAD {
            return Err(PassError::Decrypt);
        }
        frames.push(f);
    }
    Ok(frames)
}

/// Writes stored frames to a transport as the blob of `att`, byte for byte (no key needed).
pub(crate) async fn write_frames<D: PassTransport>(
    to: &D,
    to_at: (&Uuid, &Uuid),
    att: &Attachment,
    frames: &[Vec<u8>],
) -> Result<(), PassError> {
    let stored: u64 = frames.iter().map(|f| f.len() as u64).sum();
    to.attachment_create(to_at.0, to_at.1, &att.id, stored, att.chunks)
        .await?;
    let r: Result<(), PassError> = async {
        for (i, f) in frames.iter().enumerate() {
            to.attachment_put_chunk(to_at.0, to_at.1, &att.id, i as u32, f)
                .await?;
        }
        to.attachment_complete(to_at.0, to_at.1, &att.id).await?;
        Ok(())
    }
    .await;
    if let Err(e) = r {
        let _ = to.attachment_delete(to_at.0, to_at.1, &att.id).await;
        return Err(e);
    }
    Ok(())
}

/// Copies the stored frames of `att` from one transport to another, byte for byte (no key needed).
pub async fn copy_frames<S: PassTransport, D: PassTransport>(
    from: &S,
    from_at: (&Uuid, &Uuid),
    to: &D,
    to_at: (&Uuid, &Uuid),
    att: &Attachment,
) -> Result<(), PassError> {
    let frames = read_frames(from, from_at, att).await?;
    write_frames(to, to_at, att, &frames).await
}

/// `GET /v1/pass/usage`: `(used_bytes, quota_bytes)`.
pub async fn usage<D: HttpDriver>(auth: &AuthSession<D>) -> Result<(u64, u64), PassError> {
    let text = send_json(auth, "GET", "/v1/pass/usage", None).await?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| crate::error::json_err(&e))?;
    let pick = |ks: &[&str]| ks.iter().find_map(|k| v.get(*k).and_then(|x| x.as_u64()));
    match (
        pick(&["used_bytes", "used"]),
        pick(&["quota_bytes", "quota", "limit"]),
    ) {
        (Some(u), Some(q)) => Ok((u, q)),
        _ => Err(PassError::Format("bad usage response".into())),
    }
}
