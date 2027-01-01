//! Doc comments of the scene, the client and the session that must not contradict the code.

use super::{Fact, Rel, check, doc_before, values_after};

const SCENE_MOD: &str = include_str!("../../src/scene/mod.rs");
const SERIALIZE: &str = include_str!("../../src/scene/serialize.rs");
const CLIENT_MOD: &str = include_str!("../../src/client/mod.rs");
const SESSION: &str = include_str!("../../src/client/session.rs");
const RECORD: &str = include_str!("../../src/library/record.rs");
const PGO: &str = include_str!("../../examples/pgo_codecs.rs");

/// The list of fields `SceneState` leaves out of JSON names every field `serialize.rs`
/// skips, `camera_pan` and `stone_pose` included.
#[test]
fn the_scene_doc_lists_every_field_the_json_form_leaves_out() {
    let doc = doc_before(SCENE_MOD, "pub struct SceneState").join(" ");
    let mut stated: Vec<String> = ["effects", "camera_pan", "stone_pose"]
        .iter()
        .filter(|name| doc.contains(&format!("`{name}`")))
        .map(|name| (*name).to_owned())
        .collect();
    stated.sort();
    let mut skipped = values_after(SERIALIZE, "state.skip_field(\"");
    skipped.retain(|name| ["effects", "camera_pan", "stone_pose"].contains(&name.as_str()));
    skipped.sort();
    skipped.dedup();
    check(&[Fact {
        row: "the SceneState doc names the skipped fields",
        file: "src/scene/mod.rs",
        stated,
        rel: Rel::Equal,
        code: skipped,
    }]);
}

/// `ClientError::Radiance` is documented as every refusal of the accumulator (range, size,
/// order and raw display picture length), not only a payload decode failure.
#[test]
fn the_radiance_client_error_doc_names_the_refusals_it_carries() {
    let doc = doc_before(CLIENT_MOD, "Radiance(").join(" ");
    for word in ["range, size or order", "display picture"] {
        assert!(
            doc.contains(word),
            "ClientError::Radiance doc lacks `{word}`: {doc}"
        );
    }
}

/// The session module does not claim that `ERROR` is never epoch-gated, since
/// `ErrorMsg::request_id` gates it in the accumulator.
#[test]
fn the_session_doc_does_not_claim_error_is_never_epoch_gated() {
    assert!(!SESSION.contains("carries no `request_id` of its own"));
    assert!(!SESSION.contains("never epoch-gated, since"));
}

/// `DesignRecord` is the wire form of `FullDiagramRecord` with the attachments' metadata,
/// not "minus attachment content" of a counterpart.
#[test]
fn the_design_record_doc_is_the_wire_form_of_the_full_record() {
    assert!(!RECORD.contains("minus attachment content"));
    let doc = doc_before(RECORD, "pub struct DesignRecord").join(" ");
    assert!(doc.contains("FullDiagramRecord"), "{doc}");
}

/// The PGO example states no dependency on `pleochroma` or the `render` feature (it uses
/// neither) and compares decoded pixels by their bytes, not `Vec3` with `!=`.
#[test]
fn the_pgo_example_doc_and_checks_match_what_it_uses() {
    assert!(!PGO.contains("--features render"));
    assert!(!PGO.contains("depends on `pleochroma`"));
    assert!(PGO.contains("use pleochroma_net::"));
    assert!(!PGO.contains("use pleochroma::"));
    assert!(PGO.contains("radiance::as_bytes(&preview) != raw"));
}

/// The text of every `.rs` file under `dir`.
fn sources_under(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("the source folder can be read") {
        let path = entry.expect("a folder entry can be read").path();
        if path.is_dir() {
            sources_under(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(std::fs::read_to_string(&path).expect("the source can be read"));
        }
    }
}

/// The line directly above the first line that starts with `signature`.
fn line_above(text: &str, signature: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with(signature))
        .unwrap_or_else(|| panic!("no line starts with `{signature}`"));
    lines[at - 1].trim().to_owned()
}

/// `add_unshuffled` and `decode_payload` have no user outside tests, so each stays
/// `#[cfg(test)]` (directly above the `pub fn`), and no `preview_dimensions` exists.
#[test]
fn the_test_only_codec_helpers_stay_out_of_the_public_api() {
    let shuffle = include_str!("../../src/radiance/shuffle.rs");
    let payload = include_str!("../../src/radiance/payload.rs");
    assert_eq!(
        line_above(shuffle, "pub fn add_unshuffled("),
        "#[cfg(test)]"
    );
    assert_eq!(
        line_above(payload, "pub fn decode_payload("),
        "#[cfg(test)]"
    );
    let mut sources = Vec::new();
    sources_under(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut sources,
    );
    assert_ne!(sources.len(), 0, "no source files under src");
    assert!(
        sources
            .iter()
            .all(|text| !text.contains("preview_dimensions")),
        "preview_dimensions is back in src"
    );
}
