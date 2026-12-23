//! Flutter Rust Bridge API for the Backup Fotos encrypted vault (BFV1).

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Result;
use zeroize::Zeroizing;

use crate::vault::{
    generate_master_key, parse_master_key_hex, read_encrypted_blob, write_encrypted_blob,
    Bfv1Reader, VaultPaths, VaultStreamServer,
};

static STREAM_SERVER: Mutex<Option<VaultStreamServer>> = Mutex::new(None);

/// Generates a new random 256-bit vault master key encoded as 64 lowercase hex chars.
/// Store the returned value strictly inside OS secure storage (DPAPI / Android Keystore).
#[flutter_rust_bridge::frb(sync)]
pub fn vault_generate_master_key_hex() -> String {
    let key = Zeroizing::new(generate_master_key());
    hex::encode(&*key)
}

/// Ensures the vault directory structure (`items/`, `thumbs/`) exists.
pub async fn vault_init_dirs(vault_root: String) -> Result<()> {
    let paths = VaultPaths::new(PathBuf::from(vault_root));
    tokio::task::spawn_blocking(move || paths.ensure_dirs()).await??;
    Ok(())
}

/// Reads and decrypts the vault manifest `index.bfv` (returns `None` if it does not exist yet).
pub async fn vault_read_index(vault_root: String, master_key_hex: String) -> Result<Option<String>> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let index_path = VaultPaths::new(PathBuf::from(vault_root)).index_file;
    tokio::task::spawn_blocking(move || {
        if !index_path.exists() {
            return Ok(None);
        }
        let plain = read_encrypted_blob(&index_path, &key)?;
        let s = String::from_utf8(plain)?;
        Ok(Some(s))
    })
    .await?
}

/// Encrypts and atomically saves the vault manifest `index.bfv`.
pub async fn vault_write_index(
    vault_root: String,
    master_key_hex: String,
    json_content: String,
) -> Result<()> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let index_path = VaultPaths::new(PathBuf::from(vault_root)).index_file;
    tokio::task::spawn_blocking(move || {
        write_encrypted_blob(&index_path, &key, json_content.as_bytes())
    })
    .await??;
    Ok(())
}

/// Encrypts and saves a thumbnail image (bytes) into `thumbs/<item_id>.bfv`.
pub async fn vault_write_thumbnail(
    vault_root: String,
    master_key_hex: String,
    item_id: String,
    thumb_bytes: Vec<u8>,
) -> Result<()> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let path = VaultPaths::new(PathBuf::from(vault_root)).thumb_path(&item_id);
    tokio::task::spawn_blocking(move || write_encrypted_blob(&path, &key, &thumb_bytes)).await??;
    Ok(())
}

/// Reads and decrypts a thumbnail into memory (`None` if missing).
pub async fn vault_read_thumbnail(
    vault_root: String,
    master_key_hex: String,
    item_id: String,
) -> Result<Option<Vec<u8>>> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let path = VaultPaths::new(PathBuf::from(vault_root)).thumb_path(&item_id);
    tokio::task::spawn_blocking(move || {
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(read_encrypted_blob(&path, &key)?))
    })
    .await?
}

/// Reads and decrypts an entire vault item into memory (used for photo viewing).
pub async fn vault_read_item_bytes(
    vault_root: String,
    master_key_hex: String,
    item_id: String,
) -> Result<Vec<u8>> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let path = VaultPaths::new(PathBuf::from(vault_root)).item_path(&item_id);
    tokio::task::spawn_blocking(move || {
        let mut reader = Bfv1Reader::open(&path, &key)?;
        reader.read_all()
    })
    .await?
}

/// Encrypts an existing plaintext byte buffer directly into `items/<item_id>.bfv`.
/// Useful for importing local media into the vault without keeping plaintext copies.
pub async fn vault_write_item_bytes(
    vault_root: String,
    master_key_hex: String,
    item_id: String,
    data: Vec<u8>,
) -> Result<()> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let path = VaultPaths::new(PathBuf::from(vault_root)).item_path(&item_id);
    tokio::task::spawn_blocking(move || write_encrypted_blob(&path, &key, &data)).await??;
    Ok(())
}

/// Deletes an encrypted vault item and its thumbnail (if present).
pub async fn vault_delete_item(vault_root: String, item_id: String) -> Result<()> {
    let paths = VaultPaths::new(PathBuf::from(vault_root));
    tokio::task::spawn_blocking(move || {
        let item_path = paths.item_path(&item_id);
        if item_path.exists() {
            std::fs::remove_file(&item_path)?;
        }
        let thumb_path = paths.thumb_path(&item_id);
        if thumb_path.exists() {
            let _ = std::fs::remove_file(&thumb_path);
        }
        Ok(())
    })
    .await?
}

/// Starts (or restarts) the authenticated localhost HTTP Range streaming server
/// for private MP4 video playback, returning a URL for `item_id`.
/// Plaintext is never written to disk; only overlapping BFV1 chunks are decrypted.
pub async fn vault_get_stream_url(
    vault_root: String,
    master_key_hex: String,
    item_id: String,
    mime_type: String,
) -> Result<String> {
    let key = parse_master_key_hex(&master_key_hex)?;
    let items_dir = VaultPaths::new(PathBuf::from(vault_root)).items_dir;

    {
        let guard = STREAM_SERVER
            .lock()
            .map_err(|_| anyhow::anyhow!("Stream server lock poisoned"))?;
        if let Some(server) = guard.as_ref() {
            return Ok(server.stream_url(&item_id, &mime_type));
        }
    }

    let server = VaultStreamServer::start(items_dir, *key).await?;
    let url = server.stream_url(&item_id, &mime_type);
    let mut guard = STREAM_SERVER
        .lock()
        .map_err(|_| anyhow::anyhow!("Stream server lock poisoned"))?;
    *guard = Some(server);
    Ok(url)
}

/// Stops the localhost video streaming server (call when locking the vault).
pub async fn vault_stop_stream_server() -> Result<()> {
    let mut guard = STREAM_SERVER
        .lock()
        .map_err(|_| anyhow::anyhow!("Stream server lock poisoned"))?;
    if let Some(mut server) = guard.take() {
        server.stop();
    }
    Ok(())
}
