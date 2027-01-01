//! Rows of the comments of `Cargo.toml`: each comment that states a fact about the
//! dependencies or about which crate turns a feature on is compared with the manifests.

use crate::{
    readme::base_dependencies,
    support::{Doc, number_word},
};

/// The comment lines of this crate's manifest, joined with single spaces and without the `#`.
fn comment_text() -> String {
    let manifest = Doc::open("Cargo.toml");
    let lines: Vec<&str> = manifest
        .text()
        .lines()
        .filter_map(|line| line.trim().strip_prefix('#'))
        .map(str::trim)
        .collect();
    lines.join(" ")
}

/// The text of `comments` between the first `start` and the next `end`; fails when either is
/// missing, so a reworded comment cannot leave a row passing on nothing.
fn comment_between<'a>(comments: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = comments
        .split_once(start)
        .unwrap_or_else(|| panic!("doc facts: Cargo.toml comments do not contain {start:?}"));
    let (inner, _) = rest
        .split_once(end)
        .unwrap_or_else(|| panic!("doc facts: Cargo.toml comments have {start:?} but no {end:?}"));
    inner
}

/// The `hdr` comment's count of base dependencies is the number of non-optional
/// `[dependencies]`.
#[test]
fn manifest_comment_base_dependency_count_is_the_non_optional_dependencies() {
    let comments = comment_text();
    let word = comment_between(&comments, "dependency count (the ", " non-optional");
    assert_eq!(
        number_word(word),
        u64::try_from(base_dependencies().len()).expect("a small count"),
        "comment and manifest"
    );
}

/// The comments of this manifest state this crate's own facts. They name no
/// consumer of a feature (which crates enable it) and no dependency of another crate; those
/// facts live in the other manifests. The feature comments state what the feature does and
/// that it is off by default.
#[test]
fn the_manifest_comments_state_this_crates_own_facts() {
    let comments = comment_text();
    for consumer_sentence in [
        concat!("Enabled", " by"),
        concat!("enabled", " by `"),
        concat!("The format crate", " depends on"),
        concat!("workspace turns", " on by default"),
        concat!("never enabled", " by the"),
    ] {
        assert!(
            !comments.contains(consumer_sentence),
            "a Cargo.toml comment says `{consumer_sentence}`"
        );
    }
    for key_phrase in [
        "The format crate parses the `.asc` text",
        "Off by default so the base dependency count stays publishable",
        "the feature is for native builds only and is off by default",
        "Off by default; for this crate's tests and examples only.",
    ] {
        assert!(
            comments.contains(key_phrase),
            "the Cargo.toml comments lost `{key_phrase}`"
        );
    }
}
