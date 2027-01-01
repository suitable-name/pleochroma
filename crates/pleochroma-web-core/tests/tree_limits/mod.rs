//! The 800-line limit and the ban on lint attributes over the whole browser code: every file the
//! standard scan reads of this crate, of `apps/pleochroma-web` with its `ui` and of
//! `apps/pleochroma-web-gpu`, by walking the trees and never by a list of names.

use std::path::Path;

use pleochroma_rules::{
    Breach, FILE_LENGTH, LINT_ATTRIBUTE, MAX_FILE_LINES, Rules, Scan, check_source,
};

/// The three browser trees: this crate, the web app with its Slint files, and the GPU worker.
fn browser_scans() -> [Scan; 3] {
    let lengths = ["rs", "slint", "md"];
    [
        Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR"))).length_extensions(&lengths),
        Scan::standard(super::app_base())
            .dir("ui")
            .length_extensions(&lengths),
        Scan::standard(super::app_base().with_file_name("pleochroma-web-gpu"))
            .length_extensions(&lengths),
    ]
}

/// The breaches of the two rules this module holds the browser code to.
fn limit_breaches(breaches: Vec<Breach>) -> Vec<Breach> {
    breaches
        .into_iter()
        .filter(|breach| breach.rule == FILE_LENGTH || breach.rule == LINT_ATTRIBUTE)
        .collect()
}

/// Fails when any source,
/// test, Slint or README file of any browser tree is over 800 lines or holds a lint
/// attribute, and when the scan stops reading the `src`, `tests` or `ui` folders.
#[test]
fn every_browser_file_is_within_the_line_limit_and_has_no_lint_attribute() {
    let wanted: [&[&str]; 3] = [
        &[
            "README.md",
            "src/protocol.rs",
            "src/worker/jobs.rs",
            "tests/rules.rs",
            "tests/user_guide/mod.rs",
        ],
        &[
            "README.md",
            "src/app/persist.rs",
            "src/storage/library/entries.rs",
            "ui/app.slint",
            "ui/components/app_layers.slint",
        ],
        &[
            "src/lib.rs",
            "src/entry/ray.rs",
            "src/self_check/tests.rs",
            "tests/own_source_facts.rs",
        ],
    ];
    for (scan, wanted) in browser_scans().into_iter().zip(wanted) {
        let files = scan.walk().expect("the tree can be walked");
        for path in wanted {
            assert!(
                files.iter().any(|file| file.path == *path),
                "the scan does not read {path}"
            );
        }
        let breaches = limit_breaches(scan.check().expect("the sources can be read"));
        pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
    }
}

/// A made-up source of `lines` physical lines, with or without a final newline.
fn source_of_lines(lines: usize, final_newline: bool) -> String {
    let mut text = vec!["// a line"; lines].join("\n");
    if final_newline {
        text.push('\n');
    }
    text
}

/// Fails when a file of exactly 800 lines is
/// refused or a file of 801 lines is let through, in a source, a test or a Slint file, with or
/// without a final newline.
#[test]
fn a_file_of_801_lines_is_a_breach_and_one_of_800_is_not() {
    assert_eq!(MAX_FILE_LINES, 800);
    for path in [
        "src/made_up.rs",
        "tests/made_up/mod.rs",
        "ui/editor/made_up.slint",
    ] {
        for final_newline in [true, false] {
            let long = |lines| {
                let source = source_of_lines(lines, final_newline);
                limit_breaches(check_source(path, source.as_bytes(), &Rules::DEFAULT))
                    .into_iter()
                    .map(|breach| (breach.path, breach.rule, breach.line))
                    .collect::<Vec<_>>()
            };
            assert_eq!(long(800), [] as [(String, &str, usize); 0], "{path}");
            assert_eq!(
                long(801),
                [(path.to_owned(), FILE_LENGTH, 801)],
                "{path}, final newline {final_newline}"
            );
        }
    }
}

/// Fails when a direct, inner or conditional
/// `allow` or `expect` in a worker file or a new file is not reported with its path and line,
/// and when a comment, a string or clean code is reported.
#[test]
fn a_direct_or_conditional_lint_attribute_is_a_breach_with_its_place() {
    let attributes = [
        "#[allow(dead_code)]",
        "#[expect(dead_code, reason = \"made up\")]",
        "#![allow(dead_code)]",
        "#[cfg_attr(test, allow(dead_code))]",
        "#[cfg_attr(unix, cfg_attr(test, expect(dead_code)))]",
    ];
    for path in ["src/worker/made_up.rs", "src/brand_new_file.rs"] {
        for attribute in attributes {
            let source = format!("//! Made up.\n{attribute}\nfn made_up() {{}}\n");
            let found: Vec<(String, usize)> =
                limit_breaches(check_source(path, source.as_bytes(), &Rules::DEFAULT))
                    .into_iter()
                    .filter(|breach| breach.rule == LINT_ATTRIBUTE)
                    .map(|breach| (breach.path, breach.line))
                    .collect();
            assert_eq!(found, [(path.to_owned(), 2)], "{attribute}");
        }
        let clean = "//! Made up.\n// #[allow(dead_code)]\n/* #[expect(dead_code)] */\n\
                     const TEXT: &str = \"#[allow(dead_code)]\";\nfn allow(expect: u32) {}\n";
        let found: Vec<(String, usize)> =
            limit_breaches(check_source(path, clean.as_bytes(), &Rules::DEFAULT))
                .into_iter()
                .map(|breach| (breach.path, breach.line))
                .collect();
        assert_eq!(found, [] as [(String, usize); 0]);
    }
}
