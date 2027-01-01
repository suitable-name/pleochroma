//! Self-check of the rules: for every rule a breach sample and a clean sample, in memory.
//!
//! Forbidden words and spellings are built from the constants of the crate, so the source of
//! this crate stays clean under its own rules test.

use std::{fs, io, path::Path};

use super::*;

const BRIT: &str = FORBIDDEN_SPELLING;
const W_SHORT: &str = FORBIDDEN_WORDS[6];
const W_COACH: &str = FORBIDDEN_WORDS[8];
const W_PRE: &str = FORBIDDEN_WORDS[9];

const NO_LENGTH: Rules<'static> = Rules {
    length_extensions: &[],
    thread_spawn: true,
    path_attribute: false,
};

fn check(path: &str, text: &str) -> Vec<Breach> {
    check_source(path, text.as_bytes(), &Rules::DEFAULT)
}

fn clean(path: &str, text: &str) {
    let found = check(path, text);
    assert!(found.is_empty(), "clean sample {text:?} reported {found:?}");
}

/// The line of the single breach of `rule` in the sample.
fn breach_line(path: &str, text: &str, rule: &str) -> usize {
    let found = check(path, text);
    assert_eq!(found.len(), 1, "sample {text:?} reported {found:?}");
    assert_eq!(found[0].rule, rule, "sample {text:?}");
    found[0].line
}

#[test]
fn lint_attribute_breach_samples_are_found() {
    let one = "#[allow(dead_code)]\nfn f() {}\n";
    assert_eq!(breach_line("src/a.rs", one, LINT_ATTRIBUTE), 1);
    let found = check("src/a.rs", one);
    assert_eq!(found[0].text, "#[allow(dead_code)]");
    let samples = [
        ("fn f() {}\n#![expect(unused)]\n", 2),
        ("#[cfg_attr(test, allow(unused))]\nfn f() {}\n", 1),
        ("#[cfg_attr(test, expect(unused))]\nfn f() {}\n", 1),
        ("#[\n    allow(unused)\n]\nfn f() {}\n", 1),
        ("fn f() { let q = '\"'; }\n#[allow(unused)]\nfn g() {}\n", 2),
        ("// a \" quote\n#[allow(unused)]\nfn f() {}\n", 2),
        ("/* a */ #[allow(unused)]\nfn f() {}\n", 1),
        (
            "#[cfg_attr(\n    target_os = \"android\",\n    expect(clippy::x)\n)]\nfn f() {}\n",
            1,
        ),
        (
            "fn f() {}\n#![cfg_attr(\n    target_os = \"android\",\n    expect(clippy::x)\n)]\n",
            2,
        ),
        (
            "#[cfg_attr(\n    test,\n    derive(Debug),\n    allow(unused)\n)]\nstruct S;\n",
            1,
        ),
    ];
    for (text, line) in samples {
        assert_eq!(
            breach_line("src/a.rs", text, LINT_ATTRIBUTE),
            line,
            "{text:?}"
        );
    }
    // A multi-line attribute is reported as one line of text, so the lint stays readable.
    let multi = "#[cfg_attr(\r\n    test,\r\n    allow(unused)\r\n)]\r\nfn f() {}\r\n";
    let found = check("src/a.rs", multi);
    assert_eq!(found[0].text, "#[cfg_attr( test, allow(unused) )]");
}

#[test]
fn lint_attribute_clean_samples_are_not_found() {
    let samples = [
        "// #[allow(unused)]\nfn f() {}\n",
        "/// #[allow(unused)]\nfn f() {}\n",
        "//! #![allow(unused)]\n",
        "/* outer /* #[allow(unused)] */ still #[expect(x)] */\nfn f() {}\n",
        "fn f() -> &'static str { \"#[allow(unused)]\" }\n",
        r##"fn f() -> &'static str { r#"#[allow(unused)]"# }"##,
        "fn f() -> &'static [u8] { b\"#[allow(unused)]\" }\n",
        "fn f<'a>(x: &'a str) -> &'a str { x }\n#[derive(Debug)]\nstruct S;\n#[deny(unused)]\nfn g() {}\n",
        "#[allow_list]\nfn f() {}\n",
        "#[doc(alias = \"allow(x)\")]\nfn f() {}\n",
        "fn f() { let s = \"a\\\"b\"; } // #[allow(unused)]\n",
        "#[cfg_attr(\n    test,\n    ignore = \"allow(x)\"\n)]\nfn f() {}\n",
        "#[cfg_attr(\n    feature = \"serde\",\n    derive(Serialize)\n)]\nstruct S;\n",
        "#![cfg_attr(\n    docsrs,\n    doc(cfg(allowed))\n)]\n",
    ];
    for text in samples {
        clean("src/a.rs", text);
    }
}

#[test]
fn lint_attribute_is_found_after_a_byte_order_mark() {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(b"#[allow(unused)]\nfn f() {}\n");
    let found = check_source("src/a.rs", &bytes, &Rules::DEFAULT);
    let rules: Vec<&str> = found.iter().map(|b| b.rule).collect();
    assert_eq!(rules, [ENCODING, LINT_ATTRIBUTE]);
}

#[test]
fn file_length_over_the_limit_is_found() {
    let at_limit = "x\n".repeat(MAX_FILE_LINES);
    clean("src/a.rs", &at_limit);
    let over = "x\n".repeat(MAX_FILE_LINES + 1);
    assert_eq!(
        breach_line("src/a.rs", &over, FILE_LENGTH),
        MAX_FILE_LINES + 1
    );
    assert_eq!(check("src/a.rs", &over)[0].text, "801 lines (limit 800)");
    assert_eq!(
        breach_line("ui/a.slint", &over, FILE_LENGTH),
        MAX_FILE_LINES + 1
    );
    // A document is not a source file: a long README is no breach.
    clean("README.md", &over);
}

#[test]
fn file_length_extensions_are_the_callers_choice() {
    let over = "# x\n".repeat(MAX_FILE_LINES + 1);
    clean("Cargo.toml", &over);
    let rules = Rules {
        length_extensions: &["toml"],
        thread_spawn: false,
        path_attribute: false,
    };
    let found = check_source("Cargo.toml", over.as_bytes(), &rules);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rule, FILE_LENGTH);
    assert_eq!(
        check_source("src/a.rs", over.as_bytes(), &NO_LENGTH),
        Vec::<Breach>::new()
    );
}

/// A WGSL function whose body counts `lines` code lines (both brace lines included).
fn wgsl_function(lines: usize) -> String {
    format!("fn f() {{\n{}}}\n", "    x = 1.0;\n".repeat(lines - 2))
}

#[test]
fn wgsl_function_length_over_the_limit_is_found() {
    let at_limit = wgsl_function(MAX_FUNCTION_LINES);
    clean("shaders/a.wgsl", &at_limit);
    let over = wgsl_function(MAX_FUNCTION_LINES + 1);
    assert_eq!(breach_line("shaders/a.wgsl", &over, FUNCTION_LENGTH), 1);
    assert_eq!(
        check("shaders/a.wgsl", &over)[0].text,
        "fn f: 101 code lines (limit 100)"
    );
    // The rule is for shaders: the same text in a README is no breach.
    clean("README.md", &over);
}

#[test]
fn wgsl_function_length_counts_code_lines_only() {
    // 100 code lines plus blank lines, comment-only lines and a block comment: no breach.
    let body = "    x = 1.0;\n".repeat(MAX_FUNCTION_LINES - 2);
    let padded = format!(
        "// doc\nfn f(a: f32,\n     b: f32) -> f32 {{\n\n    // note\n    /* a\n       b */\n{body}\n}}\n"
    );
    clean("shaders/a.wgsl", &padded);
    // A trailing comment on a code line does not make the line blank.
    let one_more = format!("fn f() {{\n{body}    y = 2.0; // c\n}}\n");
    assert_eq!(breach_line("shaders/a.wgsl", &one_more, FUNCTION_LENGTH), 1);
    // Braces in comments and a second function do not confuse the span; each function counts alone.
    let two = format!(
        "fn a() {{\n    // }}\n{}}}\nfn b() {{\n{}}}\n",
        "    x = 1.0;\n".repeat(MAX_FUNCTION_LINES - 2),
        "    x = 1.0;\n".repeat(MAX_FUNCTION_LINES - 1)
    );
    let found = check("shaders/a.wgsl", &two);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].line, found[0].rule), (102, FUNCTION_LENGTH));
    assert!(found[0].text.starts_with("fn b: 101 "), "{found:?}");
}

#[test]
fn spelling_breach_samples_are_found() {
    let upper = BRIT.to_ascii_uppercase();
    let samples = [
        ("src/a.rs", format!("// the {BRIT} map\nfn f() {{}}\n")),
        (
            "src/a.rs",
            format!("fn f() -> &'static str {{ \"{upper}\" }}\n"),
        ),
        ("src/a.rs", format!("// the `x_{BRIT}` and the {BRIT}\n")),
        ("src/a.rs", format!("// rough-{BRIT} fit\n")),
        (
            "src/a.rs",
            format!("fn f() -> &'static str {{ \"`x_{BRIT}`\" }}\n"),
        ),
        ("ui/a.slint", format!("// the `x_{BRIT}` and the {BRIT}\n")),
        ("docs/a.md", format!("The {BRIT} of a stone.\n")),
        ("ui/a.slint", format!("// {BRIT}\n")),
        ("ui/a.slint", format!("Text {{ text: \"{BRIT}\"; }}\n")),
        ("Cargo.toml", format!("description = \"{BRIT}\"\n")),
        ("shaders/a.wgsl", format!("// {BRIT}\n")),
    ];
    for (path, text) in samples {
        assert_eq!(breach_line(path, &text, SPELLING), 1, "{path}: {text:?}");
    }
}

#[test]
fn spelling_clean_samples_are_not_found() {
    clean(
        "src/a.rs",
        "// the color map\nfn f() -> &'static str { \"color\" }\n",
    );
    clean(
        "src/a.rs",
        &format!("// see `fit_{BRIT}` and [`Camera{BRIT}`](super::fit_{BRIT})\nfn f() {{}}\n"),
    );
    clean(
        "src/a.rs",
        &format!("/// the `{BRIT}s[row]` table\nfn f() {{}}\n"),
    );
    clean("ui/a.slint", &format!("// see `fit_{BRIT}` here\n"));
    clean("src/a.rs", &format!("fn {BRIT}_map() {{}}\n"));
    clean("ui/a.slint", &format!("export component {BRIT}Box {{}}\n"));
    clean("docs/a.md", "The color of a stone.\n");
    clean("Cargo.toml", "name = \"x\"\n");
}

#[test]
fn wording_breach_samples_are_found() {
    for word in FORBIDDEN_WORDS {
        let upper = word.to_ascii_uppercase();
        let samples = [
            ("docs/a.md", format!("Text about {upper}.\n")),
            ("README.md", format!("Text about {word}.\nMore.\n")),
        ];
        for (path, text) in samples {
            assert_eq!(breach_line(path, &text, WORDING), 1, "{path}: {text:?}");
        }
    }
}

/// Every term, the physics terms included, is checked in Rust strings, doc comments,
/// Slint strings and manifest descriptions.
#[test]
fn wording_is_checked_in_strings_comments_and_manifest_descriptions() {
    for word in FORBIDDEN_WORDS {
        let upper = word.to_ascii_uppercase();
        let rust_samples = [
            ("src/a.rs", format!("//! about {word}\nfn f() {{}}\n"), 1),
            (
                "src/a.rs",
                format!("fn f() {{}}\n/// about {word}.\nfn g() {{}}\n"),
                2,
            ),
            (
                "src/a.rs",
                format!("fn f() -> &'static str {{ \"{word} here\" }}\n"),
                1,
            ),
        ];
        for (path, text, line) in rust_samples {
            assert_eq!(breach_line(path, &text, WORDING), line, "{path}: {text:?}");
        }
        let surface_samples = [
            ("ui/a.slint", format!("Text {{ text: \"{upper}\"; }}\n"), 1),
            (
                "Cargo.toml",
                format!(
                    "[package]\nname = \"x\"\ndescription = \"About {word}\"\n[lints]\nworkspace = true\n"
                ),
                3,
            ),
        ];
        for (path, text, line) in surface_samples {
            assert_eq!(breach_line(path, &text, WORDING), line, "{path}: {text:?}");
        }
    }
}

#[test]
fn a_manifest_can_breach_both_the_wording_and_workspace_lint_rules() {
    let text = format!("[package]\nname = \"x\"\ndescription = \"About {W_SHORT}\"\n");
    let found = check("Cargo.toml", &text);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|b| b.rule == WORDING && b.line == 3));
    assert!(found.iter().any(|b| b.rule == LINTS_TABLE && b.line == 1));
}

#[test]
fn wording_is_not_checked_in_identifiers_plain_comments_code_spans_or_other_manifest_keys() {
    for word in FORBIDDEN_WORDS {
        let ident = word.replace(' ', "_");
        clean("src/a.rs", &format!("// about {word}\nfn f() {{}}\n"));
        clean("src/a.rs", &format!("//// about {word}\nfn f() {{}}\n"));
        clean("ui/a.slint", &format!("// {word}\n"));
        clean("src/a.rs", &format!("fn {ident}() {{}}\n"));
        clean(
            "src/a.rs",
            &format!("/// the `{word}` field\nfn f() {{}}\n"),
        );
        clean("ui/a.slint", &format!("property <int> {ident}: 0;\n"));
    }
}

#[test]
fn wording_clean_samples_are_not_found() {
    clean("src/a.rs", &format!("fn f() {{ let {W_SHORT} = 1; }}\n"));
    clean(
        "src/a.rs",
        &format!("/// {W_PRE}max, mail and the {W_SHORT}rport\n"),
    );
    clean("src/a.rs", &format!("fn f() {{ let {W_COACH}s = 1; }}\n"));
    clean("ui/a.slint", &format!("component {W_SHORT} {{}}\n"));
    clean("docs/a.md", "Plain text about a color.\n");
    for word in FORBIDDEN_WORDS {
        clean("Cargo.toml", &format!("name = \"{word}\"\n"));
        clean("Cargo.toml", &format!("keywords = [\"{word}\"]\n"));
    }
}

#[test]
fn encoding_breach_samples_are_found() {
    let mut bom = b"\xEF\xBB\xBF".to_vec();
    bom.extend_from_slice(b"fn f() {}\n");
    let found = check_source("src/a.rs", &bom, &Rules::DEFAULT);
    assert_eq!(
        (found.len(), found[0].rule, found[0].line),
        (1, ENCODING, 1)
    );
    let bad = check_source("src/a.rs", b"fn f() {}\n\xFF\n", &Rules::DEFAULT);
    assert_eq!((bad.len(), bad[0].rule, bad[0].line), (1, ENCODING, 2));
    assert_eq!(breach_line("docs/a.md", "a\r\nb\n", ENCODING), 2);
    assert_eq!(breach_line("docs/a.md", "a\nb\r\nc\n", ENCODING), 2);
}

#[test]
fn encoding_clean_samples_are_not_found() {
    clean("docs/a.md", "a\nb\n");
    clean("docs/a.md", "a\r\nb\r\n");
    clean("docs/a.md", "a\nb");
    clean("src/a.rs", "fn f() {} // caf\u{e9}\n");
}

#[test]
fn thread_spawn_breach_samples_are_found() {
    let samples = [
        ("fn f() { std::thread::spawn(|| {}); }\n", 1),
        ("use std::thread;\nfn f() { thread::spawn(|| {}); }\n", 2),
    ];
    for (text, line) in samples {
        let found = check_source("src/a.rs", text.as_bytes(), &NO_LENGTH);
        assert_eq!(found.len(), 1, "{text:?}");
        assert_eq!((found[0].rule, found[0].line), (THREAD_SPAWN, line));
    }
}

#[test]
fn thread_spawn_clean_samples_are_not_found() {
    let samples = [
        "// thread::spawn(f)\nfn f() {}\n",
        "fn f() -> &'static str { \"thread::spawn\" }\n",
        "fn f() { std::thread::Builder::new().spawn(|| {}); }\n",
        "fn f() { my_thread::spawn(x); thread::spawn_scoped(y); }\n",
    ];
    for text in samples {
        let found = check_source("src/a.rs", text.as_bytes(), &NO_LENGTH);
        assert!(found.is_empty(), "{text:?}: {found:?}");
    }
    clean("src/a.rs", "fn f() { std::thread::spawn(|| {}); }\n");
}

fn sample_breach() -> Breach {
    Breach {
        words: Vec::new(),
        path: "src/a.rs".to_owned(),
        line: 3,
        rule: LINT_ATTRIBUTE,
        text: "#[allow(x)]".to_owned(),
    }
}

const fn sample_allow(text: &'static str, reason: &'static str) -> Allow {
    Allow {
        path: "src/a.rs",
        rule: LINT_ATTRIBUTE,
        text,
        reason,
    }
}

#[test]
fn allow_list_covers_a_matching_breach() {
    let allow = [sample_allow("#[allow(x)]", "kept on purpose")];
    assert_eq!(evaluate(&[sample_breach()], &allow), Vec::<String>::new());
    assert_breaches_allowed(&[sample_breach()], &allow);
}

#[test]
fn allow_list_entry_that_matches_nothing_fails() {
    let allow = [sample_allow("#[allow(x)]", "kept on purpose")];
    let problems = evaluate(&[], &allow);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("matches no breach"), "{problems:?}");
    let other = [sample_allow("#[allow(y)]", "kept on purpose")];
    let problems = evaluate(&[sample_breach()], &other);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("src/a.rs:3: LINT_ATTRIBUTE"));
    assert!(problems[1].contains("matches no breach"));
}

#[test]
fn allow_list_entry_without_a_reason_fails() {
    let allow = [sample_allow("#[allow(x)]", "  ")];
    let problems = evaluate(&[sample_breach()], &allow);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("without a reason"), "{problems:?}");
}

#[test]
fn breaches_are_listed_sorted() {
    let mut later = sample_breach();
    later.line = 9;
    let problems = evaluate(&[later, sample_breach()], &[]);
    assert!(
        problems[0].contains(":3:") && problems[1].contains(":9:"),
        "{problems:?}"
    );
}

#[test]
#[should_panic(expected = "1 rules problem(s)")]
fn assert_helper_fails_on_an_uncovered_breach() {
    assert_breaches_allowed(&[sample_breach()], &[]);
}

fn write(base: &Path, rel: &str, text: &str) {
    let path = base.join(rel);
    fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
    fs::write(path, text).expect("write file");
}

#[test]
fn walker_uses_the_given_roots_and_skips_target_and_hidden_directories() {
    let base =
        std::env::temp_dir().join(format!("pleochroma-rules-selftest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let attr = "#[allow(unused)]\nfn f() {}\n";
    let spawn = "fn f() { std::thread::spawn(|| {}); }\n";
    write(&base, "src/lib.rs", "mod a;\nmod sub {\n    mod b;\n}\nmod target {\n    mod c;\n}\n");
    write(&base, "src/target/c.rs", "fn f() {}\n");
    write(&base, "src/a.rs", spawn);
    write(&base, "src/sub/b.rs", attr);
    write(&base, "src/data.bin", attr);
    write(&base, "src/.hidden/c.rs", attr);
    write(&base, "target/x.rs", attr);
    write(&base, "tests/t.rs", spawn);
    write(&base, "docs/p.yml", "name: x\n");
    write(&base, "extra.iss", "x\n");

    let scan = Scan::new(&base).dir("src").dir("tests").file("extra.iss");
    let files = scan.walk().expect("walk");
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "extra.iss",
            "src/a.rs",
            "src/lib.rs",
            "src/sub/b.rs",
            "src/target/c.rs",
            "tests/t.rs"
        ]
    );
    assert_eq!(files[1].text(), Some(spawn));

    let found = scan.check().expect("check");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].path.as_str(), found[0].rule),
        ("src/sub/b.rs", LINT_ATTRIBUTE)
    );

    let found = scan.forbid_thread_spawn_in("tests").check().expect("check");
    let hit: Vec<(&str, &str)> = found.iter().map(|b| (b.path.as_str(), b.rule)).collect();
    assert_eq!(
        hit,
        [
            ("src/sub/b.rs", LINT_ATTRIBUTE),
            ("tests/t.rs", THREAD_SPAWN)
        ]
    );

    let more = Scan::new(&base).dir("docs").with_extensions(&["yml"]);
    assert_eq!(more.walk().expect("walk").len(), 1);
    assert_eq!(
        Scan::new(&base).dir("docs").walk().expect("walk"),
        Vec::<SourceFile>::new()
    );

    // The three files of `src` besides `lib.rs`, the module folder `target` among them, and
    // `tests/t.rs`.
    let standard = Scan::standard(&base).walk().expect("walk");
    assert_eq!(standard.len(), 5);
    // A walk of the base itself leaves Cargo's `target` out and keeps the module folder.
    let whole = Scan::new(&base).dir(".").walk().expect("walk");
    assert_eq!(whole, standard);
    assert!(Scan::new(&base).dir("missing").check().is_err());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn scan_reports_an_unwired_file_but_not_a_file_root() {
    let base = std::env::temp_dir().join(format!("pleochroma-rules-wiring-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    write(&base, "src/lib.rs", "mod a;\n");
    write(&base, "src/a.rs", "fn f() {}\n");
    write(&base, "src/stray.rs", "fn g() {}\n");
    write(&base, "extra.rs", "fn h() {}\n");
    let found = Scan::new(&base)
        .dir("src")
        .file("extra.rs")
        .check()
        .expect("check");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].path.as_str(), found[0].rule, found[0].line),
        ("src/stray.rs", UNWIRED_FILE, 1)
    );
    assert_eq!(found[0].text, "not reached by any mod declaration");
    let _ = fs::remove_dir_all(&base);
}

/// The paths that the wiring rule reports for an in-memory tree.
fn unwired(files: &[(&str, &str)]) -> Vec<String> {
    let list: Vec<SourceFile> = files
        .iter()
        .map(|(path, text)| SourceFile::new((*path).to_owned(), text.as_bytes().to_vec()))
        .collect();
    wiring::unwired_files(&list, &[], &[])
        .into_iter()
        .map(|breach| breach.path)
        .collect()
}

/// A crate root named with `Scan::module_root` (a `[lib] path` outside `src`) wires the files
/// beside it, and a file no declaration reaches stays unwired; without the root the whole
/// folder is unwired.
#[test]
fn a_named_module_root_wires_the_files_beside_it() {
    let base = std::env::temp_dir().join(format!("pleochroma-rules-root-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    write(&base, "build/lib.rs", "mod a;\nmod b;\n");
    write(&base, "build/a.rs", "fn f() {}\n");
    write(&base, "build/b.rs", "mod c;\n");
    write(&base, "build/b/c.rs", "fn g() {}\n");
    write(&base, "build/stray.rs", "fn h() {}\n");
    let paths = |scan: &Scan| -> Vec<String> {
        scan.check()
            .expect("check")
            .into_iter()
            .filter(|breach| breach.rule == UNWIRED_FILE)
            .map(|breach| breach.path)
            .collect()
    };
    assert_eq!(
        paths(&Scan::new(&base).dir("build").module_root("build/lib.rs")),
        ["build/stray.rs"]
    );
    assert_eq!(paths(&Scan::new(&base).dir("build")).len(), 5);
    let _ = fs::remove_dir_all(&base);
}

/// The wiring rule follows the folder tree only; the file a `#[path]`
/// attribute names is unwired.
#[test]
fn wiring_breach_samples_are_found() {
    let stray = [
        ("src/lib.rs", "mod a;\n"),
        ("src/a.rs", ""),
        ("src/stray.rs", ""),
    ];
    assert_eq!(unwired(&stray), ["src/stray.rs"]);
    let wrong_place = [
        ("src/lib.rs", "mod a;\n"),
        ("src/a.rs", "mod b;\n"),
        ("src/b.rs", ""),
    ];
    assert_eq!(unwired(&wrong_place), ["src/b.rs"]);
    let inline_place = [("src/lib.rs", "mod a { mod b; }\n"), ("src/b.rs", "")];
    assert_eq!(unwired(&inline_place), ["src/b.rs"]);
    // A `#[path]` attribute is not followed: the module is looked up by its name, and the
    // file the attribute names is unwired.
    let by_name = [
        ("src/lib.rs", "#[path = \"gen/x_impl.rs\"]\nmod x;\n"),
        ("src/gen/x_impl.rs", ""),
        ("src/x.rs", ""),
    ];
    assert_eq!(unwired(&by_name), ["src/gen/x_impl.rs"]);
    let nested_tests = [
        ("src/lib.rs", "mod pool;\n"),
        ("src/pool.rs", ""),
        ("src/pool/tests/x.rs", ""),
    ];
    assert_eq!(unwired(&nested_tests), ["src/pool/tests/x.rs"]);
    let masked = [
        (
            "src/lib.rs",
            "// mod a;\n/* mod b; */\nconst S: &str = \"mod c;\";\n",
        ),
        ("src/a.rs", ""),
        ("src/b.rs", ""),
        ("src/c.rs", ""),
    ];
    assert_eq!(unwired(&masked), ["src/a.rs", "src/b.rs", "src/c.rs"]);
}

#[test]
fn wiring_clean_samples_are_not_found() {
    let samples: [&[(&str, &str)]; 6] = [
        &[
            ("src/lib.rs", "mod a;\n"),
            ("src/a/mod.rs", "pub mod b;\n"),
            ("src/a/b.rs", ""),
        ],
        &[
            ("src/lib.rs", "mod a;\n"),
            ("src/a.rs", "pub mod b;\n"),
            ("src/a/b.rs", "mod c;\n"),
            ("src/a/b/c.rs", ""),
        ],
        &[
            ("src/lib.rs", "mod a {\n    mod b;\n}\n"),
            ("src/a/b.rs", ""),
        ],
        &[
            ("src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
            ("src/tests.rs", ""),
        ],
        &[
            ("src/main.rs", "mod m;\n"),
            ("src/m.rs", ""),
            ("src/bin/tool.rs", "mod h;\n"),
            ("src/bin/h.rs", ""),
            ("src/bin/multi/main.rs", ""),
            ("build.rs", ""),
        ],
        &[
            ("tests/it.rs", "mod common;\n"),
            ("tests/common/mod.rs", ""),
            ("benches/b.rs", ""),
            ("examples/e/main.rs", ""),
        ],
    ];
    for sample in samples {
        assert!(unwired(sample).is_empty(), "{sample:?}");
    }
}

fn words(path: &str, text: &str) -> Vec<(usize, String)> {
    code_identifiers(path, text)
}

#[test]
fn code_identifiers_finds_a_name_in_code() {
    let text = "struct S {\n    old_name: f64,\n}\nfn f(s: &S) -> f64 { s.old_name * 2.0 }\n";
    let found = words("src/a.rs", text);
    let lines: Vec<usize> = found
        .iter()
        .filter(|(_, word)| word == "old_name")
        .map(|(line, _)| *line)
        .collect();
    assert_eq!(lines, [2, 4]);
    assert!(found.iter().all(|(_, word)| word != "2"));
    let slint = words("ui/a.slint", "property <int> old_name: 1;\n");
    assert!(slint.contains(&(1, "old_name".to_owned())));
}

/// The member list is the one of the `[workspace]` table, in its order. Fails when a
/// comment or another table supplies a member, or when a broken list still gives members.
#[test]
fn members_of_reads_the_quoted_entries() {
    let manifest = concat!(
        "# members = [\"in-a-comment\"]\n",
        "[package.metadata.x]\nmembers = [\"other-table\"]\n",
        "[workspace]\n# members = [\"also-a-comment\"]\n",
        "default-members = [\"a\"]\n",
        "members = [\n    \"b/two\", # \"not-me\"\n    \"a\",\n]\n",
    );
    assert_eq!(
        members_of(manifest),
        Some(vec!["b/two".to_owned(), "a".to_owned()])
    );
    assert_eq!(
        members_of("[workspace]\nmembers = []\n"),
        Some(Vec::<String>::new())
    );
    for broken in [
        "[workspace]\n",
        "[package]\nmembers = [\"a\"]\n",
        "[workspace]\nmembers = [\"a\",\n",
        "[workspace]\nmembers = [\"a\", 2]\n",
        "[workspace]\nmembers = \"a\"\n",
        "[workspace]\nmembers = [a]\n",
    ] {
        assert_eq!(members_of(broken), None, "{broken:?}");
    }
}

/// A manifest that cannot be read keeps its read error, one without a list is invalid
/// data, and the root manifest of this workspace gives the entries written in it. Fails when
/// one of the two errors is turned into the other or into an empty list.
#[test]
fn workspace_members_tells_a_missing_manifest_from_a_broken_one() {
    let base =
        std::env::temp_dir().join(format!("pleochroma-rules-members-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("a fixture folder");
    let kind = || workspace_members(&base).map_err(|error| error.kind());
    assert_eq!(kind(), Err(io::ErrorKind::NotFound));
    fs::write(base.join("Cargo.toml"), "[workspace]\n").expect("a manifest");
    assert_eq!(kind(), Err(io::ErrorKind::InvalidData));
    fs::write(
        base.join("Cargo.toml"),
        "[workspace]\nmembers = [\"x\", \"y\"]\n",
    )
    .expect("a manifest");
    assert_eq!(kind(), Ok(vec!["x".to_owned(), "y".to_owned()]));
    let _ = fs::remove_dir_all(&base);

    // The root manifest, read a second way: the lines between the two brackets of its list.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join("Cargo.toml")).expect("the root manifest");
    let listed: Vec<String> = text
        .lines()
        .skip_while(|line| *line != "members = [")
        .skip(1)
        .take_while(|line| *line != "]")
        .filter_map(|line| line.split('"').nth(1).map(str::to_owned))
        .collect();
    assert!(
        listed
            .iter()
            .any(|member| member == "crates/pleochroma-rules"),
        "{listed:?}"
    );
    assert_eq!(workspace_members(&root).expect("the member list"), listed);
}

#[test]
fn code_view_keeps_code_and_lines_and_blanks_the_rest() {
    let text = "let a = \"x\"; // c\n/* d\n e */ f();\n";
    let view = code_view("src/a.rs", text);
    assert_eq!(view.lines().count(), text.lines().count());
    assert!(view.contains("let a =") && view.contains("f();"));
    assert!(!view.contains('x') && !view.contains('c') && !view.contains('d'));
    assert_eq!(code_view("notes.md", text), "");
}

#[test]
fn code_identifiers_ignores_comments_and_strings() {
    let text = concat!(
        "// old_name in a comment\n",
        "/// old_name in a doc\n",
        "/* old_name\n   in a block */\n",
        "const KEY: &str = \"old_name\";\n",
        "const RAW: &str = r#\"old_name\"#;\n",
        "#[serde(rename = \"old_name\")]\n",
        "fn f() {}\n",
    );
    let found = words("src/a.rs", text);
    assert!(
        found.iter().all(|(_, word)| word != "old_name"),
        "{found:?}"
    );
    assert!(found.contains(&(8, "f".to_owned())), "{found:?}");
    assert_eq!(
        words("notes.md", "old_name\n"),
        Vec::<(usize, String)>::new()
    );
}
