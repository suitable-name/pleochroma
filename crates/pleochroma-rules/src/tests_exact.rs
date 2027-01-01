//! Self-check of the exactness rules: allow entries, wording forms, lint-silencing routes,
//! the manifest table, lone carriage returns, and the doc of the checker's own entry points.
//!
//! Forbidden words are built from parts, so the source of this crate stays clean under its
//! own rules test.

use super::*;

fn check(path: &str, text: &str) -> Vec<Breach> {
    check_source(path, text.as_bytes(), &Rules::DEFAULT)
}

fn of_rule(path: &str, bytes: &[u8], rule: &str) -> Vec<Breach> {
    check_source(path, bytes, &Rules::DEFAULT)
        .into_iter()
        .filter(|breach| breach.rule == rule)
        .collect()
}

fn sample_breach(line: usize) -> Breach {
    Breach {
        path: "src/a.rs".to_owned(),
        line,
        rule: LINT_ATTRIBUTE,
        text: "#[expect(dead_code)]".to_owned(),
        words: Vec::new(),
    }
}

/// One allow entry covers exactly one breach.
#[test]
fn one_allow_entry_covers_exactly_one_breach() {
    let breach = sample_breach(3);
    let twin = sample_breach(9);
    let entry = Allow {
        path: "src/a.rs",
        rule: LINT_ATTRIBUTE,
        text: "#[expect(dead_code)]",
        reason: "sample",
    };
    assert_eq!(
        evaluate(std::slice::from_ref(&breach), &[entry]),
        [] as [String; 0]
    );
    assert_eq!(
        evaluate(&[breach.clone(), twin.clone()], &[entry]),
        vec![twin.to_string()]
    );
    assert_eq!(
        evaluate(&[breach.clone(), twin], &[entry, entry]),
        [] as [String; 0]
    );
    let surplus = evaluate(&[breach], &[entry, entry]);
    assert_eq!(surplus.len(), 1, "{surplus:?}");
    assert!(
        surplus[0].starts_with("allow-list entry matches no breach"),
        "{surplus:?}"
    );
}

fn wording_lines(path: &str, text: &str) -> Vec<usize> {
    of_rule(path, text.as_bytes(), WORDING)
        .iter()
        .map(|breach| breach.line)
        .collect()
}

/// The wording rule finds every form of a forbidden word, also hyphenated and wrapped
/// over a line break.
#[test]
fn wording_finds_word_forms_hyphens_and_phrases_over_a_line_break() {
    let stem = concat!("fluor", "esc");
    let coach = concat!("train", "er");
    let (machine, learning) = ("machine", "learning");
    let uv = "uv";
    let violet = concat!("ultra", "violet");
    let breaches = [
        (format!("the stones {stem}e in the dark\n"), 1),
        (format!("a {stem}ing stone\n"), 1),
        (format!("it {stem}ed\n"), 1),
        (format!("two {coach}s ran\n"), 1),
        (format!("a {machine}-{learning} model\n"), 1),
        (format!("a {machine}\n{learning} model\n"), 1),
        (format!("under {uv} light\n"), 1),
        (format!("under {} Light\n", uv.to_uppercase()), 1),
        (format!("under {uv}\nlamps\n"), 1),
        (format!("an {violet}-light source\n"), 1),
        (
            format!("first line\n\nthe {machine}   {learning} part\n"),
            3,
        ),
    ];
    for (text, line) in &breaches {
        assert_eq!(wording_lines("x.md", text), vec![*line], "sample {text:?}");
    }
    let clean = [
        format!("resonances in the {violet}.\n"),
        format!("strongly dichroic in the {violet} and blue edge\n"),
        format!("the {} edge at 300 nm\n", uv.to_uppercase()),
        "the retrained eye\n".to_owned(),
        "a maintainer\n".to_owned(),
        format!("the washing {machine}. {} is fun.\n", "Learning"),
    ];
    for text in &clean {
        assert!(
            wording_lines("x.md", text).is_empty(),
            "clean sample {text:?}"
        );
    }
    for text in [
        format!("//! a {machine}-{learning} model\n"),
        format!("fn f() -> &'static str {{ \"a {machine}-{learning} model\" }}\n"),
    ] {
        assert_eq!(wording_lines("x.rs", &text), vec![1], "{text:?}");
    }
    // A physics term is a breach in a Slint string and in a Rust doc comment or string; a plain
    // comment and a code span stay clean.
    let slint = format!("Text {{ text: \"the stones {stem}e\"; }}\n");
    assert_eq!(wording_lines("x.slint", &slint), vec![1]);
    for text in [
        format!("/// the stones {stem}e\n"),
        format!("fn f() -> &'static str {{ \"the stones {stem}e\" }}\n"),
    ] {
        assert_eq!(wording_lines("x.rs", &text), vec![1], "{text:?}");
    }
    for text in [
        format!("// the stones {stem}e\n"),
        format!("/// the `{stem}e` stones\n"),
    ] {
        assert!(wording_lines("x.rs", &text).is_empty(), "{text:?}");
    }
}

fn file_entry(path: &'static str, term: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason: "physics module",
    }
}

fn word_breach(path: &str, line: usize, word: &str, text: &str) -> Breach {
    Breach {
        path: path.to_owned(),
        line,
        rule: WORDING,
        text: text.to_owned(),
        words: vec![word.to_owned()],
    }
}

/// A file-scope entry covers every hit of its term in its file, and nothing in another
/// file or for another term.
#[test]
fn a_file_scope_entry_covers_its_term_in_its_file_only() {
    let hits = [
        word_breach("a.rs", 1, "emission", "/// The Emission of a stone."),
        word_breach("a.rs", 7, "emission", "/// more emission here"),
        word_breach("a.rs", 9, "other", "/// the other term"),
        word_breach("b.rs", 2, "emission", "/// emission in another file"),
    ];
    let problems = evaluate_with_files(&hits, &[], &[file_entry("a.rs", "emission")]);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("a.rs:9:"), "{problems:?}");
    assert!(problems[1].starts_with("b.rs:2:"), "{problems:?}");
}

/// A file-scope entry that covers no breach, or has no reason, is a failure.
#[test]
fn a_stale_file_scope_entry_is_reported() {
    let hits = [word_breach("a.rs", 1, "emission", "/// emission")];
    let stale = evaluate_with_files(
        &hits,
        &[],
        &[file_entry("a.rs", "emission"), file_entry("a.rs", "other")],
    );
    assert_eq!(stale.len(), 1, "{stale:?}");
    assert!(stale[0].contains("matches no breach"), "{stale:?}");
    let mut bare = file_entry("a.rs", "emission");
    bare.reason = " ";
    let problems = evaluate_with_files(&hits, &[], &[bare]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("without a reason"), "{problems:?}");
}

/// A per-line entry is used first; the file entry covers the rest.
#[test]
fn per_line_entries_still_cover_exactly_one_breach_next_to_file_entries() {
    let hits = [
        word_breach("a.rs", 1, "emission", "/// emission"),
        word_breach("a.rs", 2, "emission", "/// emission"),
    ];
    let line = Allow {
        path: "a.rs",
        rule: WORDING,
        text: "/// emission",
        reason: "one",
    };
    assert_eq!(evaluate_with_files(&hits, &[line], &[]).len(), 1);
    assert_eq!(
        evaluate_with_files(&hits, &[line], &[file_entry("a.rs", "emission")]),
        [] as [String; 0]
    );
}

/// A physics term in a Rust string is a breach until an allow entry names it with its
/// reason; the entry covers exactly that breach.
#[test]
fn a_physics_term_in_a_rust_string_needs_an_allow_entry() {
    let text = format!(
        "fn f() -> &'static str {{ \"the stones {}e\" }}\n",
        concat!("fluor", "esc")
    );
    let found = check("x.rs", &text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].rule, WORDING);
    assert_eq!(evaluate(&found, &[]).len(), 1);
    let entry = Allow {
        path: "x.rs",
        rule: WORDING,
        text: found[0].text.clone().leak(),
        reason: "shown only with the physics-color feature",
    };
    assert_eq!(evaluate(&found, &[entry]), [] as [String; 0]);
}

#[cfg(unix)]
fn link_file(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn link_file(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(not(any(unix, windows)))]
fn link_file(_target: &std::path::Path, _link: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::other("no symbolic links on this target"))
}

/// A source file behind a symbolic link is walked and checked, not skipped silently.
#[test]
fn a_symlinked_source_is_walked_not_skipped() {
    let base = std::env::temp_dir().join(format!("pleochroma-rules-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src")).expect("create dir");
    std::fs::create_dir_all(base.join("real")).expect("create dir");
    std::fs::write(base.join("real/a.rs"), "#[allow(unused)]\nfn f() {}\n").expect("write");
    let linked = link_file(&base.join("real/a.rs"), &base.join("src/lib.rs"));
    if let Err(err) = linked {
        use std::io::Write as _;
        writeln!(
            std::io::stderr(),
            "skipped: a_symlinked_source_is_walked_not_skipped: \
             cannot create a symbolic link here: {err}"
        )
        .expect("write the reported skip");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    let scan = Scan::new(&base).dir("src");
    let files = scan.walk().expect("walk");
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].path, "src/lib.rs");
    let found = scan.check().expect("check");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].path.as_str(), found[0].rule),
        ("src/lib.rs", LINT_ATTRIBUTE)
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// Clippy as a cfg predicate is a lint attribute breach.
#[test]
fn clippy_as_a_cfg_predicate_is_a_lint_attribute_breach() {
    let breaches = [
        "#[cfg(not(clippy))]\nfn f() {}\n",
        "#[cfg(clippy)]\nfn f() {}\n",
        "#[cfg_attr(clippy, derive(Debug))]\nstruct S;\n",
        "#![cfg_attr(\n    clippy,\n    deny(warnings)\n)]\n",
    ];
    for text in breaches {
        let found = of_rule("x.rs", text.as_bytes(), LINT_ATTRIBUTE);
        assert_eq!(found.len(), 1, "sample {text:?}: {found:?}");
        assert_eq!(found[0].line, 1, "sample {text:?}");
    }
    let multi = of_rule("x.rs", breaches[3].as_bytes(), LINT_ATTRIBUTE);
    assert_eq!(multi[0].text, "#![cfg_attr( clippy, deny(warnings) )]");
    let clean = [
        "#[cfg(test)]\nmod t {}\n",
        "#[cfg(feature = \"gpu\")]\nfn f() {}\n",
        "#[derive(Debug)]\nstruct S;\n",
        "// #[cfg(not(clippy))]\nfn f() {}\n",
        "const S: &str = \"#[cfg(clippy)]\";\n",
        "#[cfg(feature = \"clippy\")]\nfn f() {}\n",
    ];
    for text in clean {
        assert!(
            of_rule("x.rs", text.as_bytes(), LINT_ATTRIBUTE).is_empty(),
            "clean sample {text:?}"
        );
    }
    let old_route = format!(
        "#[cfg_attr(test, {}(clippy::unwrap_used))]\nfn f() {{}}\n",
        "expect"
    );
    assert_eq!(
        of_rule("x.rs", old_route.as_bytes(), LINT_ATTRIBUTE).len(),
        1
    );
}

/// A package manifest without the lints table is a breach.
#[test]
fn a_package_manifest_without_the_lints_table_is_a_breach() {
    let table = |path: &str, text: &str| of_rule(path, text.as_bytes(), LINTS_TABLE);
    let head = "[package]\nname = \"x\"\n";
    let missing = format!("{head}\n[dependencies]\n");
    let found = table("Cargo.toml", &missing);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].line, 1);
    assert_eq!(found[0].text, "no [lints] workspace = true");
    for text in [
        format!("{head}\n[lints]\nworkspace = false\n"),
        format!("{head}\n# [lints]\n# workspace = true\n"),
    ] {
        assert_eq!(table("Cargo.toml", &text).len(), 1, "{text:?}");
    }
    for text in [
        format!("{head}\n[lints]\nworkspace = true\n"),
        format!("{head}\n[lints]\nworkspace   =   true\n\n[features]\n"),
        format!("lints.workspace = true\n{head}"),
        "[workspace]\nmembers = []\n\n[workspace.lints.clippy]\nall = \"warn\"\n".to_owned(),
    ] {
        assert!(table("Cargo.toml", &text).is_empty(), "{text:?}");
    }
    assert_eq!(table("x/y/Cargo.toml", &missing).len(), 1);
    assert_eq!(table("notes.toml", &missing), [] as [Breach; 0]);
    assert_eq!(
        table("Cargo.toml", include_str!("../Cargo.toml")),
        [] as [Breach; 0]
    );
}

fn lints_lines(manifest: &str) -> Vec<(usize, String)> {
    of_rule("Cargo.toml", manifest.as_bytes(), LINTS_TABLE)
        .into_iter()
        .map(|breach| (breach.line, breach.text))
        .collect()
}

fn missing_at(line: usize) -> Vec<(usize, String)> {
    vec![(line, "no [lints] workspace = true".to_owned())]
}

/// A dotted `lints.workspace` below another table inherits nothing. Fails
/// when the key is matched without the table it stands in.
#[test]
fn a_dotted_key_in_package_metadata_does_not_inherit_the_workspace_lints() {
    let head = "[package]\nname = \"x\"\n";
    for misplaced in [
        format!("{head}lints.workspace = true\n"),
        format!("{head}[package.metadata]\nlints.workspace = true\n"),
        format!("{head}[package.metadata.lints]\nworkspace = true\n"),
    ] {
        assert_eq!(lints_lines(&misplaced), missing_at(1), "{misplaced:?}");
    }
    for clean in [
        format!("lints.workspace = true\n{head}"),
        format!("lints = {{ workspace = true }}\n{head}"),
        format!("{head}[lints]\nworkspace = true\n"),
        format!("{head}[package.metadata]\nx = 1\n[lints]\nworkspace = true\n"),
        "[workspace]\nmembers = [\n    \"a\", # [package]\n]\n".to_owned(),
    ] {
        assert_eq!(lints_lines(&clean), Vec::new(), "{clean:?}");
    }
}

/// Comments and strings are no TOML syntax. Fails when lines are compared
/// as raw text.
#[test]
fn comments_and_multiline_strings_do_not_change_the_lint_policy() {
    let commented = "# a note\n[package] # member\nname = \"x\"\n";
    assert_eq!(lints_lines(commented), missing_at(2));
    let fake = "[package]\ndescription = \"\"\"\n[lints]\nworkspace = true\n\"\"\"\nname = \"x\"\n";
    assert_eq!(lints_lines(fake), missing_at(1));
    let literal = "[package]\ndescription = '''\n[lints]\nworkspace = true'''\n";
    assert_eq!(lints_lines(literal), missing_at(1));
    let off =
        "[package] # member\nname = \"a # b\"\n[lints] # inherited\nworkspace = false # true\n";
    assert_eq!(lints_lines(off), missing_at(1));
    let on =
        "[package] # member\nname = \"a # b\"\n[lints] # inherited\nworkspace = true # inherited\n";
    assert_eq!(lints_lines(on), Vec::new());
    assert_eq!(lints_lines(&on.replace('\n', "\r\n")), Vec::new(), "CRLF");
    assert_eq!(
        lints_lines("[package]\nname = \"x\n"),
        vec![(2, "unreadable manifest".to_owned())]
    );
}

/// An escaped `package` or `lints` key is the key it spells. Fails when keys are compared as
/// written: the escaped package hides from the rule and the escaped inheritance is a false
/// breach.
#[test]
fn an_escaped_key_is_compared_as_the_name_it_spells() {
    let package = r#"["pack\u0061ge"]"#;
    let missing = format!("# a note\n\n{package}\nname = \"x\"\n");
    assert_eq!(lints_lines(&missing), missing_at(3));
    assert_eq!(
        lints_lines("\"pack\\U00000061ge\".name = \"x\"\n"),
        missing_at(1)
    );
    let head = "[package]\nname = \"x\"\n";
    for inherited in [
        format!("{head}[\"l\\u0069nts\"]\n\"work\\u0073pace\" = true\n"),
        format!("\"l\\u0069nts\".\"work\\x73pace\" = true\n{head}"),
        format!("lints = {{ \"work\\u0073pace\" = true }}\n{head}"),
        format!("{package} # member\r\n[lints]\r\nworkspace = true\r\n"),
    ] {
        assert_eq!(lints_lines(&inherited), Vec::new(), "{inherited:?}");
    }
}

/// A literal key is taken as written and a nested table confers nothing. Fails when the escapes
/// of a literal string are resolved, or when a part of a longer path counts.
#[test]
fn a_literal_or_nested_lookalike_confers_no_status() {
    for decoy in [
        "['pack\\u0061ge']\nname = \"x\"\n",
        "[\"package.name\"]\nx = 1\n",
        "[workspace.metadata.\"pack\\u0061ge\"]\nname = \"x\"\n",
    ] {
        assert_eq!(lints_lines(decoy), Vec::new(), "{decoy:?}");
    }
    let head = "[package]\nname = \"x\"\n";
    for decoy in [
        format!("{head}['l\\u0069nts']\nworkspace = true\n"),
        format!("{head}[lints]\n'work\\u0073pace' = true\n"),
        format!("{head}[package.metadata.\"l\\u0069nts\"]\nworkspace = true\n"),
        format!("{head}# [\"l\\u0069nts\"]\n# workspace = true\n"),
    ] {
        assert_eq!(lints_lines(&decoy), missing_at(1), "{decoy:?}");
    }
    assert_eq!(
        lints_lines(include_str!("../../../Cargo.toml")),
        Vec::new(),
        "the virtual workspace"
    );
}

/// An escape TOML does not have, or one that is no scalar value, makes the manifest
/// unreadable at its line. Fails when such a key or string is taken as written.
#[test]
fn an_invalid_escape_makes_the_manifest_unreadable() {
    for bad in [
        r#""a\qb" = 1"#,
        r#""a\uD800" = 1"#,
        r#""a\u12" = 1"#,
        r#""a\U00110000" = 1"#,
        r#"name = "a\q""#,
        r#""""a""" = 1"#,
    ] {
        assert_eq!(
            lints_lines(&format!("[package]\n{bad}\n")),
            vec![(2, "unreadable manifest".to_owned())],
            "{bad}"
        );
    }
    let wrapped = "[package]\ndescription = \"\"\"\none \\  \n  two\"\"\"\n[lints]\nworkspace = true\n";
    assert_eq!(lints_lines(wrapped), Vec::new(), "a line-ending backslash");
}

/// The wording rule reads the whole package description, whatever its form,
/// and no other table's. Fails when the manifest is read line by line.
#[test]
fn the_whole_package_description_is_held_to_the_wording_rule() {
    let coach = concat!("train", "er");
    let found = |manifest: String| -> Vec<usize> { wording_lines("Cargo.toml", &manifest) };
    let head = "[package]\nname = \"x\"\n";
    let lints = "[lints]\nworkspace = true\n";
    for quotes in ["\"\"\"", "'''"] {
        let text = format!("{head}description = {quotes}\nA tool.\nThe {coach}.{quotes}\n{lints}");
        assert_eq!(found(text), [5], "{quotes}");
    }
    let wrapped = "[package]\ndescription = \"\"\"\nmachine \\\n  learning\"\"\"\n";
    assert_eq!(found(wrapped.to_owned()), [3]);
    assert_eq!(found(format!("package.description = '{coach}'\n")), [1]);
    assert_eq!(
        found(format!("[workspace.package]\ndescription = \"{coach}\"\n")),
        [2]
    );
    for other in [
        format!("{head}[package.metadata.x]\ndescription = \"{coach}\"\n{lints}"),
        format!("{head}{lints}[features]\ndescription = [\"{coach}\"]\n"),
        format!("{head}description = \"A tool.\" # {coach}\n{lints}"),
    ] {
        assert_eq!(found(other.clone()), [] as [usize; 0], "{other}");
    }
}

/// A phrase wrapped over two doc lines is found. Fails when the doc marker
/// of the second line stays between the words.
#[test]
fn a_phrase_wrapped_over_two_doc_lines_is_found() {
    let (machine, learning) = ("machine", "learning");
    for marker in ["///", "//!"] {
        let text = format!("{marker} a {machine}\n{marker} {learning} model\n");
        let found = of_rule("x.rs", text.as_bytes(), WORDING);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, 1);
        assert_eq!(found[0].words, [format!("{machine} {learning}")]);
    }
}

/// An entry for a stem covers the forms of that stem, and no entry covers a
/// second term or a word that only holds the term. Fails when a line is matched by substring.
#[test]
fn a_file_entry_covers_the_forms_of_its_term_only() {
    let stem = concat!("fluor", "esc");
    let status = concat!("be", "ta");
    let text = format!("/// {stem}ent and {stem}ed stones.\n");
    let found = check("x.rs", &text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].words, [format!("{stem}ed"), format!("{stem}ent")]);
    assert_eq!(
        evaluate_with_files(&found, &[], &[file_entry("x.rs", stem)]),
        [] as [String; 0]
    );
    let mixed = check(
        "x.rs",
        &format!("/// {stem}ent, {status} and {status}max.\n"),
    );
    let one = evaluate_with_files(&mixed, &[], &[file_entry("x.rs", stem)]);
    assert_eq!(one.len(), 1, "{one:?}");
    let both = [file_entry("x.rs", stem), file_entry("x.rs", status)];
    assert_eq!(evaluate_with_files(&mixed, &[], &both), [] as [String; 0]);
}

/// A spelling entry covers the key it names, not a second British word on
/// the same line. Fails when a line is matched by substring.
#[test]
fn a_spelling_entry_covers_the_key_it_names_only() {
    let brit = FORBIDDEN_SPELLING;
    let entry = |term: String| AllowFile {
        path: "x.rs",
        rule: SPELLING,
        term: term.leak(),
        reason: "a stored key",
    };
    let keys = [entry(format!("rough_{brit}")), entry(format!("[{brit}]"))];
    let problems = |line: String| evaluate_with_files(&check("x.rs", &line), &[], &keys);
    let alone = format!("const K: [&str; 2] = [\"rough_{brit}\", \"[{brit}]\"];\n");
    assert_eq!(problems(alone), [] as [String; 0]);
    for second in [
        format!("const K: &str = \"rough_{brit} [{brit}]\"; // the {brit}\n"),
        format!("const K: &str = \"rough_{brit} [{brit}] rough_{brit}_photo\";\n"),
        format!("const K: &str = \"rough_{brit} [{brit}] \\\"{brit}\\\"\";\n"),
    ] {
        let found = problems(second.clone());
        assert_eq!(found.len(), 1, "{second}: {found:?}");
        assert!(found[0].starts_with("x.rs:1: SPELLING:"), "{found:?}");
    }
    let found = check("x.rs", &format!("// {brit}, rough_{brit}.\n"));
    assert_eq!(
        found[0].words,
        [format!("{brit},"), format!("rough_{brit}.")]
    );
}

/// A CR that no LF follows is an ENCODING breach, also in a file with no other line end.
#[test]
fn a_carriage_return_without_a_line_feed_is_an_encoding_breach() {
    const LONE: &str = "lone carriage return (CR without LF)";
    const MIXED: &str = "mixed line endings (CRLF and LF)";
    for path in ["x.rs", "x.toml"] {
        let encoding = |bytes: &[u8]| -> Vec<(usize, String)> {
            of_rule(path, bytes, ENCODING)
                .into_iter()
                .map(|breach| (breach.line, breach.text))
                .collect()
        };
        let lone = |line: usize| vec![(line, LONE.to_owned())];
        assert_eq!(encoding(b"a\rb\rc"), lone(1));
        assert_eq!(encoding(b"a\r"), lone(1));
        assert_eq!(encoding(b"a\nb\rc\n"), lone(2));
        assert_eq!(encoding(b"a\r\nb\rc\r\n"), lone(2));
        let both = encoding(b"a\r\nb\nc\rd\n");
        assert_eq!(
            both,
            vec![(3, LONE.to_owned()), (2, MIXED.to_owned())],
            "{path}"
        );
        for bytes in [&b"a\r\nb\r\n"[..], b"a\nb\n", b"", b"a"] {
            assert!(encoding(bytes).is_empty(), "{path}: {bytes:?}");
        }
        assert_eq!(encoding(b"a\r\nb\n"), vec![(2, MIXED.to_owned())]);
    }
}

/// The doc of `check_file` names the default length extensions.
#[test]
fn the_check_file_doc_names_the_default_length_extensions() {
    let doc =
        doc_block(include_str!("walk.rs"), "pub fn check_file(").expect("check_file has a doc");
    assert!(doc.contains("file length for `.rs` and `.slint`"), "{doc}");
    assert!(!doc.contains("`.md`"), "{doc}");
    assert_eq!(Rules::DEFAULT.length_extensions, ["rs", "slint"]);
    assert_eq!(check("x.md", &"line\n".repeat(900)), [] as [Breach; 0]);
}

#[test]
fn the_reader_of_the_crate_is_named_in_its_doc() {
    let doc = crate::module_doc(include_str!("lib.rs"))
        .unwrap_or_else(|| panic!("missing crate doc"));
    for helper in ["SourceText", "SlintTree", "production_files", "KnownBreaches", "check_facts"] {
        assert!(doc.contains(helper), "missing helper {helper}");
    }
}
