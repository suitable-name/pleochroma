use std::{io, path::Path};

use super::{code, walk};

fn lines_with(text: &str, needle: &str) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn test_items_leave_both_production_calls_at_their_original_lines() {
    let snippet = r##"fn before() { std::env::vars(); }
#[doc = "hidden"] #[cfg /* nested /* ] */ comment */ (test)]
pub(crate) mod checks {
    fn inner() { if true { std::env::vars(); } }
}
#[path = "unrelated.rs"]
#[cfg(test)] mod data;
#[cfg(test)] #[inline]
fn fixture<T>() where T: Copy, T: Send {
    let _ = r#"}"#;
    std::env::vars();
}
#[test]
fn another() { std::env::vars(); }
#[cfg(test)] const K: usize = { std::env::vars(); 0 };
fn after() { std::env::vars(); }"##;
    let production = code(snippet);
    assert_eq!(production.len(), snippet.len());
    assert_eq!(lines_with(&production, "std::env::vars"), [1, 16]);
    for line in production.lines().skip(1).take(14) {
        assert!(line.trim().is_empty(), "{line}");
    }
}

#[test]
fn literals_and_nested_comments_cannot_inject_or_hide_rust_items() {
    let snippet = r####"// #[cfg(test)] mod fake { std::fs::read(
/* /* nested */ std::fs::read("p"); } */
fn real<'a>(s: &'a str) {
    let _ = "escaped \" #[cfg(test)] std::fs::read( \\";
    let _ = r###"raw "## }
    std::fs::read( #[cfg(test)]"###;
    let _ = br#"std::fs::read("x")"#;
    let _ = (b'}', '\'', '☃', b"std::fs::read(", c"mod data;");
    std::fs::read(s);
    walk.cut_meets("anything");
}"####;
    let production = code(snippet);
    assert_eq!(lines_with(&production, "std::fs::read"), [9]);
    assert!(production.contains("real<'a>(s: &'a str)"));
    assert!(production.contains("cut_meets(0"));
    assert!(!production.contains("mod "));
    assert!(!production.contains("cfg"));
}

#[test]
fn conditional_code_is_kept_if_any_non_test_build_can_reach_it() {
    let snippet = r#"fn live() { if cfg!(test) { call(); } }
#[cfg(not(test))] fn native() { call(); }
#[cfg(any(test, feature = "test-fixtures"))] fn shared() { call(); }
#[cfg(all(test, feature = "extra"))] fn hidden() { call(); }
#[cfg(not(any(not(test), unix)))] fn tests_only() { call(); }
#[cfg_attr(test, test)] fn also_live() { call(); }
#[cfg_attr(not(test), cfg(test))] fn removed() { call(); }
#[cfg(not(target_arch = "wasm32"))] fn worker() { call(); }
#[cfg(target_arch = "wasm32")] fn serial() { call(); }
#[cfg(target_arch = "other")] fn other() { call(); }
#[cfg(test,)] const unsafe fn also_hidden() { call(); }
fn after() { call(); }"#;
    let production = code(snippet);
    assert_eq!(
        lines_with(&production, "call()"),
        [1, 2, 3, 6, 8, 9, 10, 12]
    );
    assert!(production.contains("cfg!(test)"));
    assert_eq!(lines_with(&production, "wasm32"), [8, 9]);
    assert!(!production.contains("test-fixtures"));
}

#[test]
fn production_follows_declarations_instead_of_filename_conventions() {
    let files = [
        (
            "src/lib.rs",
            r##"
            mod z;
            #[cfg(test)] mod fixtures;
            #[path = "bad.rs"] #[cfg(test)] mod auxiliary;
            #[cfg(test)] mod inline { mod never; }
            #[path = r#"tests/real.rs"#] pub mod ordinary;
            mod also_live { #[path = "child.rs"] pub(super) mod nested; }
            #[cfg(any(test, feature = "extra"))] mod tests_more;
            mod file_with_inner_attribute;
            // mod commented_out;
        "##,
        ),
        ("src/tests/real.rs", "fn first() { hit(); }"),
        ("src/also_live/child.rs", "fn second() { hit(); }"),
        ("src/tests_more/mod.rs", "mod sub;"),
        ("src/tests_more/sub.rs", "fn third() { hit(); }"),
        (
            "src/z.rs",
            r#"
            #[cfg(test)] #[path = "test.rs"] mod excluded;
            #[path = "side.rs"] mod sibling;
            mod child;
        "#,
        ),
        ("src/z/child.rs", "fn fourth() { hit(); }"),
        ("src/side.rs", "fn fifth() { hit(); }"),
        (
            "src/file_with_inner_attribute.rs",
            "#![cfg(test)] mod never;",
        ),
    ];
    let result = walk(|path| {
        files
            .iter()
            .find(|(name, _)| Path::new(name) == path)
            .map(|(_, text)| (*text).to_owned())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    });
    let paths: Vec<_> = result.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        paths,
        [
            "src/also_live/child.rs",
            "src/lib.rs",
            "src/side.rs",
            "src/tests/real.rs",
            "src/tests_more/mod.rs",
            "src/tests_more/sub.rs",
            "src/z.rs",
            "src/z/child.rs",
        ]
    );
    assert_eq!(
        result
            .iter()
            .filter(|(_, text)| text.contains("hit()"))
            .count(),
        5
    );
}

#[test]
#[should_panic(expected = "cannot read")]
fn unreadable_modules_do_not_fall_back_to_another_file() {
    walk(|path| {
        if path == Path::new("src/lib.rs") {
            Ok("mod a;".to_owned())
        } else if path == Path::new("src/a.rs") {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok("fn unrelated() {}".to_owned())
        }
    });
}

#[test]
#[should_panic(expected = "cannot read")]
fn missing_library_root_fails_the_scan() {
    walk(|_| Err(io::ErrorKind::NotFound.into()));
}

#[test]
#[should_panic(expected = "empty production root")]
fn empty_production_root_fails_the_scan() {
    walk(|_| Ok("// no production code\n#[cfg(test)] mod helpers;".to_owned()));
}

#[test]
#[should_panic(expected = "empty source file")]
fn empty_module_fails_the_scan() {
    walk(|path| {
        if path == Path::new("src/lib.rs") {
            Ok("mod child;".to_owned())
        } else {
            Ok(String::new())
        }
    });
}
