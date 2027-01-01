//! What must never reach a log: the scrubber behind every console and file line and the ring.
//!
//! A private key block, a `pleochroma://pair` link (it carries a one-time token), a `GW1-`
//! token, and the value of a `name=value` field whose name says it is a secret.

#[cfg(test)]
thread_local! {
    /// How many times [`scrub`] ran on this thread (a test counts the scrubs of one event).
    pub(in crate::settings::log) static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What replaces a private key block.
const REMOVED_KEY: &str = "[private key removed]";

/// True for a field whose name says it carries a secret.
pub(super) fn secret_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("secret")
        || name.contains("password")
        || name.contains("passphrase")
        || name.contains("private_key")
        || name.ends_with("token")
        || (name.contains("pair") && name.contains("link"))
}

/// Removes what must never be in a log from `text`.
///
/// A private key block, a `pleochroma://pair` link (it carries a one-time token), a `GW1-` token,
/// and the value of a `name=value` field whose name says it is a secret (the console prints events
/// already formatted, so the field-level check of the ring never sees them). A second line of
/// defense; no code path should log these.
#[must_use]
pub fn scrub(text: &str) -> String {
    #[cfg(test)]
    CALLS.with(|calls| calls.set(calls.get() + 1));
    let text = remove_links(text);
    let text = remove_private_keys(&text);
    let text = remove_tokens(&text);
    remove_secret_fields(&text)
}

/// Where a colored console puts a style: `ESC [ digits ; digits m`.
const ESCAPE: u8 = 0x1b;

/// The end of the style sequence that starts at `at` (just after it), or `at` itself when none
/// does.
fn escape_end(bytes: &[u8], at: usize) -> usize {
    if bytes.get(at) != Some(&ESCAPE) || bytes.get(at + 1) != Some(&b'[') {
        return at;
    }
    let mut end = at + 2;
    while bytes
        .get(end)
        .is_some_and(|b| b.is_ascii_digit() || *b == b';')
    {
        end += 1;
    }
    if bytes.get(end) == Some(&b'm') {
        end + 1
    } else {
        at
    }
}

/// The start of the style sequence that ends at `end` (exclusive), or `end` itself when none
/// does.
const fn escape_start(bytes: &[u8], end: usize) -> usize {
    if end == 0 || bytes[end - 1] != b'm' {
        return end;
    }
    let mut start = end - 1;
    while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b';') {
        start -= 1;
    }
    if start >= 2 && bytes[start - 1] == b'[' && bytes[start - 2] == ESCAPE {
        start - 2
    } else {
        end
    }
}

/// The name of the field whose `=` is at `equals`, skipping the style sequences a colored
/// console puts around it.
fn field_name_before(text: &str, equals: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut end = equals;
    loop {
        let before = escape_start(bytes, end);
        if before == end {
            break;
        }
        end = before;
    }
    let mut start = end;
    while start > 0
        && (bytes[start - 1].is_ascii_alphanumeric() || matches!(bytes[start - 1], b'_' | b'.'))
    {
        start -= 1;
    }
    (start < end).then(|| &text[start..end])
}

/// The end of a field value that starts at `start`: a quoted string through its closing quote
/// (a backslash escapes the next byte), otherwise up to a space or a style sequence.
fn field_value_end(bytes: &[u8], start: usize) -> usize {
    if bytes.get(start) == Some(&b'"') {
        let mut at = start + 1;
        while at < bytes.len() {
            match bytes[at] {
                b'\\' => at += 2,
                b'"' => return at + 1,
                _ => at += 1,
            }
        }
        return bytes.len();
    }
    // Unquoted: a secret may hold spaces (`password=correct horse`), so the value runs to the end
    // of the line, the next style sequence, or the whitespace before the next `name=` field.
    let mut at = start;
    while at < bytes.len() {
        match bytes[at] {
            b'\n' | b'\r' | ESCAPE => return at,
            b if b.is_ascii_whitespace() && next_field_starts(bytes, at) => return at,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// True when the whitespace at `at` is followed by `name=` (a new field of the same line).
fn next_field_starts(bytes: &[u8], at: usize) -> bool {
    let mut next = at;
    while bytes
        .get(next)
        .is_some_and(|b| b.is_ascii_whitespace() && *b != b'\n' && *b != b'\r')
    {
        next += 1;
    }
    let name = bytes[next..]
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
        .count();
    name > 0 && bytes.get(next + name) == Some(&b'=')
}

/// Replaces the value of every `name=value` whose name [`secret_field`] says is a secret with
/// `<removed>`.
fn remove_secret_fields(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        // `name=value`, or the `name: "value"` a derived `Debug` prints.
        let debug_form = bytes[at] == b':' && bytes[at + 1..].starts_with(b" \"");
        if bytes[at] != b'=' && !debug_form {
            at += 1;
            continue;
        }
        let value_start = {
            let mut start = if debug_form { at + 2 } else { at + 1 };
            loop {
                let next = escape_end(bytes, start);
                if next == start {
                    break start;
                }
                start = next;
            }
        };
        let secret = field_name_before(text, at).is_some_and(secret_field);
        let value_end = field_value_end(bytes, value_start);
        if secret && value_end > value_start {
            out.push_str(&text[copied..value_start]);
            out.push_str("<removed>");
            copied = value_end;
            at = value_end;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Replaces every `pleochroma://pair...` link up to the next space or quote.
fn remove_links(text: &str) -> String {
    const SCHEME: &str = "pleochroma://pair";
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(pos) = lower[at..].find(SCHEME) {
        let start = at + pos;
        let mut end = start + SCHEME.len();
        end += text[end..]
            .bytes()
            .take_while(|b| {
                !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b'<' | b'>' | b')' | b'`')
            })
            .count();
        out.push_str(&text[at..start]);
        out.push_str("pleochroma://pair?[removed]");
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Replaces every `-----BEGIN ... PRIVATE KEY-----` block through its END line (or to the end
/// of the text when the END line is missing).
fn remove_private_keys(text: &str) -> String {
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    const DASHES: &str = "-----";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start + BEGIN.len()..];
        // The label is on the header's own line; a line without closing dashes is no header, but
        // it may still be the start of a key whose closing dashes were cut off.
        let line_len = after.find(['\n', '\r']).unwrap_or(after.len());
        let Some(label_len) = after[..line_len].find(DASHES) else {
            if after[..line_len].contains("PRIVATE KEY") {
                out.push_str(&rest[..start]);
                out.push_str(REMOVED_KEY);
                rest = "";
                break;
            }
            // Not a header at all: keep the marker and look for the next one after it.
            let keep = start + BEGIN.len();
            out.push_str(&rest[..keep]);
            rest = &rest[keep..];
            continue;
        };
        if !after[..label_len].ends_with("PRIVATE KEY") {
            // A certificate or a public key: not secret, kept as it is. Only the marker is
            // skipped, so a key header that follows is still found.
            let keep = start + BEGIN.len();
            out.push_str(&rest[..keep]);
            rest = &rest[keep..];
            continue;
        }
        out.push_str(&rest[..start]);
        out.push_str(REMOVED_KEY);
        let body = &after[label_len + DASHES.len()..];
        rest = body
            .find(END)
            .and_then(|e| {
                let tail = &body[e + END.len()..];
                tail.find(DASHES).map(|t| &tail[t + DASHES.len()..])
            })
            .unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// The symbols of a whole token: 64 bytes of payload at five bits a symbol.
const TOKEN_SYMBOLS: usize =
    (pleochroma_net::token::SECRET_LEN + pleochroma_net::token::FINGERPRINT_LEN) * 8 / 5 + 1;

/// True for a symbol of the token alphabet (Crockford Base32, any case: no I, L, O or U).
const fn token_symbol(b: u8) -> bool {
    b.is_ascii_alphanumeric() && !matches!(b.to_ascii_uppercase(), b'I' | b'L' | b'O' | b'U')
}

/// How many symbols of a token start at `start`, and where the token ends. Follows the token
/// decoder: symbols with `-` between groups, and whitespace between groups the way a person
/// retypes a code. A whitespace-separated group must be a real group (at most five symbols of the
/// alphabet), so the words after a token are not taken for it.
fn token_run(bytes: &[u8], start: usize) -> (usize, usize) {
    let mut at = start;
    let mut symbols = 0;
    let mut end = start;
    loop {
        let group_start = at;
        while bytes
            .get(at)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            at += 1;
        }
        let group = bytes[group_start..at]
            .iter()
            .filter(|b| b.is_ascii_alphanumeric())
            .count();
        if group == 0 {
            break;
        }
        symbols += group;
        end = at;
        if symbols >= TOKEN_SYMBOLS {
            break;
        }
        let spaces = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        let next = at + spaces;
        let word = bytes[next..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        if spaces == 0
            || word == 0
            || word > 5
            || !bytes[next..next + word].iter().all(|b| token_symbol(*b))
        {
            break;
        }
        at = next;
    }
    (symbols, end)
}

/// Replaces every token of 20 symbols or more behind the tag the token decoder takes
/// ([`pleochroma_net::token::TOKEN_PREFIX`]). The tag and the letters match in either case, and
/// the tag may be followed by `-`, by whitespace or by the symbols at once, because the decoder
/// accepts all of these.
fn remove_tokens(text: &str) -> String {
    let tag = pleochroma_net::token::TOKEN_PREFIX;
    // ASCII lower-casing keeps every byte offset, so positions in `lower` index `text`.
    let lower = text.to_ascii_lowercase();
    let needle = tag.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(pos) = lower[at..].find(&needle) {
        let start = at + pos;
        let after_tag = start + tag.len();
        let skipped = text.as_bytes()[after_tag..]
            .iter()
            .take_while(|b| **b == b'-' || b.is_ascii_whitespace())
            .count();
        let run_start = after_tag + skipped;
        let (symbols, end) = token_run(text.as_bytes(), run_start);
        out.push_str(&text[at..start]);
        if symbols >= 20 {
            out.push_str(tag);
            out.push_str("-[removed]");
            at = end;
        } else {
            out.push_str(&text[start..after_tag]);
            at = after_tag;
        }
    }
    out.push_str(&text[at..]);
    out
}
