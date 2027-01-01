//! SHA-256 content fingerprinting: [`sha256_hex`], used for the integrity hash of a
//! design file's attachments.

use sha2::{Digest, Sha256};
use std::fmt;

/// Lowercase hex SHA-256 of `bytes`.
///
/// The hash is SHA-256 because `sha2` is already a dependency of the workspace and a
/// 256-bit digest makes an accidental match of damaged bytes impossible in practice. A
/// cheaper non-cryptographic hash would add a dependency for no gain. Collisions made on
/// purpose are not a concern: the hash only detects accidental damage.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    #[cfg(test)]
    super::observe::record(super::observe::Work::Digest, bytes);
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // `write!` to a `String` never fails; `Result` here is only because the
        // trait is shared with I/O-backed writers.
        use fmt::Write as _;
        write!(out, "{byte:02x}").expect("writing hex digits to a String cannot fail");
    }
    out
}
