//! The protocol version and the feature names that the README states, against
//! `messages::PROTOCOL_VERSION` and `Cargo.toml`.

use pleochroma_net::messages::PROTOCOL_VERSION;

use super::{Fact, Rel, check, doc_before, values_after};

const README: &str = include_str!("../../README.md");
const MESSAGES: &str = include_str!("../../src/messages/mod.rs");
const MANIFEST: &str = include_str!("../../Cargo.toml");

/// The number that starts a changelog line of the `PROTOCOL_VERSION` doc (`43: ...`).
fn changelog_number(line: &str) -> Option<u16> {
    let (number, _) = line.split_once(": ")?;
    number.parse().ok()
}

/// The version of the changelog line that opens with `subject`.
fn changelog_version_of(subject: &str) -> Vec<String> {
    doc_before(MESSAGES, "pub const PROTOCOL_VERSION")
        .iter()
        .filter_map(|line| {
            let (_, rest) = line.split_once(": ")?;
            if rest.starts_with(subject) {
                changelog_number(line)
            } else {
                None
            }
        })
        .map(|version| version.to_string())
        .collect()
}

/// The names listed under `[features]` in the manifest.
fn manifest_features() -> Vec<String> {
    MANIFEST
        .lines()
        .skip_while(|line| line.trim() != "[features]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(name, _)| name.trim().to_owned())
        .collect()
}

#[test]
fn the_readme_states_the_protocol_version_the_code_has() {
    let latest: Vec<String> = doc_before(MESSAGES, "pub const PROTOCOL_VERSION")
        .iter()
        .filter_map(|line| changelog_number(line))
        .map(|version| version.to_string())
        .collect();
    check(&[
        Fact {
            row: "README states PROTOCOL_VERSION",
            file: "README.md",
            stated: values_after(README, "messages::PROTOCOL_VERSION: u16 = "),
            rel: Rel::Equal,
            code: vec![PROTOCOL_VERSION.to_string()],
        },
        Fact {
            row: "the last changelog line of PROTOCOL_VERSION is its value",
            file: "src/messages/mod.rs",
            stated: latest.last().cloned().into_iter().collect(),
            rel: Rel::Equal,
            code: vec![PROTOCOL_VERSION.to_string()],
        },
    ]);
}

#[test]
fn the_readme_names_the_versions_that_added_the_camera_pan_and_the_stone_pose() {
    let mut stated = values_after(README, "added in protocol ");
    stated.sort();
    let mut code = changelog_version_of("`SceneState::camera_pan`");
    code.extend(changelog_version_of("`SceneState::stone_pose`"));
    code.sort();
    check(&[Fact {
        row: "README: camera_pan and stone_pose are added in the versions the changelog names",
        file: "README.md",
        stated,
        rel: Rel::Equal,
        code,
    }]);
}

#[test]
fn the_readme_feature_names_are_features_of_the_manifest() {
    let features = manifest_features();
    let mut stated = values_after(README, "default-on `");
    stated.extend(values_after(README, "With the `"));
    stated.extend(values_after(README, "(`"));
    stated.retain(|name| ["compression", "pairing", "render"].contains(&name.as_str()));
    check(&[
        Fact {
            row: "README names the compression, pairing and render features",
            file: "README.md",
            stated,
            rel: Rel::AllIn,
            code: features.clone(),
        },
        Fact {
            row: "the default feature of the manifest is the one the README calls default-on",
            file: "Cargo.toml",
            stated: values_after(MANIFEST, "default = [\""),
            rel: Rel::Equal,
            code: values_after(README, "default-on `"),
        },
    ]);
    assert!(
        features.len() >= 4,
        "the manifest lost features: {features:?}"
    );
}
