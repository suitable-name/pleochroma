//! Keep byte offsets and line breaks while skipping Rust comments and hiding literal operands.

#[derive(Clone, Copy)]
pub(super) struct Token<'a> {
    pub word: &'a str,
    pub start: usize,
    /// Number of tokens through the matching closer, or one for an ordinary token.
    pub span: usize,
}

impl Token<'_> {
    pub const fn end(self) -> usize {
        self.start + self.word.len()
    }
}

pub(super) fn blank(bytes: &mut [u8]) {
    for byte in bytes {
        if !matches!(*byte, b'\n' | b'\r') {
            *byte = b' ';
        }
    }
}

fn block_comment(bytes: &[u8]) -> usize {
    let mut depth = 1;
    let mut i = 2;
    while i < bytes.len() {
        match &bytes[i..] {
            [b'/', b'*', ..] => {
                depth += 1;
                i += 2;
            }
            [b'*', b'/', ..] => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    panic!("unterminated block comment");
}

fn quoted(bytes: &[u8]) -> usize {
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == bytes[0] {
            return i + 1;
        }
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    panic!("unterminated quoted literal");
}

fn literal(text: &str) -> Option<usize> {
    let body = text.strip_prefix(['b', 'c']).unwrap_or(text);
    let prefix = text.len() - body.len();
    if let Some(raw) = body.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let content = raw[hashes..].strip_prefix('"')?;
        let close = format!("\"{}", &raw[..hashes]);
        let len = content.find(&close).expect("unterminated raw literal");
        return Some(text.len() - content.len() + len + close.len());
    }
    if let Some(after) = body.strip_prefix('\'') {
        // A lifetime or label has no closing quote after its first character.
        let first = after.chars().next()?;
        if first != '\\' && !after[first.len_utf8()..].starts_with('\'') {
            return None;
        }
    } else if !body.starts_with('"') {
        return None;
    }
    Some(prefix + quoted(body.as_bytes()))
}

fn word_len(text: &str, first: char) -> usize {
    if first == '_' || first.is_alphanumeric() {
        let body = text.strip_prefix("r#").unwrap_or(text);
        text.len()
            - body
                .trim_start_matches(|c: char| c == '_' || c.is_alphanumeric())
                .len()
    } else {
        first.len_utf8()
    }
}

pub(super) fn tokens<'a>(text: &'a str, output: &mut [u8]) -> Vec<Token<'a>> {
    let mut result = Vec::new();
    let mut stack = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let first = rest.chars().next().expect("nonempty source suffix");
        if first.is_whitespace() {
            start += first.len_utf8();
            continue;
        }
        if rest.starts_with("//") || rest.starts_with("/*") {
            let len = if rest.starts_with("//") {
                rest.find('\n').unwrap_or(rest.len())
            } else {
                block_comment(rest.as_bytes())
            };
            blank(&mut output[start..start + len]);
            start += len;
            continue;
        }
        let len = literal(rest).map_or_else(
            || word_len(rest, first),
            |len| {
                blank(&mut output[start..start + len]);
                // A call with a literal argument is still a nonempty call.
                output[start] = b'0';
                len
            },
        );
        let word = &rest[..len];
        let index = result.len();
        result.push(Token {
            word,
            start,
            span: 1,
        });
        match word {
            "(" => stack.push((index, ")")),
            "[" => stack.push((index, "]")),
            "{" => stack.push((index, "}")),
            ")" | "]" | "}" => {
                let (open, expected) = stack.pop().expect("unexpected closing delimiter");
                assert_eq!(word, expected, "mismatched delimiters at byte {start}");
                result[open].span = index + 1 - open;
            }
            _ => {}
        }
        start += len;
    }
    assert!(stack.is_empty(), "unclosed delimiter");
    result
}
