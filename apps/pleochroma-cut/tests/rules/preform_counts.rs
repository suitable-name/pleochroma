//! The shipped code does not build the preform's planes only to count them.
//!
//! `Preform::plane_count` gives the number without building anything. `planes()` has other,
//! right uses, so the rule looks at what happens to the list it gives.

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::{Breach, SourceText};

use crate::hits;

const RULE: &str = "preform_count";

/// The calls that build the planes and count them at once.
const DIRECT: &[&str] = &[
    "preform.planes().len()",
    "preform.planes().iter().count()",
    "preform.planes().into_iter().count()",
    "preform.planes().is_empty()",
];

/// The tokens that end the statement which gives the planes a name.
const PLANES_CALL: &[&str] = &["preform", ".", "planes", "(", ")"];

/// What can follow such a name when only the number of planes is wanted.
const COUNTS: &[&[&str]] = &[
    &[".", "len", "(", ")"],
    &[".", "is_empty", "(", ")"],
    &[".", "iter", "(", ")", ".", "count", "(", ")"],
    &[".", "into_iter", "(", ")", ".", "count", "(", ")"],
];

/// One name or one other character of the code, with its line.
struct Token<'a> {
    text: &'a str,
    line: usize,
}

#[test]
fn no_shipped_code_builds_the_preform_planes_only_to_count_them() {
    let found: Vec<Breach> = production_sources().iter().flat_map(breaches).collect();
    assert_eq!(found, [] as [Breach; 0], "ask `Preform::plane_count`");
}

#[test]
fn a_count_through_a_name_is_found_and_a_real_use_is_not() {
    let cases: &[(&str, usize)] = &[
        ("fn f() { design.preform.planes().len(); }", 1),
        ("fn f() { design.preform.planes()\n    .iter().count(); }", 1),
        ("fn f() { p.preform.planes().into_iter().count(); }", 1),
        ("fn f() { p.preform.planes().is_empty(); }", 1),
        ("fn f() { let planes = design.preform.planes(); draw(planes.len()); }", 1),
        (
            "fn f() { let planes = design.preform.planes(); \
             if planes.is_empty() { return planes.iter().count(); } }",
            1,
        ),
        ("fn f() { let mut planes = design.preform.planes(); 0..planes.len(); }", 1),
        ("fn f() { let planes = design.preform.planes(); planes.into_iter().count(); }", 1),
        ("fn f() { let planes = design.preform.planes(); mesh(&planes); planes.len() }", 0),
        ("fn f() { let planes = design.preform.planes(); }", 0),
        (
            "fn f() { let planes = design.preform.planes(); }\nfn g() { planes.len(); }",
            0,
        ),
        ("// design.preform.planes().len()", 0),
        (
            "#[cfg(test)]\nmod tests {\n    fn f() { design.preform.planes().len(); }\n}",
            0,
        ),
    ];
    for &(text, expected) in cases {
        assert_eq!(breaches(&sample(text)).len(), expected, "{text}");
    }

    let named = sample("fn f() {\n    let planes = design.preform.planes();\n    draw(planes.len());\n}");
    let places: Vec<_> = breaches(&named)
        .into_iter()
        .map(|hit| (hit.path, hit.line, hit.text))
        .collect();
    let expected = (
        "a.rs".to_owned(),
        2,
        "let planes = design.preform.planes();".to_owned(),
    );
    assert_eq!(places, [expected]);
}

fn sample(text: &str) -> SourceText {
    SourceText::new("a.rs", text)
        .unwrap_or_else(|| panic!("read sample"))
        .without_test_items(&[])
}

/// The direct forms and the counts through a name of one file.
fn breaches(source: &SourceText) -> Vec<Breach> {
    let mut found = hits(RULE, source, DIRECT);
    found.extend(counted_only(source));
    found
}

/// The names that get the preform's planes and are then only counted.
fn counted_only(source: &SourceText) -> Vec<Breach> {
    let code = source.code();
    let tokens = tokens(&code);
    let lines: Vec<_> = source.text().lines().map(str::trim).collect();
    tokens
        .iter()
        .enumerate()
        .filter(|&(at, token)| token.text == "let" && binds_counted_planes(&tokens[at + 1..]))
        .map(|(_, token)| Breach {
            path: source.path().to_owned(),
            line: token.line,
            rule: RULE,
            text: lines.get(token.line - 1).copied().unwrap_or_default().to_owned(),
            words: Vec::new(),
        })
        .collect()
}

/// Whether the `let` in front of `after_let` names the planes and they are only counted.
fn binds_counted_planes(after_let: &[Token<'_>]) -> bool {
    let skipped = usize::from(after_let.first().is_some_and(|token| token.text == "mut"));
    let Some(binding) = after_let.get(skipped..) else {
        return false;
    };
    let (Some(name), Some(end)) = (binding.first(), statement_end(binding)) else {
        return false;
    };
    let builds_planes = end
        .checked_sub(PLANES_CALL.len())
        .is_some_and(|from| starts_with(&binding[from..end], PLANES_CALL));
    builds_planes && only_counted(&binding[end + 1..], name.text)
}

/// The `;` that ends the statement, unless its block ends first.
fn statement_end(tokens: &[Token<'_>]) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate() {
        match token.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.checked_sub(1)?,
            ";" if depth == 0 => return Some(at),
            _ => {}
        }
    }
    None
}

/// Whether `name` is used up to the end of its block, and only to count.
fn only_counted(after: &[Token<'_>], name: &str) -> bool {
    let mut depth = 0_usize;
    let mut counted = false;
    for (at, token) in after.iter().enumerate() {
        match token.text {
            "{" => depth += 1,
            "}" => {
                let Some(outer) = depth.checked_sub(1) else {
                    break;
                };
                depth = outer;
            }
            text if text == name && !is_field(after, at) => {
                if !COUNTS.iter().any(|count| starts_with(&after[at + 1..], count)) {
                    return false;
                }
                counted = true;
            }
            _ => {}
        }
    }
    counted
}

/// Whether the token at `at` is a field of something else: `a.name` or `name: value`.
///
/// The second dot of a range and the `::` of a path do not make a field.
fn is_field(tokens: &[Token<'_>], at: usize) -> bool {
    let is = |index: usize, text: &str| tokens.get(index).is_some_and(|token| token.text == text);
    let after_dot = at >= 1 && is(at - 1, ".") && !(at >= 2 && is(at - 2, "."));
    let label = is(at + 1, ":") && !is(at + 2, ":");
    after_dot || label
}

fn starts_with(tokens: &[Token<'_>], wanted: &[&str]) -> bool {
    tokens.len() >= wanted.len()
        && tokens.iter().zip(wanted).all(|(token, text)| token.text == *text)
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    for (index, line) in code.lines().enumerate() {
        let mut rest = line.trim_start();
        while let Some(first) = rest.chars().next() {
            let length = if is_name(first) {
                rest.find(|ch: char| !is_name(ch)).unwrap_or(rest.len())
            } else {
                first.len_utf8()
            };
            let (text, after) = rest.split_at(length);
            found.push(Token {
                text,
                line: index + 1,
            });
            rest = after.trim_start();
        }
    }
    found
}

fn is_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}
