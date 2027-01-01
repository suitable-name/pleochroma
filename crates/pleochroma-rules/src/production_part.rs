//! The production part of a Rust source file, for the source-text rules.
//!
//! Production code is the file without its `#[cfg(test)]` items: a whole test module, a
//! `mod tests;` line, or a single item (a `const`, a `fn` in an `impl`). A file is not cut at its
//! first `#[cfg(test)]`, because a single gated item in the middle of a file would hide the
//! production code after it. Comments and string and character literals are blanked first, so
//! braces in a literal do not end a test item and a comment that names a call does not count.
//!
//! The question here is whether any build of the product compiles an item. The evidence ledgers
//! ask another one, whether the run of a ledger compiles it ([`crate::evidence::Build`]), so a
//! `cfg` predicate has its own value there: `test` is on, and an unknown atom leaves the whole
//! predicate unknown. Both read their tokens with the same tokenizer.

use crate::{
    evidence::{
        items::arguments,
        lex::{group_len, words},
    },
    lexer::{Kind, Syntax, classify, masked},
};

/// Whether `line` starts an item with a keyword (an item that does not end at a `,`).
fn starts_with_item_keyword(line: &str) -> bool {
    const KEYWORDS: [&str; 15] = [
        "fn",
        "let",
        "impl",
        "struct",
        "enum",
        "trait",
        "mod",
        "const",
        "static",
        "use",
        "type",
        "unsafe",
        "extern",
        "async",
        "macro_rules",
    ];
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = after.trim_start();
        if rest.starts_with('(') {
            rest = rest
                .find(')')
                .map_or(rest, |end| rest[end + 1..].trim_start());
        }
    }
    let word: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    KEYWORDS.contains(&word.as_str())
}

/// The first line of the item that follows line `at`: further attributes, also over several
/// lines, and lines without code (blank, or a comment before blanking) are passed over.
fn first_item_line(lines: &[&str], mut at: usize) -> usize {
    let mut open = 0_usize;
    while at < lines.len() {
        let line = lines[at].trim_start();
        if open == 0 && !line.is_empty() && !line.starts_with("#[") {
            break;
        }
        open += line.matches('[').count();
        open = open.saturating_sub(line.matches(']').count());
        at += 1;
    }
    at
}

/// The index after the item that starts at line `start` of `lines`.
///
/// Attributes are skipped, then the item ends at a `;` outside brackets before any brace, at a
/// `,` that ends a match arm, field or parameter, or where the braces it opened close again. A
/// `}` that closes the block around the item ends the item before that line.
fn skip_item(lines: &[&str], start: usize) -> usize {
    let mut i = first_item_line(lines, start);
    let first = lines.get(i).copied().unwrap_or_default().trim_start();
    let delimited_by_comma = !starts_with_item_keyword(first);
    let is_let = first.strip_prefix("let")
        .is_some_and(|rest| rest.starts_with(char::is_whitespace));
    let (mut depth, mut brackets, mut opened) = (0_i32, 0_i32, false);
    while i < lines.len() {
        let mut done = false;
        for c in lines[i].chars() {
            match c {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' if depth == 0 && !opened => return i,
                '}' => {
                    depth -= 1;
                    done = !is_let && opened && depth <= 0;
                }
                '(' | '[' => brackets += 1,
                ')' | ']' if brackets == 0 && !opened => return i,
                ')' | ']' => brackets -= 1,
                ';' => done = (!opened || is_let) && depth == 0 && brackets <= 0,
                ',' => done = delimited_by_comma && !opened && brackets <= 0,
                _ => {}
            }
            if done {
                break;
            }
        }
        i += 1;
        if done {
            break;
        }
    }
    i
}

/// The part of `source` that a production build can compile.
///
/// Every item whose `cfg` gate is never true in a production build (see [`is_test_gate`]) is
/// removed, with the attributes that follow the gate. Comments and literals are blanked.
#[must_use]
pub fn production_part(source: &str) -> String {
    let kinds = classify(source, Syntax::Rust);
    let cleaned = masked(source, &kinds, |kind| kind == Kind::Code);
    let shipped = shipped_lines_in(source, &cleaned, &["gpu-self-test"]);
    let mut out = String::new();
    for (line, keep) in cleaned.lines().zip(shipped) {
        if keep {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// One flag per line, marking lines that ship with the given features off.
pub fn shipped_lines(source: &str, off_features: &[&str]) -> Vec<bool> {
    let kinds = classify(source, Syntax::Rust);
    let cleaned = masked(source, &kinds, |kind| kind == Kind::Code);
    shipped_lines_in(source, &cleaned, off_features)
}

fn shipped_lines_in(source: &str, cleaned: &str, off_features: &[&str]) -> Vec<bool> {
    let lines: Vec<&str> = cleaned.lines().collect();
    let originals: Vec<&str> = source.lines().collect();
    let mut shipped = vec![true; lines.len()];
    let mut pending = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if line.starts_with("#[") {
            if let Some(last) = attribute_end_line(&lines, i) {
                let first = *pending.get_or_insert(i);
                if line.starts_with("#[cfg(") && gate_is_off(&originals[i..=last].join("\n"), off_features) {
                    let next = skip_item(&lines, last + 1);
                    shipped[first..next].fill(false);
                    i = next;
                    pending = None;
                    continue;
                }
                i = last + 1;
                continue;
            }
        } else if line.is_empty() {
            let original = originals[i].trim_start();
            if original.starts_with("///") && !original.starts_with("////") {
                pending.get_or_insert(i);
            }
            i += 1;
            continue;
        }
        pending = None;
        i += 1;
    }
    shipped
}

fn attribute_end_line(lines: &[&str], start: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (offset, line) in lines[start..].iter().enumerate() {
        for (index, ch) in line.char_indices() {
            if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return line[index + 1..].trim().is_empty().then_some(start + offset);
                }
            }
        }
    }
    None
}

/// A predicate value: `False` when no production build satisfies it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Truth {
    False,
    True,
    Unknown,
}

/// An atom is false for tests and explicitly disabled features, and unknown elsewhere.
fn atom_truth(name: &str, value: Option<&str>, off_features: &[&str]) -> Truth {
    match (name, value) {
        ("test", None) => Truth::False,
        ("feature", Some(feature)) if off_features.contains(&feature) => Truth::False,
        _ => Truth::Unknown,
    }
}

/// The value of the combinator `name` over `args`.
fn combine(name: &str, args: &[Truth]) -> Truth {
    match name {
        "all" if args.contains(&Truth::False) => Truth::False,
        "all" if args.iter().all(|arg| *arg == Truth::True) => Truth::True,
        "any" if args.contains(&Truth::True) => Truth::True,
        "any" if args.iter().all(|arg| *arg == Truth::False) => Truth::False,
        "not" if args == [Truth::False] => Truth::True,
        "not" if args == [Truth::True] => Truth::False,
        _ => Truth::Unknown,
    }
}

/// The value of the predicate that starts `tokens`: an atom, `key = "value"` or a combinator
/// call.
fn predicate_value(tokens: &[String], off_features: &[&str]) -> Truth {
    let Some(name) = tokens.first() else {
        return Truth::Unknown;
    };
    match tokens.get(1).map(String::as_str) {
        Some("(") => {
            let end = 1 + group_len(&tokens[1..]);
            let inside = tokens.get(2..end - 1).unwrap_or_default();
            let values: Vec<Truth> = arguments(inside).into_iter().map(|arg| predicate_value(arg, off_features)).collect();
            combine(name, &values)
        }
        Some("=") => atom_truth(name, tokens.get(2).map(|value| value.trim_matches('"')), off_features),
        _ => atom_truth(name, None, off_features),
    }
}

/// Whether `attribute` is a `cfg` that no production build satisfies.
///
/// Its predicate evaluates to false with `test` and the `gpu-self-test` feature off and every
/// other atom unknown (three-valued: `not` of unknown is unknown). A gated module is test
/// support, not production; `any(target_arch = "wasm32", test)` is production on wasm32.
#[must_use]
pub fn is_test_gate(attribute: &str) -> bool {
    gate_is_off(attribute, &["gpu-self-test"])
}

pub fn gate_is_off(attribute: &str, off_features: &[&str]) -> bool {
    attribute
        .trim_start()
        .strip_prefix("#[cfg(")
        .is_some_and(|rest| predicate_value(&words(rest), off_features) == Truth::False)
}

#[cfg(test)]
mod tests {
    use crate::{SourceText, is_test_gate};

    #[test]
    fn test_items_leave_empty_lines_and_shipped_code_stays() {
        let local = "fn f() {\n    #[cfg(test)]\n    let _injected =\n        hold();\n    scope.spawn(work);\n}";
        let kit = "#[cfg(feature = \"ui-harness\")]\nmod kit {\n    fn a() {}\n}\nfn b() {}";
        let cases: &[(&str, &[&str], &str)] = &[
            (local, &[], "fn f() {\n\n\n\n    scope.spawn(work);\n}"),
            (kit, &["ui-harness"], "\n\n\n\nfn b() {}"),
            (kit, &[], kit),
            ("#[cfg(any(test, feature = \"ui-harness\"))]\nmod kit;\nmod b;", &["ui-harness"], "\n\nmod b;"),
            ("#[cfg(not(feature = \"ui-harness\"))]\nmod plain;", &["ui-harness"],
                "#[cfg(not(feature = \"ui-harness\"))]\nmod plain;"),
            ("#[cfg(feature = \"gpu-self-test\")]\nmod g;", &[], "#[cfg(feature = \"gpu-self-test\")]\nmod g;"),
            ("fn a(#[cfg(test)] x: u8) {}\nfn b() {}", &[], "fn a(#[cfg(test)] x: u8) {}\nfn b() {}"),
            ("#[cfg(test)]", &[], "\n"),
            ("#[cfg(test)]\nconst X: &[u8] = &[\n    1,\n];\nfn work() { scope.spawn(f); }",
                &[], "\n\n\n\nfn work() { scope.spawn(f); }"),
            ("mod a;\n#[cfg(test)]\nmod b;", &[], "mod a;\n\n\n"),
            ("fn live() {}\n/// gated item\n#[derive(Debug)]\n#[cfg(test)]\nstruct Test;\nfn ready() {}",
                &[], "fn live() {}\n\n\n\n\nfn ready() {}"),
            ("", &[], ""),
            ("fn a() {\n    #[cfg(test)]\n    let x = {\n        f()\n    }\n    .field;\n    use_this(\"text\");\n}",
                &[], "fn a() {\n\n\n\n\n\n    use_this(\"text\");\n}"),
        ];
        for &(text, off, expected) in cases {
            let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
            let kept = source.without_test_items(off);
            assert_eq!(kept.text(), expected, "{text}");
            assert_eq!(kept.text().lines().count(), source.text().lines().count(), "{text}");
        }
        let text = r##"Text { text: "#[cfg(test)]"; }"##;
        let slint = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(slint.without_test_items(&[]).text(), text);
        assert!(is_test_gate("#[cfg(feature = \"gpu-self-test\")]"));
    }
}
