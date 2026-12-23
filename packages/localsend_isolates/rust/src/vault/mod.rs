//! Private encrypted vault storage helpers (BFV1).

pub mod bfv1;
pub mod stream_server;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use zeroize::Zeroizing;

pub use bfv1::{decrypt_bytes, encrypt_bytes, generate_master_key, Bfv1Reader, Bfv1Writer};
pub use stream_server::VaultStreamServer;

/// Directory paths inside a Backup Fotos vault root.
#[derive(Debug, Clone)]
pub struct VaultPaths {
    pub root: PathBuf,
    pub items_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    pub index_file: PathBuf,
}

impl VaultPaths {
    pub fn new(root: PathBuf) -> Self {
        let items_dir = root.join("items");
        let thumbs_dir = root.join("thumbs");
        let index_file = root.join("index.bfv");
        Self {
            root,
            items_dir,
            thumbs_dir,
            index_file,
        }
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.items_dir)
            .with_context(|| format!("Failed to create {}", self.items_dir.display()))?;
        std::fs::create_dir_all(&self.thumbs_dir)
            .with_context(|| format!("Failed to create {}", self.thumbs_dir.display()))?;
        Ok(())
    }

    pub fn item_path(&self, id: &str) -> PathBuf {
        self.items_dir.join(format!("{id}.bfv"))
    }

    pub fn thumb_path(&self, id: &str) -> PathBuf {
        self.thumbs_dir.join(format!("{id}.bfv"))
    }
}

/// Atomically writes an encrypted BFV1 blob (e.g. thumbnail or index.bfv).
pub fn write_encrypted_blob(path: &Path, master_key: &[u8; 32], plaintext: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let ct = bfv1::encrypt_bytes(master_key, plaintext)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp_path = PathBuf::from(tmp);
    std::fs::write(&tmp_path, &ct)?;
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Reads and decrypts a BFV1 blob into memory.
pub fn read_encrypted_blob(path: &Path, master_key: &[u8; 32]) -> Result<Vec<u8>> {
    let ct = std::fs::read(path)?;
    bfv1::decrypt_bytes(master_key, &ct)
}

/// Parses a 64-character hex master key into a zeroizing `[u8; 32]`.
pub fn parse_master_key_hex(hex_key: &str) -> Result<Zeroizing<[u8; 32]>> {
    let bytes = hex::decode(hex_key.trim()).context("Invalid vault key hex")?;
    if bytes.len() != 32 {
        anyhow::bail!("Vault key must be 32 bytes (64 hex chars), got {}", bytes.len());
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&bytes);
    Ok(key)
}
