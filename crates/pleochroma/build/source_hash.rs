//! The FNV-1a hash and the CRLF normalizer behind `PLEOCHROMA_SOURCE_HASH`.
//!
//! `build.rs` and the tests of `pleochroma` use it through the `pleochroma-build` crate.

/// The 64-bit FNV-1a offset basis. See
/// <https://en.wikipedia.org/wiki/Fowler%E2%80%93Noll%E2%80%93Vo_hash_function>.
pub const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// The 64-bit FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Folds `bytes` into the running FNV-1a `hash`.
#[must_use]
pub fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Adds a source path and its normalized bytes to the source fingerprint.
#[must_use]
pub fn hash_input(mut hash: u64, relative_path: &str, contents: &[u8]) -> u64 {
    hash = fnv1a_update(hash, relative_path.as_bytes());
    hash = fnv1a_update(hash, &[0]);
    fnv1a_update(hash, &normalize_crlf(contents))
}

/// Returns `contents` with every `\r\n` replaced by `\n`.
///
/// A lone `\r` stays. A Windows checkout and a Linux checkout of byte-identical source then
/// hash identically.
#[must_use]
pub fn normalize_crlf(contents: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(contents.len());
    let mut i = 0;
    while i < contents.len() {
        if contents[i] == b'\r' && contents.get(i + 1) == Some(&b'\n') {
            // Drop the \r; the loop picks up the \n on the next iteration.
        } else {
            out.push(contents[i]);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{FNV_OFFSET_BASIS, fnv1a_update, normalize_crlf};

    #[test]
    fn fnv1a_of_a_matches_the_published_vector() {
        assert_eq!(fnv1a_update(FNV_OFFSET_BASIS, b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_update(FNV_OFFSET_BASIS, b""), FNV_OFFSET_BASIS);
    }

    #[test]
    fn crlf_and_lf_text_hash_equal() {
        let crlf = normalize_crlf(b"line one\r\nline two\r\n");
        let lf = normalize_crlf(b"line one\nline two\n");
        assert_eq!(crlf, lf);
        assert_eq!(
            fnv1a_update(FNV_OFFSET_BASIS, &crlf),
            fnv1a_update(FNV_OFFSET_BASIS, &lf)
        );
    }

    #[test]
    fn a_lone_carriage_return_is_kept() {
        assert_eq!(normalize_crlf(b"a\rb\r\n"), b"a\rb\n".to_vec());
    }
}
