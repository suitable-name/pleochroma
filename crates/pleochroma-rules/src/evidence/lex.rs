//! A small Rust tokenizer. Comments vanish and every literal stays one token.

/// The length of the block comment at the start of `text`, nesting included.
fn block_comment(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut offset = 0;
    while offset < bytes.len() {
        if bytes[offset..].starts_with(b"/*") {
            depth += 1;
            offset += 2;
        } else if bytes[offset..].starts_with(b"*/") {
            depth -= 1;
            offset += 2;
            if depth == 0 {
                return offset;
            }
        } else {
            offset += 1;
        }
    }
    text.len()
}

/// The length of the string or character literal at the start of `text`, if there is one.
fn literal(text: &str) -> Option<usize> {
    let rest = text.strip_prefix(['b', 'c']).unwrap_or(text);
    if let Some(raw) = rest.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let body = raw[hashes..].strip_prefix('"')?;
        let close = format!("\"{}", &raw[..hashes]);
        let end = body.find(&close)? + close.len();
        return Some(text.len() - body.len() + end);
    }
    let quote = rest.chars().next()?;
    if quote == '\'' {
        // A label or a lifetime is not a character literal.
        let first = rest[1..].chars().next()?;
        if first != '\\' && !rest[1 + first.len_utf8()..].starts_with('\'') {
            return None;
        }
    } else if quote != '"' {
        return None;
    }
    let mut chars = rest.char_indices().skip(1);
    while let Some((index, found)) = chars.next() {
        if found == quote {
            return Some(text.len() - rest.len() + index + 1);
        }
        if found == '\\' {
            chars.next();
        }
    }
    Some(text.len())
}

/// The tokens of `text`: identifiers, literals and single punctuation characters.
pub fn words(text: &str) -> Vec<String> {
    words_with_lines(text)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

/// [`words`], each with the 1-based line it starts on.
pub fn words_with_lines(mut text: &str) -> Vec<(String, usize)> {
    let mut result = Vec::new();
    let mut line = 1;
    loop {
        let trimmed = text.trim_start();
        line += text[..text.len() - trimmed.len()].matches('\n').count();
        text = trimmed;
        let Some(first) = text.chars().next() else {
            return result;
        };
        let (length, token) = if text.starts_with("//") {
            (text.find('\n').unwrap_or(text.len()), false)
        } else if text.starts_with("/*") {
            (block_comment(text), false)
        } else {
            let length = literal(text).unwrap_or_else(|| {
                let left = text.trim_start_matches(|c: char| c == '_' || c.is_alphanumeric());
                (text.len() - left.len()).max(first.len_utf8())
            });
            (length, true)
        };
        let (word, rest) = text.split_at(length);
        if token {
            result.push((word.to_owned(), line));
        }
        line += word.matches('\n').count();
        text = rest;
    }
}

/// Whether `token`, followed by `next`, is a comma that only ends a list.
pub fn trailing_comma(token: &str, next: Option<&str>) -> bool {
    token == "," && matches!(next, Some(")" | "]" | "}"))
}

/// [`words`] without trailing commas, so that a wrapped call compares equal to a short one.
pub fn normalized(tokens: &[String]) -> Vec<&str> {
    let mut kept = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !trailing_comma(token, tokens.get(index + 1).map(String::as_str)) {
            kept.push(token.as_str());
        }
    }
    kept
}

/// Where `snippet` starts in `body`, compared token by token.
pub fn position(body: &[String], snippet: &str) -> Option<usize> {
    let wanted_tokens = words(snippet);
    let wanted = normalized(&wanted_tokens);
    if wanted.is_empty() {
        return None;
    }
    normalized(body)
        .windows(wanted.len())
        .position(|window| window == wanted)
}

/// The length of the token group that starts at `tokens[0]`: one token or a bracketed run.
pub fn group_len(tokens: &[String]) -> usize {
    let mut depth = 0_i32;
    for (index, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" => depth -= 1,
            _ => {}
        }
        if depth <= 0 {
            return index + 1;
        }
    }
    tokens.len().max(1)
}

#[test]
fn every_token_knows_its_line() {
    let tokens = words_with_lines("a\n/* b\n */ c \"d\ne\" f // g\n\nh");
    let found: Vec<_> = tokens
        .iter()
        .map(|(word, line)| (word.as_str(), *line))
        .collect();
    assert_eq!(
        found,
        [("a", 1), ("c", 3), ("\"d\ne\"", 3), ("f", 4), ("h", 6)]
    );
}

#[test]
fn comments_vanish_and_literals_stay_whole() {
    let tokens = words("a /* /* x */ y */ \"// not {\" // tail\n'{' <'a>");
    assert_eq!(tokens, ["a", "\"// not {\"", "'{'", "<", "'", "a", ">"]);
}
