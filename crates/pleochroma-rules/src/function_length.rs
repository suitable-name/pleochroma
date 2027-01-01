//! The function-length rule for WGSL shaders.
//!
//! Clippy's `too_many_lines` holds Rust functions to [`MAX_FUNCTION_LINES`]; this module holds
//! the `fn` items of a `.wgsl` file to the same limit with the same counting: the lines from
//! the line of the body's opening brace to the line of its closing brace, both included, minus
//! the blank lines and the lines that hold only a comment.

use crate::{
    Breach, FUNCTION_LENGTH, MAX_FUNCTION_LINES,
    lexer::{Kind, Syntax, classify, is_word_byte, masked},
};

/// One breach per `fn` item of the WGSL text `text` whose body counts more than
/// [`MAX_FUNCTION_LINES`] lines. The breach line is the line of the `fn` keyword; the text reads
/// `fn name: N code lines (limit 100)`.
pub fn wgsl_function_length(path: &str, text: &str) -> Vec<Breach> {
    let kinds = classify(text, Syntax::Wgsl);
    let code = masked(text, &kinds, |kind| kind == Kind::Code);
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = code[at..].find("fn") {
        let start = at + found;
        let end = start + 2;
        at = end;
        let before = start == 0 || !is_word_byte(bytes[start - 1]);
        let after = end < bytes.len() && !is_word_byte(bytes[end]);
        if !(before && after) {
            continue;
        }
        let Some((open, close)) = body_span(bytes, end) else {
            continue;
        };
        at = close + 1;
        let first = line_of(bytes, open);
        let last = line_of(bytes, close);
        let counted = code
            .split('\n')
            .skip(first - 1)
            .take(last - first + 1)
            .filter(|line| !line.trim().is_empty())
            .count();
        if counted > MAX_FUNCTION_LINES {
            let name = function_name(&code[end..]);
            out.push(Breach {
                words: Vec::new(),
                path: path.to_owned(),
                line: line_of(bytes, start),
                rule: FUNCTION_LENGTH,
                text: format!("fn {name}: {counted} code lines (limit {MAX_FUNCTION_LINES})"),
            });
        }
    }
    out
}

/// The identifier that opens `rest`, after white space.
fn function_name(rest: &str) -> &str {
    let rest = rest.trim_start();
    let len = rest.bytes().take_while(|&byte| is_word_byte(byte)).count();
    &rest[..len]
}

/// One-based line of the byte at `offset`.
fn line_of(bytes: &[u8], offset: usize) -> usize {
    bytes[..offset].split(|&byte| byte == b'\n').count()
}

/// The offsets of the opening and the matching closing brace of the function body that follows
/// the `fn` keyword ending at `from`: the first brace outside the parentheses of the signature.
/// A `;` before it means the keyword does not start a function item.
fn body_span(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut parens = 0_usize;
    let mut open = None;
    for (offset, &byte) in bytes[from..].iter().enumerate() {
        match byte {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b';' if parens == 0 => return None,
            b'{' if parens == 0 => {
                open = Some(from + offset);
                break;
            }
            _ => {}
        }
    }
    let open = open?;
    let mut depth = 0_usize;
    for (offset, &byte) in bytes[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open, open + offset));
                }
            }
            _ => {}
        }
    }
    None
}
