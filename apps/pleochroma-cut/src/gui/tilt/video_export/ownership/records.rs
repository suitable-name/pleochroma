//! The receipts of the frames and the small JSON files of a video folder.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use pleochroma_net::messages::{content_hash, hash_hex};
use serde::{Deserialize, Serialize};

use crate::publish::write_new;

/// The bytes of one block of a frame's hash.
const BLOCK: usize = 64 * 1024;

#[cfg(test)]
thread_local! {
    /// How often a file was read for its hash on this thread.
    pub(super) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a video folder keeps beside a frame to prove that the frame is its own.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FrameRecord {
    pub(super) version: u32,
    pub(super) owner: String,
    pub(super) generation: u64,
    pub(super) revision: String,
    pub(super) frame: String,
    pub(super) len: u64,
    pub(super) hash: String,
    pub(super) staged: Option<String>,
}

pub(super) fn record_path(frame: &Path) -> io::Result<PathBuf> {
    let name = frame
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::other("The video frame name is not valid Unicode"))?;
    Ok(frame.with_file_name(format!(".{name}.record.json")))
}

pub(super) fn matches_record(path: &Path, record: &FrameRecord) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() == record.len => {
            frame_hash(path, record.len).map(|hash| hash == record.hash)
        }
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Chain fixed-size SHA-256 blocks to verify a file with bounded memory. The initial digest
/// commits to both this format and the exact byte length.
pub(super) fn frame_hash(path: &Path, len: u64) -> io::Result<String> {
    #[cfg(test)]
    HASHED.with(|count| count.set(count.get() + 1));
    let mut file = File::open(path)?;
    let mut block = vec![0_u8; 32 + BLOCK];
    let mut digest = content_hash(&len.to_le_bytes());
    let mut left = len;
    while left != 0 {
        let size = usize::try_from(left.min(BLOCK as u64)).expect("one block fits in memory");
        block[..32].copy_from_slice(&digest);
        file.read_exact(&mut block[32..32 + size])?;
        digest = content_hash(&block[..32 + size]);
        left -= size as u64;
    }
    Ok(hash_hex(&digest))
}

/// [`frame_hash`] of bytes that are in memory: the same chain, so receipts stay valid.
pub(super) fn frame_hash_of(bytes: &[u8]) -> String {
    let mut block = Vec::with_capacity(32 + BLOCK);
    let mut digest = content_hash(&(bytes.len() as u64).to_le_bytes());
    for chunk in bytes.chunks(BLOCK) {
        block.clear();
        block.extend_from_slice(&digest);
        block.extend_from_slice(chunk);
        digest = content_hash(&block);
    }
    hash_hex(&digest)
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 4096 => {
            let bytes = fs::read(path)?;
            serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid video manifest at {}", path.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_new(path, &serde_json::to_vec(value)?)
}
