//! Every member of the root manifest is held to the rules for ids, history and retired names.
//!
//! The members are read from the root `Cargo.toml`, so a new crate fails here until it has one
//! of the three ways: its own rules test calls `assert_comment_rules`, it is in `CENTRAL` and
//! the test here reads it, or it is a row of `ELSEWHERE` with the file that reads it.

use std::{fs, path::Path};

use pleochroma_rules::{
    CommentRules, SourceText, assert_comment_rules, code_view, flat, workspace_members,
};

/// The rules of a member that has nothing to declare.
const fn bare(dirs: &'static [&'static str]) -> CommentRules {
    CommentRules {
        dirs,
        names: &[],
        stays: &[],
        ids: ("", 0),
        history: ("", 0),
        forbidden: ("", 0),
    }
}

/// Members without a rules test of their own.
const CENTRAL: &[(&str, CommentRules)] = &[
    ("crates/pleochroma-example-support", bare(&[])),
    ("crates/pleochroma-figure-golden", bare(&[])),
    ("crates/pleochroma-library-mirror", bare(&[])),
    ("crates/pleochroma-ui-kit", bare(&["ui"])),
    ("apps/pleochroma-web-compute", bare(&[])),
    ("apps/pleochroma-web-gpu", bare(&[])),
];

/// A member that another file reads: the member, that file and what it says when it does.
const ELSEWHERE: &[(&str, &str, &str)] = &[
    (
        "crates/pleochroma/build",
        "crates/pleochroma/tests/rules/comments.rs",
        "dirs: &[\"build\", \"data\", \"docs\"]",
    ),
    (
        "apps/pleochroma-web",
        "crates/pleochroma-web-core/tests/rules.rs",
        "&WEB_APP_COMMENT_RULES)",
    ),
    (
        "apps/pleochroma-web/test-support/ui-units",
        "crates/pleochroma-web-core/tests/rules.rs",
        "dirs: &[\"ui\", \"test-support\"]",
    ),
    (
        "apps/pleochroma-cut",
        "apps/pleochroma-cut/tests/rules/main.rs",
        "work_item_ids(",
    ),
    (
        "apps/pleochroma-cut/test-support",
        "apps/pleochroma-cut/tests/rules/main.rs",
        ".dir(\"test-support\")",
    ),
    (
        "apps/pleochroma-cut/test-support/ui-units",
        "apps/pleochroma-cut/tests/rules/main.rs",
        ".dir(\"test-support\")",
    ),
];

fn workspace() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The members that no rule holds: not central, not read elsewhere, and `calls` says no.
fn unheld(members: &[String], calls: impl Fn(&str) -> bool) -> Vec<String> {
    members
        .iter()
        .filter(|member| {
            let member = member.as_str();
            !CENTRAL.iter().any(|(name, _)| *name == member)
                && !ELSEWHERE.iter().any(|(name, ..)| *name == member)
                && !calls(member)
        })
        .cloned()
        .collect()
}

/// Whether a `.rs` file at or below `path` calls `assert_comment_rules` in its code.
fn calls_in(path: &Path) -> bool {
    if path.is_dir() {
        return fs::read_dir(path)
            .expect("a readable rules folder")
            .any(|entry| calls_in(&entry.expect("a readable entry").path()));
    }
    path.extension().is_some_and(|ext| ext == "rs")
        && fs::read_to_string(path)
            .is_ok_and(|text| code_view("a.rs", &text).contains("assert_comment_rules("))
}

/// Whether the rules test of `member` calls the function; only the rules files count, because
/// this file calls it too.
fn member_calls(member: &str) -> bool {
    let tests = workspace().join(member).join("tests");
    let file = tests.join("rules.rs");
    let folder = tests.join("rules");
    (file.is_file() && calls_in(&file)) || (folder.is_dir() && calls_in(&folder))
}

/// Fails for a comment, test name or file name of these members that the lists do not hold.
#[test]
fn the_members_without_a_rules_test_carry_no_ids_and_no_history() {
    for (member, rules) in CENTRAL {
        assert_comment_rules(&workspace().join(member), rules);
    }
}

#[test]
fn every_member_is_held_to_the_comment_rules() {
    let samples: Vec<String> = [CENTRAL[0].0, ELSEWHERE[0].0, "crates/a", "crates/b"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(unheld(&samples, |member| member == "crates/a"), ["crates/b"]);
    assert_eq!(unheld(&[], |_| false), [] as [String; 0]);

    let members = workspace_members(&workspace()).expect("the root manifest lists its members");
    assert!(members.len() > 15, "the member list was read: {members:?}");
    assert_eq!(unheld(&members, member_calls), [] as [String; 0]);

    for (member, file, says) in ELSEWHERE {
        let text = fs::read_to_string(workspace().join(file))
            .unwrap_or_else(|err| panic!("{member}: {file}: {err}"));
        let source = SourceText::new(file, &text).expect("a Rust file");
        assert!(
            flat(&source.code_and_strings()).contains(says),
            "{member}: {file} does not say `{says}`"
        );
    }
}
