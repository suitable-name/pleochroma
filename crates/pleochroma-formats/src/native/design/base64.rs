//! Standard-alphabet base64 (RFC 4648 section 4) with padding and no line wrapping: the
//! encoding of an attachment's `data` key. Output is a pure function of the bytes, so
//! the file stays deterministic.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The character of the 6 bits of `word` that start `shift` bits from the bottom.
fn sextet_char(word: u32, shift: u32) -> char {
    char::from(ALPHABET[((word >> shift) & 0x3f) as usize])
}

/// Encodes `bytes` as padded standard base64 on a single line.
pub(super) fn encode(bytes: &[u8]) -> String {
    #[cfg(test)]
    crate::native::observe::record(crate::native::observe::Work::Encode, bytes);
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (triples, tail) = bytes.as_chunks::<3>();
    for &[b0, b1, b2] in triples {
        let word = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(sextet_char(word, 18));
        out.push(sextet_char(word, 12));
        out.push(sextet_char(word, 6));
        out.push(sextet_char(word, 0));
    }
    match *tail {
        [b0] => {
            let word = u32::from(b0) << 16;
            out.push(sextet_char(word, 18));
            out.push(sextet_char(word, 12));
            out.push_str("==");
        }
        [b0, b1] => {
            let word = (u32::from(b0) << 16) | (u32::from(b1) << 8);
            out.push(sextet_char(word, 18));
            out.push(sextet_char(word, 12));
            out.push(sextet_char(word, 6));
            out.push('=');
        }
        _ => {}
    }
    out
}

/// Marks a byte that is not in the alphabet in [`DECODE_TABLE`].
const INVALID: u8 = 0xFF;

/// The sextet of every byte value, [`INVALID`] for a byte outside the alphabet (`=` included).
const DECODE_TABLE: [u8; 256] = {
    let mut table = [INVALID; 256];
    let mut value = 0u8;
    while value < 64 {
        table[ALPHABET[value as usize] as usize] = value;
        value += 1;
    }
    table
};

fn sextet(byte: u8) -> Option<u32> {
    match DECODE_TABLE[usize::from(byte)] {
        INVALID => None,
        value => Some(u32::from(value)),
    }
}

/// Decodes strict padded standard base64: no whitespace, no URL-safe characters, length
/// a multiple of four, padding only at the end. `None` for anything else.
pub(super) fn decode(text: &str) -> Option<Vec<u8>> {
    #[cfg(test)]
    crate::native::observe::record(crate::native::observe::Work::Decode, text.as_bytes());
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let (quads, _) = bytes.as_chunks::<4>();
    let Some((last, body)) = quads.split_last() else {
        return Some(out);
    };
    // Every quad but the last is full: a `=` among them is not a sextet and refuses the text.
    for &[c0, c1, c2, c3] in body {
        let word = (sextet(c0)? << 18) | (sextet(c1)? << 12) | (sextet(c2)? << 6) | sextet(c3)?;
        out.push(((word >> 16) & 0xff) as u8);
        out.push(((word >> 8) & 0xff) as u8);
        out.push((word & 0xff) as u8);
    }
    let padding = last.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut word = 0u32;
    for &byte in last.iter().take(4 - padding) {
        word = (word << 6) | sextet(byte)?;
    }
    let padding_count = u32::try_from(padding).expect("padding is at most 2");
    word <<= 6 * padding_count;
    // Non-zero bits under the padding would be dropped silently: refuse, so a
    // decoded value always re-encodes to the exact text it came from.
    if padding > 0 && word & ((1u32 << (8 * padding_count)) - 1) != 0 {
        return None;
    }
    for shift in [16u32, 8, 0].into_iter().take(3 - padding) {
        out.push(((word >> shift) & 0xff) as u8);
    }
    Some(out)
}
