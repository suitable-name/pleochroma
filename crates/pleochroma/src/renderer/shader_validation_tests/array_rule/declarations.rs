//! The function-scope `var` declarations without an initialiser, read from the WGSL tokens. The
//! IR cannot tell `var x: f32;` from an initialised one: a non-constant initialiser lowers to a
//! store. Tokens are the same however they are spaced, broken over lines or commented, and a
//! `for` initialiser is a declaration like any other.

use super::{ArrayRuleKind, ArrayRuleViolation};

/// Words and punctuation of the comment-free unit.
fn tokens(code: &str) -> Vec<&str> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut rest = code.trim_start();
    while let Some(first) = rest.chars().next() {
        let length = if is_word(first) {
            rest.find(|c: char| !is_word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        out.push(&rest[..length]);
        rest = rest[length..].trim_start();
    }
    out
}

/// The variable of the `var` at `tokens[at]` and the index of the `=` or `;` that ends its
/// declarator.
fn declarator<'a>(tokens: &[&'a str], at: usize) -> (&'a str, usize) {
    let mut next = at + 1;
    if tokens.get(next) == Some(&"<") {
        while next < tokens.len() && tokens[next] != ">" {
            next += 1;
        }
        next += 1;
    }
    let name = tokens.get(next).copied().unwrap_or_default();
    let end = tokens[next..]
        .iter()
        .position(|&token| token == "=" || token == ";")
        .map_or(tokens.len(), |offset| next + offset);
    (name, end)
}

/// Every function-scope `var` of `source` that has no initialiser.
pub(super) fn uninitialised_vars(unit: &str, source: &str) -> Vec<ArrayRuleViolation> {
    let code = super::super::perf_pins::code(source);
    let tokens = tokens(&code);
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut pending = None;
    // The function being read and the brace depth of its body.
    let mut function: Option<(&str, usize)> = None;
    for (at, &token) in tokens.iter().enumerate() {
        match token {
            "fn" => pending = tokens.get(at + 1).copied(),
            "{" => {
                depth += 1;
                if let Some(name) = pending.take() {
                    function = Some((name, depth));
                }
            }
            "}" => {
                if function.is_some_and(|(_, body)| body == depth) {
                    function = None;
                }
                depth = depth.saturating_sub(1);
            }
            "var" => {
                if let Some((name, _)) = function {
                    let (variable, end) = declarator(&tokens, at);
                    if tokens.get(end) != Some(&"=") {
                        out.push(ArrayRuleViolation {
                            unit: unit.to_owned(),
                            function: name.to_owned(),
                            kind: ArrayRuleKind::Uninitialised,
                            name: Some(variable.to_owned()),
                            ty: tokens[at..end].join(" "),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    out
}
