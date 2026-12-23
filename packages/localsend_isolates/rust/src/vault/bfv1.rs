//! BFV1 — Backup Fotos Vault v1 chunked AEAD format.
//!
//! Format layout:
//! ```text
//! Header (64 bytes, authenticated as part of every chunk's AAD):
//!   [0..4]   magic          = b"BFV1"
//!   [4..6]   version        = u16 LE (1)
//!   [6..8]   algorithm      = u16 LE (1 = AES-256-GCM)
//!   [8..12]  chunk_size     = u32 LE (default: 262_144 = 256 KiB)
//!   [12..20] plaintext_size = u64 LE (exact original file size)
//!   [20..44] file_salt      = 24 random bytes (unique per file)
//!   [44..64] reserved       = 20 zero bytes
//!
//! Body:
//!   For each chunk i in 0..num_chunks:
//!     ciphertext (plain_len bytes) || gcm_tag (16 bytes)
//! ```
//!
//! Security properties:
//! - Per-file 256-bit key derived with HKDF-SHA256(master_key, file_salt, "bfv1-file-key-aes256gcm").
//! - Per-chunk 96-bit nonce = file_salt[0..4] || chunk_index (u64 LE).
//! - Per-chunk AAD = header[0..64] || chunk_index (u64 LE) || is_final (u8).
//! - O(1) random-access seek: disk_offset(i) = 64 + i * (chunk_size + 16).

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{bail, Context, Result};
use hkdf::Hkdf;
use rand::Rng;
use sha2::Sha256;
use zeroize::Zeroizing;

pub const BFV1_MAGIC: &[u8; 4] = b"BFV1";
pub const BFV1_VERSION: u16 = 1;
pub const BFV1_ALG_AES256GCM: u16 = 1;
pub const BFV1_HEADER_SIZE: usize = 64;
pub const BFV1_TAG_SIZE: usize = 16;
pub const BFV1_SALT_SIZE: usize = 24;
pub const DEFAULT_CHUNK_SIZE: u32 = 256 * 1024; // 256 KiB

const HKDF_INFO: &[u8] = b"bfv1-file-key-aes256gcm";

/// Parsed BFV1 file header.
#[derive(Debug, Clone)]
pub struct Bfv1Header {
    pub raw: [u8; BFV1_HEADER_SIZE],
    pub version: u16,
    pub algorithm: u16,
    pub chunk_size: u32,
    pub plaintext_size: u64,
    pub file_salt: [u8; BFV1_SALT_SIZE],
}

impl Bfv1Header {
    pub fn new(plaintext_size: u64, chunk_size: u32, file_salt: [u8; BFV1_SALT_SIZE]) -> Self {
        let mut raw = [0u8; BFV1_HEADER_SIZE];
        raw[0..4].copy_from_slice(BFV1_MAGIC);
        raw[4..6].copy_from_slice(&BFV1_VERSION.to_le_bytes());
        raw[6..8].copy_from_slice(&BFV1_ALG_AES256GCM.to_le_bytes());
        raw[8..12].copy_from_slice(&chunk_size.to_le_bytes());
        raw[12..20].copy_from_slice(&plaintext_size.to_le_bytes());
        raw[20..44].copy_from_slice(&file_salt);
        Self {
            raw,
            version: BFV1_VERSION,
            algorithm: BFV1_ALG_AES256GCM,
            chunk_size,
            plaintext_size,
            file_salt,
        }
    }

    pub fn parse(raw: [u8; BFV1_HEADER_SIZE]) -> Result<Self> {
        if &raw[0..4] != BFV1_MAGIC {
            bail!("Invalid BFV1 magic bytes");
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != BFV1_VERSION {
            bail!("Unsupported BFV1 version: {version}");
        }
        let algorithm = u16::from_le_bytes([raw[6], raw[7]]);
        if algorithm != BFV1_ALG_AES256GCM {
            bail!("Unsupported BFV1 algorithm: {algorithm}");
        }
        let chunk_size = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        if chunk_size == 0 || chunk_size > 16 * 1024 * 1024 {
            bail!("Invalid BFV1 chunk size: {chunk_size}");
        }
        let plaintext_size = u64::from_le_bytes(raw[12..20].try_into().unwrap());
        let mut file_salt = [0u8; BFV1_SALT_SIZE];
        file_salt.copy_from_slice(&raw[20..44]);
        Ok(Self {
            raw,
            version,
            algorithm,
            chunk_size,
            plaintext_size,
            file_salt,
        })
    }

    pub fn num_chunks(&self) -> u64 {
        if self.plaintext_size == 0 {
            return 0;
        }
        self.plaintext_size.div_ceil(self.chunk_size as u64)
    }

    pub fn chunk_disk_offset(&self, chunk_index: u64) -> u64 {
        let encrypted_stride = self.chunk_size as u64 + BFV1_TAG_SIZE as u64;
        BFV1_HEADER_SIZE as u64 + chunk_index * encrypted_stride
    }

    pub fn expected_chunk_plain_len(&self, chunk_index: u64) -> usize {
        let start = chunk_index * self.chunk_size as u64;
        let remaining = self.plaintext_size.saturating_sub(start);
        remaining.min(self.chunk_size as u64) as usize
    }

    pub fn expected_file_size(&self) -> u64 {
        let chunks = self.num_chunks();
        BFV1_HEADER_SIZE as u64 + self.plaintext_size + chunks * BFV1_TAG_SIZE as u64
    }
}

fn derive_file_cipher(master_key: &[u8; 32], file_salt: &[u8; BFV1_SALT_SIZE]) -> Result<Aes256Gcm> {
    let hk = Hkdf::<Sha256>::new(Some(file_salt), master_key);
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(HKDF_INFO, &mut *okm)
        .map_err(|_| anyhow::anyhow!("HKDF expand failed"))?;
    Aes256Gcm::new_from_slice(&*okm).map_err(|_| anyhow::anyhow!("Invalid AES-256-GCM key"))
}

fn chunk_nonce(file_salt: &[u8; BFV1_SALT_SIZE], chunk_index: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[0..4].copy_from_slice(&file_salt[0..4]);
    nonce[4..12].copy_from_slice(&chunk_index.to_le_bytes());
    nonce
}

fn chunk_aad(header: &Bfv1Header, chunk_index: u64, is_final: bool) -> [u8; BFV1_HEADER_SIZE + 9] {
    let mut aad = [0u8; BFV1_HEADER_SIZE + 9];
    aad[0..BFV1_HEADER_SIZE].copy_from_slice(&header.raw);
    aad[BFV1_HEADER_SIZE..BFV1_HEADER_SIZE + 8].copy_from_slice(&chunk_index.to_le_bytes());
    aad[BFV1_HEADER_SIZE + 8] = if is_final { 1 } else { 0 };
    aad
}

/// Generate a cryptographically secure random 256-bit master key.
pub fn generate_master_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    key
}

fn random_file_salt() -> [u8; BFV1_SALT_SIZE] {
    let mut salt = [0u8; BFV1_SALT_SIZE];
    rand::rng().fill_bytes(&mut salt);
    salt
}

/// Encrypts an in-memory buffer into BFV1 bytes (for thumbnails, index, etc.).
pub fn encrypt_bytes(master_key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>> {
    let file_salt = random_file_salt();
    let header = Bfv1Header::new(plaintext.len() as u64, DEFAULT_CHUNK_SIZE, file_salt);
    let cipher = derive_file_cipher(master_key, &file_salt)?;

    let mut out = Vec::with_capacity(header.expected_file_size() as usize);
    out.extend_from_slice(&header.raw);

    let num_chunks = header.num_chunks();
    for i in 0..num_chunks {
        let start = (i * header.chunk_size as u64) as usize;
        let end = (start + header.chunk_size as usize).min(plaintext.len());
        let is_final = i + 1 == num_chunks;
        let nonce_bytes = chunk_nonce(&file_salt, i);
        let aad = chunk_aad(&header, i, is_final);

        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &plaintext[start..end],
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow::anyhow!("BFV1 chunk encryption failed"))?;
        out.extend_from_slice(&ct);
    }

    Ok(out)
}

/// Decrypts an in-memory BFV1 buffer (verifying all chunk tags and total size).
pub fn decrypt_bytes(master_key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < BFV1_HEADER_SIZE {
        bail!("BFV1 buffer too short for header");
    }
    let header_raw: [u8; BFV1_HEADER_SIZE] = data[0..BFV1_HEADER_SIZE].try_into().unwrap();
    let header = Bfv1Header::parse(header_raw)?;
    if data.len() as u64 != header.expected_file_size() {
        bail!(
            "BFV1 buffer size mismatch: expected {}, got {}",
            header.expected_file_size(),
            data.len()
        );
    }

    let cipher = derive_file_cipher(master_key, &header.file_salt)?;
    let mut out = Vec::with_capacity(header.plaintext_size as usize);
    let num_chunks = header.num_chunks();

    for i in 0..num_chunks {
        let disk_off = header.chunk_disk_offset(i) as usize;
        let plain_len = header.expected_chunk_plain_len(i);
        let ct_len = plain_len + BFV1_TAG_SIZE;
        let is_final = i + 1 == num_chunks;
        let nonce_bytes = chunk_nonce(&header.file_salt, i);
        let aad = chunk_aad(&header, i, is_final);

        let pt = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &data[disk_off..disk_off + ct_len],
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow::anyhow!("BFV1 authentication failed at chunk {i}"))?;
        out.extend_from_slice(&pt);
    }

    Ok(out)
}

/// Streaming BFV1 writer that encrypts incoming bytes on the fly into a `.part` file
/// and atomically renames to the final destination path on `finish()`.
/// Plaintext never touches disk.
pub struct Bfv1Writer {
    file: Option<File>,
    part_path: PathBuf,
    final_path: PathBuf,
    header: Bfv1Header,
    cipher: Aes256Gcm,
    buf: Vec<u8>,
    next_chunk_index: u64,
    total_written: u64,
    finished: bool,
}

impl Bfv1Writer {
    pub fn create(
        final_path: PathBuf,
        master_key: &[u8; 32],
        expected_plaintext_size: u64,
    ) -> Result<Self> {
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create vault dir {}", parent.display()))?;
        }
        let mut part_os = final_path.as_os_str().to_owned();
        part_os.push(".part");
        let part_path = PathBuf::from(part_os);

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)
            .with_context(|| format!("Failed to create vault part file {}", part_path.display()))?;

        let file_salt = random_file_salt();
        let header = Bfv1Header::new(expected_plaintext_size, DEFAULT_CHUNK_SIZE, file_salt);
        let cipher = derive_file_cipher(master_key, &file_salt)?;

        file.write_all(&header.raw)
            .context("Failed to write BFV1 header")?;

        Ok(Self {
            file: Some(file),
            part_path,
            final_path,
            header,
            cipher,
            buf: Vec::with_capacity(DEFAULT_CHUNK_SIZE as usize),
            next_chunk_index: 0,
            total_written: 0,
            finished: false,
        })
    }

    /// Writes plaintext bytes into the streaming encryptor.
    pub fn write_all(&mut self, mut data: &[u8]) -> Result<()> {
        let new_total = self.total_written.saturating_add(data.len() as u64);
        if new_total > self.header.plaintext_size {
            bail!(
                "BFV1 stream exceeded expected plaintext size {} (got at least {})",
                self.header.plaintext_size,
                new_total
            );
        }

        let chunk_cap = self.header.chunk_size as usize;
        while !data.is_empty() {
            let need = chunk_cap - self.buf.len();
            let take = need.min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            self.total_written += take as u64;

            if self.buf.len() == chunk_cap {
                let is_final = self.total_written == self.header.plaintext_size;
                self.flush_chunk(is_final)?;
            }
        }
        Ok(())
    }

    fn flush_chunk(&mut self, is_final: bool) -> Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let idx = self.next_chunk_index;
        let nonce_bytes = chunk_nonce(&self.header.file_salt, idx);
        let aad = chunk_aad(&self.header, idx, is_final);
        let ct = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &self.buf,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow::anyhow!("BFV1 chunk encryption failed"))?;
        self.file
            .as_mut()
            .expect("BFV1 file closed")
            .write_all(&ct)
            .context("Failed to write encrypted BFV1 chunk")?;
        self.buf.clear();
        self.next_chunk_index += 1;
        Ok(())
    }

    /// Finalizes encryption, verifies exact byte count, syncs, and atomically moves `.part` -> final.
    pub fn finish(mut self) -> Result<u64> {
        if self.total_written != self.header.plaintext_size {
            bail!(
                "BFV1 stream incomplete: expected {} bytes, got {}",
                self.header.plaintext_size,
                self.total_written
            );
        }
        if !self.buf.is_empty() {
            self.flush_chunk(true)?;
        }
        if let Some(mut file) = self.file.take() {
            file.flush().context("Failed to flush BFV1 file")?;
            file.sync_all().ok();
            // File handle is closed here before renaming on Windows.
        }
        let written = self.total_written;
        self.finished = true;
        std::fs::rename(&self.part_path, &self.final_path).with_context(|| {
            format!(
                "Failed to rename {} to {}",
                self.part_path.display(),
                self.final_path.display()
            )
        })?;
        Ok(written)
    }
}

impl Drop for Bfv1Writer {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.part_path);
        }
        // Wipe buffered plaintext from RAM on drop.
        self.buf.fill(0);
    }
}

/// Random-access BFV1 reader backed by an OS file handle.
/// Decrypts only the chunks overlapping requested byte ranges.
pub struct Bfv1Reader {
    file: File,
    header: Bfv1Header,
    cipher: Aes256Gcm,
}

impl Bfv1Reader {
    pub fn open(path: &Path, master_key: &[u8; 32]) -> Result<Self> {
        let mut file = File::open(path)
            .with_context(|| format!("Failed to open BFV1 file {}", path.display()))?;
        let file_len = file.metadata()?.len();
        if file_len < BFV1_HEADER_SIZE as u64 {
            bail!("BFV1 file too short");
        }
        let mut raw = [0u8; BFV1_HEADER_SIZE];
        file.read_exact(&mut raw)?;
        let header = Bfv1Header::parse(raw)?;
        if file_len != header.expected_file_size() {
            bail!(
                "BFV1 file corrupted/truncated: expected {} bytes, got {}",
                header.expected_file_size(),
                file_len
            );
        }
        let cipher = derive_file_cipher(master_key, &header.file_salt)?;
        Ok(Self {
            file,
            header,
            cipher,
        })
    }

    pub fn plaintext_size(&self) -> u64 {
        self.header.plaintext_size
    }

    pub fn chunk_size(&self) -> u32 {
        self.header.chunk_size
    }

    /// Reads and authenticates a single plaintext chunk `chunk_index`.
    pub fn read_chunk(&mut self, chunk_index: u64) -> Result<Zeroizing<Vec<u8>>> {
        let num_chunks = self.header.num_chunks();
        if chunk_index >= num_chunks {
            bail!("BFV1 chunk index out of bounds: {chunk_index}");
        }
        let disk_off = self.header.chunk_disk_offset(chunk_index);
        let plain_len = self.header.expected_chunk_plain_len(chunk_index);
        let ct_len = plain_len + BFV1_TAG_SIZE;

        self.file.seek(SeekFrom::Start(disk_off))?;
        let mut ct = vec![0u8; ct_len];
        self.file.read_exact(&mut ct)?;

        let is_final = chunk_index + 1 == num_chunks;
        let nonce_bytes = chunk_nonce(&self.header.file_salt, chunk_index);
        let aad = chunk_aad(&self.header, chunk_index, is_final);

        let pt = self
            .cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ct,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow::anyhow!("BFV1 authentication failed at chunk {chunk_index}"))?;
        Ok(Zeroizing::new(pt))
    }

    /// Reads an arbitrary plaintext byte range `[start, start + len)` in O(chunks touched).
    pub fn read_range(&mut self, start: u64, len: usize) -> Result<Vec<u8>> {
        if start >= self.header.plaintext_size || len == 0 {
            return Ok(Vec::new());
        }
        let end = start
            .saturating_add(len as u64)
            .min(self.header.plaintext_size);
        let total = (end - start) as usize;
        let chunk_sz = self.header.chunk_size as u64;

        let mut out = Vec::with_capacity(total);
        let first_chunk = start / chunk_sz;
        let last_chunk = (end - 1) / chunk_sz;

        for idx in first_chunk..=last_chunk {
            let chunk_pt = self.read_chunk(idx)?;
            let chunk_start = idx * chunk_sz;
            let slice_start = start.saturating_sub(chunk_start) as usize;
            let slice_end = (end - chunk_start).min(chunk_pt.len() as u64) as usize;
            out.extend_from_slice(&chunk_pt[slice_start..slice_end]);
        }

        Ok(out)
    }

    /// Reads and decrypts the entire file into memory (for photos / thumbnails / index).
    pub fn read_all(&mut self) -> Result<Vec<u8>> {
        self.read_range(0, self.header.plaintext_size as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("bfv1_test_{}_{}", std::process::id(), name));
        p
    }

    #[test]
    fn roundtrip_bytes_empty_and_multi_chunk() {
        let key = generate_master_key();

        let empty_ct = encrypt_bytes(&key, &[]).unwrap();
        assert_eq!(decrypt_bytes(&key, &empty_ct).unwrap(), Vec::<u8>::new());

        let small = b"Backup Fotos BFV1 test payload";
        let small_ct = encrypt_bytes(&key, small).unwrap();
        assert_eq!(decrypt_bytes(&key, &small_ct).unwrap(), small);

        // 2.5 chunks
        let size = (DEFAULT_CHUNK_SIZE as usize) * 2 + 12345;
        let large: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let large_ct = encrypt_bytes(&key, &large).unwrap();
        assert_eq!(decrypt_bytes(&key, &large_ct).unwrap(), large);
    }

    #[test]
    fn stream_write_and_random_access_seek() {
        let key = generate_master_key();
        let path = temp_path("seek.bfv");
        let _ = std::fs::remove_file(&path);

        let size = (DEFAULT_CHUNK_SIZE as usize) * 3 + 777;
        let data: Vec<u8> = (0..size).map(|i| ((i * 31) % 256) as u8).collect();

        let mut writer = Bfv1Writer::create(path.clone(), &key, size as u64).unwrap();
        // Write in odd-sized slices simulating TLS records
        for slice in data.chunks(16384) {
            writer.write_all(slice).unwrap();
        }
        assert_eq!(writer.finish().unwrap(), size as u64);

        let mut reader = Bfv1Reader::open(&path, &key).unwrap();
        assert_eq!(reader.plaintext_size(), size as u64);

        // Read across chunk boundary
        let off = DEFAULT_CHUNK_SIZE as u64 - 100;
        let len = 500;
        let got = reader.read_range(off, len).unwrap();
        assert_eq!(&got[..], &data[off as usize..off as usize + len]);

        // Read tail
        let tail_off = size as u64 - 300;
        let tail = reader.read_range(tail_off, 1000).unwrap();
        assert_eq!(&tail[..], &data[tail_off as usize..]);

        // Read entire file
        assert_eq!(reader.read_all().unwrap(), data);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tamper_and_wrong_key_rejected() {
        let key = generate_master_key();
        let wrong_key = generate_master_key();
        let data = vec![42u8; DEFAULT_CHUNK_SIZE as usize + 50];
        let ct = encrypt_bytes(&key, &data).unwrap();

        // Wrong key
        assert!(decrypt_bytes(&wrong_key, &ct).is_err());

        // Flip header reserved byte (authenticated in AAD)
        let mut bad_hdr = ct.clone();
        bad_hdr[50] ^= 0x01;
        assert!(decrypt_bytes(&key, &bad_hdr).is_err());

        // Flip ciphertext byte
        let mut bad_ct = ct.clone();
        bad_ct[BFV1_HEADER_SIZE + 10] ^= 0x80;
        assert!(decrypt_bytes(&key, &bad_ct).is_err());

        // Truncate
        assert!(decrypt_bytes(&key, &ct[..ct.len() - 1]).is_err());
    }
}
