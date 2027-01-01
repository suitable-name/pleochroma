//! Which claim a key folder belongs to, and the exclusion that keeps the answer true.
//!
//! Every claim writes an empty file `generation.<pid>.<nanos>` into the folder it prepares, so the
//! identity travels with the folder through every rename and does not depend on the last-used
//! stamp (whole seconds). An operation that must act on one generation only (moving it aside,
//! rewriting its `meta.json`, writing a tile) takes the key's lock, looks at the identity and
//! acts before it lets the lock go.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The name part before the identity in a generation file.
const PREFIX: &str = "generation.";

/// Writes the identity of a new claim into `dir` and returns it.
pub(super) fn write_new(dir: &Path) -> io::Result<String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let identity = format!("{}.{nanos}", std::process::id());
    fs::File::create_new(dir.join(format!("{PREFIX}{identity}")))?;
    Ok(identity)
}

/// The identity of the folder `dir`; `None` when it is not there or holds none.
pub(in crate::renderer::path_cache) fn generation_of(dir: &Path) -> Option<String> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        entry
            .file_name()
            .to_str()?
            .strip_prefix(PREFIX)
            .map(str::to_owned)
    })
}

/// The lock file of the key folder `dir`: `<root>.lock`, beside the cache root, so the root
/// holds key folders only.
fn lock_path(dir: &Path) -> PathBuf {
    let mut name = dir
        .parent()
        .map_or_else(OsString::new, |root| root.as_os_str().to_owned());
    name.push(".lock");
    PathBuf::from(name)
}

/// Excludes every other writer, reader stamp and evictor from the key folder `dir`, in this and
/// every other process, until the returned file is dropped. Not reentrant.
pub(in crate::renderer::path_cache) fn lock_key(dir: &Path) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(dir))?;
    file.lock()?;
    Ok(file)
}
