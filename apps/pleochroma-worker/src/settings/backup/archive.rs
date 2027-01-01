//! The archive inside a backup: the files, as bytes.

use super::{MAX_FILE_BYTES, MAX_FILES, PKI_PREFIX, SETTINGS_ENTRY, safe_file_name};
use zeroize::Zeroizing;

/// One file of the archive.
pub(super) struct Entry {
    /// `coordinator.toml` or `pki/<file>`.
    pub(super) name: String,
    /// The file's bytes (a private key among them): overwritten when the entry is dropped.
    pub(super) data: Zeroizing<Vec<u8>>,
}

/// Encodes the entries: a count, then per entry a `u16` name length, the name, a `u64` data
/// length and the data (all little-endian). The bytes hold the keys, so they are zeroized when
/// dropped.
pub(super) fn encode(entries: &[Entry]) -> Result<Zeroizing<Vec<u8>>, String> {
    // Sized first, so the buffer never grows: a growing buffer frees its outgrown blocks without
    // wiping the keys it held (`Zeroizing` only wipes the last one).
    let size = entries.iter().fold(4_usize, |size, entry| {
        size.saturating_add(2 + 8)
            .saturating_add(entry.name.len())
            .saturating_add(entry.data.len())
    });
    let mut out = Zeroizing::new(Vec::with_capacity(size));
    let count = u32::try_from(entries.len()).map_err(|_| "Too many files.".to_owned())?;
    out.extend_from_slice(&count.to_le_bytes());
    for entry in entries {
        let name = entry.name.as_bytes();
        let name_len =
            u16::try_from(name.len()).map_err(|_| "A file name is too long.".to_owned())?;
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(name);
        let data_len =
            u64::try_from(entry.data.len()).map_err(|_| "A file is too large.".to_owned())?;
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&entry.data);
    }
    Ok(out)
}

/// A cursor over the archive bytes.
struct Reader<'a> {
    /// What is left to read.
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The next `n` bytes, or the "damaged" error.
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.rest.len() < n {
            return Err(damaged());
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }
}

/// The "damaged file" sentence.
pub(super) fn damaged() -> String {
    "This backup file is damaged.".to_owned()
}

/// Decodes [`encode`]'s bytes and checks every name: only `coordinator.toml` and flat files
/// under `pki/`, each once.
pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut reader = Reader { rest: bytes };
    let count = u32::from_le_bytes(reader.take(4)?.try_into().map_err(|_| damaged())?);
    let count = usize::try_from(count).map_err(|_| damaged())?;
    if count > MAX_FILES + 1 {
        return Err(damaged());
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(count);
    for _ in 0..count {
        let name_len = u16::from_le_bytes(reader.take(2)?.try_into().map_err(|_| damaged())?);
        let name = std::str::from_utf8(reader.take(usize::from(name_len))?)
            .map_err(|_| damaged())?
            .to_owned();
        let data_len = u64::from_le_bytes(reader.take(8)?.try_into().map_err(|_| damaged())?);
        if data_len > MAX_FILE_BYTES {
            return Err(damaged());
        }
        let data = Zeroizing::new(
            reader
                .take(usize::try_from(data_len).map_err(|_| damaged())?)?
                .to_vec(),
        );
        let allowed =
            name == SETTINGS_ENTRY || name.strip_prefix(PKI_PREFIX).is_some_and(safe_file_name);
        if !allowed || entries.iter().any(|e| e.name == name) {
            return Err(damaged());
        }
        entries.push(Entry { name, data });
    }
    if !reader.rest.is_empty() {
        return Err(damaged());
    }
    Ok(entries)
}
