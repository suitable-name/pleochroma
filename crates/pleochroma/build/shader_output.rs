//! Write generated artifacts only when their bytes change.

use std::{fmt::Write as _, fs, io, path::Path};

use sha2::{Digest, Sha256};

/// The lowercase hexadecimal SHA-256 digest of `bytes`.
///
/// # Panics
///
/// Never in practice: writing hexadecimal digits to a `String` cannot fail.
#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").expect("write hexadecimal digest to String");
    }
    hex
}

/// Writes `content` to `name` in `out_dir` unless the file already holds those bytes; returns whether it wrote.
///
/// # Errors
///
/// The I/O error when the file cannot be read (other than missing) or written.
pub fn write_if_changed(out_dir: &Path, name: &str, content: &str) -> io::Result<bool> {
    let path = out_dir.join(name);
    match fs::read(&path) {
        Ok(previous) if previous == content.as_bytes() => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::write(path, content)?;
    Ok(true)
}
