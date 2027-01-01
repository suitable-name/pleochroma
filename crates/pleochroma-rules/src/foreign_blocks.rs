//! Foreign blocks that declare system functions by hand: a `link` attribute on an `extern`
//! block of a system ABI.
//!
//! The reading follows the code, not the layout: attributes may be spread over lines, stacked
//! with others, separated by comments, carried by `cfg_attr` or written inside the block.
//! Comments and literals are not code, so an example in a doc comment or a string is not found.

use std::ops::Range;

use crate::{
    check::{attribute_close, attribute_words, skip_space},
    lexer::{Kind, Syntax, classify, is_word_byte},
};

/// The ABI names under which the functions of the system libraries of Windows are declared.
const SYSTEM_ABIS: [&str; 5] = [
    "system",
    "system-unwind",
    "stdcall",
    "stdcall-unwind",
    "win64",
];

/// A foreign block of a system ABI with a `link` attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedBlock {
    /// One-based line of the `extern` keyword.
    pub line: usize,
    /// That line, trimmed.
    pub declaration: String,
}

/// The linked system-ABI foreign blocks of the Rust source `text`, in source order.
#[must_use]
pub fn linked_system_blocks(text: &str) -> Vec<LinkedBlock> {
    let kinds = classify(text, Syntax::Rust);
    let code: Vec<u8> = text
        .bytes()
        .zip(&kinds)
        .map(|(byte, &kind)| {
            if byte == b'\n' || kind == Kind::Code {
                byte
            } else {
                b' '
            }
        })
        .collect();
    let mut found = Vec::new();
    for (at, keyword) in text.match_indices("extern") {
        if !is_keyword(&code, at, keyword.as_bytes()) {
            continue;
        }
        let Some((abi, brace)) = abi_and_brace(text, &kinds, &code, at + keyword.len()) else {
            continue;
        };
        if !SYSTEM_ABIS.contains(&abi) {
            continue;
        }
        let linked = outer_attributes(&code, at)
            .into_iter()
            .chain(inner_attributes(&code, brace))
            .any(|range| links(&code[range]));
        if linked {
            let line = code[..at].split(|&byte| byte == b'\n').count();
            found.push(LinkedBlock {
                line,
                declaration: text
                    .split('\n')
                    .nth(line - 1)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            });
        }
    }
    found
}

/// Whether the code at `at` is the whole word `word`.
fn is_keyword(code: &[u8], at: usize, word: &[u8]) -> bool {
    let end = at + word.len();
    code.get(at..end) == Some(word)
        && (at == 0 || !is_word_byte(code[at - 1]))
        && code.get(end).is_none_or(|&byte| !is_word_byte(byte))
}

/// The ABI after the `extern` keyword that ends at `from`, and the position of the opening
/// brace; `None` when no block follows (`extern crate`, `extern "system" fn`).
fn abi_and_brace<'a>(
    text: &'a str,
    kinds: &[Kind],
    code: &[u8],
    from: usize,
) -> Option<(&'a str, usize)> {
    let mut start = from;
    while start < code.len()
        && (kinds[start] == Kind::Comment
            || (kinds[start] == Kind::Code && code[start].is_ascii_whitespace()))
    {
        start += 1;
    }
    let mut end = start;
    while end < code.len() && kinds[end] == Kind::Text {
        end += 1;
    }
    let abi = if start == end {
        "C"
    } else {
        text[start..end].split('"').nth(1).unwrap_or("")
    };
    let brace = skip_space(code, end);
    (code.get(brace) == Some(&b'{')).then_some((abi, brace))
}

/// `end` moved back over white space.
const fn trim_back(code: &[u8], mut end: usize) -> usize {
    while end > 0 && code[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    end
}

/// The attributes in front of the `extern` keyword at `at` (and of its `unsafe`).
fn outer_attributes(code: &[u8], at: usize) -> Vec<Range<usize>> {
    let mut end = trim_back(code, at);
    if let Some(start) = end.checked_sub("unsafe".len())
        && is_keyword(code, start, b"unsafe")
    {
        end = trim_back(code, start);
    }
    let mut found = Vec::new();
    while let Some(attribute) = attribute_before(code, end) {
        end = trim_back(code, attribute.start);
        found.push(attribute);
    }
    found
}

/// The outer attribute that ends just before `end`.
fn attribute_before(code: &[u8], end: usize) -> Option<Range<usize>> {
    let mut pos = end.checked_sub(1)?;
    if code[pos] != b']' {
        return None;
    }
    let mut depth = 0_usize;
    loop {
        match code[pos] {
            b']' => depth += 1,
            b'[' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        pos = pos.checked_sub(1)?;
    }
    let hash = trim_back(code, pos).checked_sub(1)?;
    (code[hash] == b'#').then_some(hash..end)
}

/// The inner attributes (`#![..]`) at the start of the block that opens at `brace`.
fn inner_attributes(code: &[u8], brace: usize) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = skip_space(code, brace + 1);
    while code.get(at) == Some(&b'#')
        && code.get(skip_space(code, at + 1)) == Some(&b'!')
        && let Some(close) = attribute_close(code, at)
    {
        found.push(at..close);
        at = skip_space(code, close);
    }
    found
}

/// Whether the attribute is `link(..)`, directly or through `cfg_attr`.
fn links(attribute: &[u8]) -> bool {
    let words = attribute_words(attribute);
    let carrier = words
        .first()
        .is_some_and(|word| matches!(&attribute[word.clone()], b"link" | b"cfg_attr"));
    carrier
        && words.iter().any(|word| {
            &attribute[word.clone()] == b"link"
                && attribute.get(skip_space(attribute, word.end)) == Some(&b'(')
        })
}
