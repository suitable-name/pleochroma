//! Reading and writing the files of the cache.

use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

use super::{super::records::ForwardRecords, cache_path, decode_from, write_records};

/// Reads the records for `key` from `dir`; `None` when there is no usable file. The file is read
/// in blocks into the vectors of the records. A hit sets the modification time of the file,
/// which is its last use.
#[must_use]
pub fn load(dir: &Path, key: u64) -> Option<ForwardRecords> {
    let path = cache_path(dir, key);
    let file = File::open(&path).ok()?;
    let length = file.metadata().ok()?.len();
    let records = decode_from(BufReader::new(file), length, key)?;
    mark_used(&path);
    Some(records)
}

/// Says that the file was used: whoever sweeps the folder goes by this time. A folder that cannot
/// be written loses only that.
fn mark_used(path: &Path) {
    let _ = File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
}

/// A counter that keeps the temporary names of two stores of one key in one process apart.
static STORE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The temporary file a store of the cache file `path` writes first: the process id and a
/// counter are in the name, so two stores of one key in one process never share it.
pub(in crate::rough_plan::colour_fit::forward) fn temp_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        STORE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes the records for `key` to `dir` (created if needed), through a temporary file and a
/// rename so a crash never leaves a half file. Returns whether it worked.
#[must_use]
pub fn store(dir: &Path, key: u64, records: &ForwardRecords) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let path = cache_path(dir, key);
    let temp = temp_path(&path);
    let written = File::create(&temp).and_then(|file| {
        let mut writer = BufWriter::new(file);
        write_records(&mut writer, records, key)?;
        writer.flush()
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if std::fs::rename(&temp, &path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}
