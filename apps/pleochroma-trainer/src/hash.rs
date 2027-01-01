//! One FNV-1a 64 primitive for every identity/stamp digest in the trainer.
//!
//! Four modules used to carry their own copies of the same constants and fold; a single
//! implementation prevents them from diverging on the byte order or the constants, which
//! would silently change file names and validation stamps.

/// FNV-1a 64 offset basis, the constant every legacy identity already used.
pub const FNV1A64_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64 prime.
const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One FNV-1a 64 round: `(hash ^ byte) * prime` (wrapping).
#[must_use]
pub fn fnv1a64_round(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV1A64_PRIME)
}

/// FNV-1a 64 over `bytes` from the offset basis.
#[must_use]
pub fn fnv1a64(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(FNV1A64_BASIS, fnv1a64_round)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_primitive_matches_the_reference_vectors() {
        // Reference vectors of FNV-1a 64 (Landau): the empty input and "a".
        assert_eq!(fnv1a64([0_u8; 0]), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a".iter().copied()), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64("é".bytes()), 0x0ac2_1707_b718_1e01);
    }
}
