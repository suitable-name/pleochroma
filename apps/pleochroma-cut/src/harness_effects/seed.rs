//! The seed of the random choices of a harness run, read from a text.

use pleochroma_solid::mesh_cache::fnv1a_64;

/// The seed used when no text names one.
pub const DEFAULT_SEED: u64 = 20_261_013;

/// The seed that `text` stands for.
///
/// The text is trimmed first. An empty one is [`DEFAULT_SEED`], a number that fits `u64` is that
/// number, and any other text is its FNV-1a hash, so that every text is a repeatable seed.
#[must_use]
pub fn seed_of(text: &str) -> u64 {
    let text = text.trim();
    if text.is_empty() {
        return DEFAULT_SEED;
    }
    text.parse::<u64>()
        .unwrap_or_else(|_| fnv1a_64(text.bytes()))
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_SEED, seed_of};
    use pleochroma_solid::mesh_cache::fnv1a_64;

    #[test]
    fn a_seed_text_is_a_number_or_its_hash() {
        let above = "18446744073709551616";
        let above_hash = fnv1a_64(above.bytes());
        assert_ne!(above_hash, DEFAULT_SEED);
        for (text, expected) in [
            ("42", 42),
            (" 42 ", 42),
            ("", 20_261_013),
            ("  ", DEFAULT_SEED),
            ("18446744073709551615", u64::MAX),
            (above, above_hash),
            ("foobar", 0x8594_4171_f739_67e8),
            (" foobar ", 0x8594_4171_f739_67e8),
        ] {
            assert_eq!(seed_of(text), expected, "{text:?}");
        }
    }
}
