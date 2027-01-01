//! The path-attribute rule: a module declaration never names its file with `path`.
//!
//! The module tree matches the folder tree, so `#[path = ".."]` is not used, also not as
//! `cfg_attr(.., path = "..")`. The rule reads code only: the caller passes the code view of a
//! file (strings and comments blanked), so the same text in a string, a raw string or a comment
//! is not a match.

use crate::{
    check::{attribute_close, skip_space},
    lexer::is_word_byte,
};

#[cfg(test)]
mod tests;

/// The attributes in `code` that set a module path, as `(first line, last line)` of the span
/// from the hash sign to its matching bracket: `#[path = ..]` and a `cfg_attr(..)` that has
/// `path = ..` among its attributes. `code` has strings and comments blanked.
pub fn path_attribute_lines(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut lines = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'#'
            && let Some(close) = attribute_close(bytes, at)
        {
            if sets_path(&bytes[at..close]) {
                lines.push((line_of(code, at), line_of(code, close - 1)));
            }
            at = close;
        } else {
            at += 1;
        }
    }
    lines
}

fn line_of(code: &str, offset: usize) -> usize {
    // One more line than there are line feeds before `offset`.
    code.as_bytes()[..offset]
        .split(|&byte| byte == b'\n')
        .count()
}

/// Whether the whole attribute, from the hash sign to its closing bracket, sets a module path.
fn sets_path(attribute: &[u8]) -> bool {
    let Some(open) = attribute.iter().position(|&byte| byte == b'[') else {
        return false;
    };
    attribute
        .get(open + 1..attribute.len().saturating_sub(1))
        .is_some_and(meta_sets_path)
}

/// Whether one attribute body is `path = ..`, or a `cfg_attr(..)` that emits such a body.
///
/// Only the attributes a `cfg_attr` emits are read, never its predicate, so a configuration key
/// named `path` is not a module path. A `path` argument of any other attribute sets no module
/// path either.
fn meta_sets_path(meta: &[u8]) -> bool {
    let rest = &meta[skip_space(meta, 0)..];
    let rest = rest.strip_prefix(b"r#").unwrap_or(rest);
    let end = rest
        .iter()
        .position(|&byte| !is_word_byte(byte))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    let after = &after[skip_space(after, 0)..];
    match name {
        b"path" => after.starts_with(b"=") && !after.starts_with(b"=="),
        b"cfg_attr" => emitted_attributes(after).into_iter().any(meta_sets_path),
        _ => false,
    }
}

/// The arguments of a `cfg_attr` list after its predicate, split at the commas of the list
/// itself. `list` starts at the opening parenthesis.
fn emitted_attributes(list: &[u8]) -> Vec<&[u8]> {
    if list.first() != Some(&b'(') {
        return Vec::new();
    }
    let mut arguments = Vec::new();
    let mut depth = 0_usize;
    let mut start = 1;
    for (at, &byte) in list.iter().enumerate() {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    arguments.push(&list[start..at]);
                    break;
                }
            }
            b',' if depth == 1 => {
                arguments.push(&list[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    arguments.into_iter().skip(1).collect()
}
