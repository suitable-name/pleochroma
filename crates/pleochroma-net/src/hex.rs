//! Hexadecimal text for fixed-size byte values: fingerprints, job ids and build hashes.
//!
//! One encoder and one strict decoder for the whole crate. The decoder accepts exactly two
//! ASCII hex digits per byte, in either case, and nothing else: no sign, no whitespace, no
//! prefix.

/// The value of one ASCII hex digit, either case; `None` for any other byte.
#[must_use]
pub(crate) const fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// `bytes` as lower-case hex, two characters per byte.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0F)]));
    }
    out
}

/// Parses exactly `2 * N` ASCII hex digits (either case) into `N` bytes.
///
/// Returns `None` for any other input: a wrong length, a non-hex character (including a
/// leading `+`), or non-ASCII text. It never panics.
#[must_use]
pub fn decode_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.as_bytes();
    if bytes.len() != N.checked_mul(2)? {
        return None;
    }
    let mut out = [0u8; N];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (slot, pair) in out.iter_mut().zip(pairs) {
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_is_lower_case_and_two_characters_per_byte() {
        assert_eq!(encode(&[0x00, 0x0a, 0xff, 0x10]), "000aff10");
        assert_eq!(encode(&[]), "");
    }

    #[test]
    fn decode_round_trips_either_case() {
        let bytes = [0x01, 0xab, 0xcd, 0xef];
        assert_eq!(decode_array::<4>("01abcdef"), Some(bytes));
        assert_eq!(decode_array::<4>("01ABCDEF"), Some(bytes));
        assert_eq!(decode_array::<4>(&encode(&bytes)), Some(bytes));
    }

    /// `u8::from_str_radix` accepts a leading `+` per pair; the strict decoder must not.
    #[test]
    fn decode_refuses_a_sign_whitespace_and_a_wrong_length() {
        assert_eq!(decode_array::<2>("+a+b"), None);
        assert_eq!(decode_array::<2>("-a-b"), None);
        assert_eq!(decode_array::<2>(" abc"), None);
        assert_eq!(decode_array::<2>("0xab"), None);
        assert_eq!(decode_array::<2>("abc"), None);
        assert_eq!(decode_array::<2>("abcde"), None);
        assert_eq!(decode_array::<2>(""), None);
        assert_eq!(decode_array::<32>(&"+a".repeat(32)), None);
    }

    /// Sixteen bytes of non-ASCII text must be refused, not sliced.
    #[test]
    fn decode_never_panics_on_non_ascii_text() {
        assert_eq!(
            decode_array::<8>("\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}a"),
            None
        );
        assert_eq!(decode_array::<1>("\u{e9}\u{e9}"), None);
    }
}
