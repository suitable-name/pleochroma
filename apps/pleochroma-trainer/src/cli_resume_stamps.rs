use std::{
    fs::{File, OpenOptions},
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::ResumeResult;

/// Stamp hash of new manifests.
pub(super) const HASH: StampHash = StampHash::MulRotate64;

/// Odd multiplier of the word-wise stamp (2^64 divided by the golden ratio).
const WORD_MULTIPLIER: u64 = 0x9e37_79b9_7f4a_7c15;
/// Read size while stamping a payload.
const STAMP_BUFFER: usize = 1 << 20;

/// Accidental-corruption detection, not a cryptographic authenticity claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StampHash {
    /// FNV-1a 64 over every byte; the stamp of manifests written before word-wise stamps.
    Fnv1a,
    /// One multiplication per eight bytes: `state = ((state ^ word) * WORD_MULTIPLIER)
    /// .rotate_left(29)` over the little-endian 64-bit words, the zero-padded tail word and
    /// finally the byte count. Every step is a bijection of the state, so a difference
    /// confined to one word always changes the stamp.
    MulRotate64,
}

/// Size and digest of one payload. The digest's field names its [`StampHash`]: a reader that
/// only knows `fnv1a` refuses a word-wise stamp instead of misreading it as corruption.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileStamp {
    bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fnv1a: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mul_rotate64: Option<u64>,
}

impl FileStamp {
    /// The hash that verifies this stamp; `None` for a malformed stamp.
    pub(super) const fn hash(&self) -> Option<StampHash> {
        match (self.fnv1a, self.mul_rotate64) {
            (Some(_), None) => Some(StampHash::Fnv1a),
            (None, Some(_)) => Some(StampHash::MulRotate64),
            _ => None,
        }
    }
}

/// A payload stamped during serialization for comparison with independent readback.
pub(super) struct StampedPayload {
    pub(super) name: String,
    pub(super) stamp: FileStamp,
}

/// Streaming [`StampHash`] digest.
struct Stamper {
    hash: StampHash,
    state: u64,
    bytes: u64,
    tail: [u8; 8],
    tail_len: usize,
}

impl Stamper {
    const fn new(hash: StampHash) -> Self {
        Self {
            hash,
            state: crate::hash::FNV1A64_BASIS,
            bytes: 0,
            tail: [0; 8],
            tail_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.bytes += data.len() as u64;
        if self.hash == StampHash::Fnv1a {
            for byte in data {
                self.state = crate::hash::fnv1a64_round(self.state, *byte);
            }
            return;
        }
        if self.tail_len > 0 {
            let take = (8 - self.tail_len).min(data.len());
            self.tail[self.tail_len..self.tail_len + take].copy_from_slice(&data[..take]);
            self.tail_len += take;
            data = &data[take..];
            if self.tail_len < 8 {
                return;
            }
            self.word(u64::from_le_bytes(self.tail));
            self.tail_len = 0;
        }
        let (words, rest) = data.as_chunks::<8>();
        for chunk in words {
            self.word(u64::from_le_bytes(*chunk));
        }
        self.tail[..rest.len()].copy_from_slice(rest);
        self.tail_len = rest.len();
    }

    const fn word(&mut self, word: u64) {
        self.state = (self.state ^ word)
            .wrapping_mul(WORD_MULTIPLIER)
            .rotate_left(29);
    }

    fn finish(mut self) -> FileStamp {
        match self.hash {
            StampHash::Fnv1a => FileStamp {
                bytes: self.bytes,
                fnv1a: Some(self.state),
                mul_rotate64: None,
            },
            StampHash::MulRotate64 => {
                if self.tail_len > 0 {
                    self.tail[self.tail_len..].fill(0);
                    self.word(u64::from_le_bytes(self.tail));
                }
                self.word(self.bytes);
                FileStamp {
                    bytes: self.bytes,
                    fnv1a: None,
                    mul_rotate64: Some(self.state),
                }
            }
        }
    }
}

/// Stamps exactly the bytes the file accepted.
struct StampingWriter {
    file: File,
    stamper: Stamper,
}

impl Write for StampingWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.file.write(data)?;
        self.stamper.update(&data[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(super) fn read_json<T: DeserializeOwned>(path: &Path) -> ResumeResult<T> {
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}

/// Writes and syncs a JSON payload, stamping the bytes on their way to the file.
pub(super) fn write_json_stamped(
    path: &Path,
    value: &impl Serialize,
) -> ResumeResult<StampedPayload> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid recovery payload name")?
        .to_owned();
    let mut writer = BufWriter::new(StampingWriter {
        file: OpenOptions::new().write(true).create_new(true).open(path)?,
        stamper: Stamper::new(HASH),
    });
    serde_json::to_writer(&mut writer, value)?;
    let stamping = writer
        .into_inner()
        .map_err(io::IntoInnerError::into_error)?;
    stamping.file.sync_all()?;
    Ok(StampedPayload {
        name,
        stamp: stamping.stamper.finish(),
    })
}

pub(super) fn stamp_file(path: &Path, hash: StampHash) -> io::Result<FileStamp> {
    let mut file = File::open(path)?;
    let mut stamper = Stamper::new(hash);
    let mut buffer = vec![0u8; STAMP_BUFFER];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(stamper.finish()),
            Ok(count) => stamper.update(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn sync_file(path: &Path) -> io::Result<()> {
    // Windows FlushFileBuffers requires a writable handle. Opening read-only can make every
    // otherwise valid checkpoint publication fail with access denied.
    OpenOptions::new().write(true).open(path)?.sync_all()
}

#[cfg(test)]
mod tests {
    /// P0-01: the resume stamps and their tests resolve the shared FNV-1a 64 primitive instead
    /// of carrying private copies of its constants.
    #[test]
    fn hash_constants_live_only_in_hash_rs() {
        for (name, source) in [
            ("cli_resume_stamps.rs", include_str!("cli_resume_stamps.rs")),
            ("cli_resume_tests.rs", include_str!("cli_resume_tests.rs")),
            ("dataset.rs", include_str!("dataset.rs")),
            ("cli_dataset.rs", include_str!("cli_dataset.rs")),
            ("dataset_identity.rs", include_str!("dataset_identity.rs")),
            (
                "throughput_metadata.rs",
                include_str!("throughput_metadata.rs"),
            ),
            (
                "runner_eval_recovery.rs",
                include_str!("runner_eval_recovery.rs"),
            ),
        ] {
            for constant in [
                concat!("0xcbf2_", "9ce4_8422_2325"),
                concat!("0x0000_", "0100_0000_01b3"),
                concat!("0x0100_", "0000_01b3"),
            ] {
                assert!(
                    !source.contains(constant),
                    "{name} duplicates the shared FNV-1a 64 constant {constant}"
                );
            }
        }
    }
}
