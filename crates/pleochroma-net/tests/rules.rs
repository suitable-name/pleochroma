//! The rules test of `pleochroma-net`, in two parts.
//!
//! The whole tree (`src`, `examples`, this folder, the README and the manifest) must have every
//! `.rs` file reached by a module declaration, be well encoded and stay within the file length
//! limit (no list of files can miss one). The files listed in this test are also held to
//! file length, spelling, wording and encoding. Lint
//! attributes (`#[allow]`, `#[expect]`) are refused in every file of the first part.
//!
//! The allow list of the first part is empty: no breach of those three rules exists today. A
//! listed file that does not exist fails the second part, because the scan cannot read it.

use std::path::Path;

use pleochroma_rules::{
    Allow, AllowFile, Breach, ENCODING, FILE_LENGTH, LINT_ATTRIBUTE, Rules, Scan, UNWIRED_FILE,
    WORDING, check_source,
};

/// Breaches of the whole-crate part that stay on purpose: one entry per place, with a reason.
const WHOLE_CRATE_ALLOW: &[Allow] = &[];

/// The terms of the physics-color feature, split so that this file does not hold them whole
/// (the wording rule reads the string literals of this file too).
const EMISSION_STEM: &str = concat!("fluor", "esc");
const LAMP_PHRASE: &str = concat!("uv", " lamp");

const PHYSICS_DOC: &str = "Doc comment, error text or wire field key of the physics-color feature (the emission of a material and its lamps); the text is shown only with that feature.";

const fn wording(path: &'static str, term: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason: PHYSICS_DOC,
    }
}

/// The listed files that name a physics term on purpose.
const WORDING_FILES: &[AllowFile] = &[
    wording("src/scene/mod.rs", EMISSION_STEM),
    wording("src/scene/mod.rs", LAMP_PHRASE),
    wording("src/messages/mod.rs", EMISSION_STEM),
    wording("src/messages/zoning.rs", EMISSION_STEM),
    wording("src/scene/serialize.rs", EMISSION_STEM),
    wording("src/scene/validate/tests.rs", EMISSION_STEM),
    wording("tests/scene_roundtrip/main.rs", EMISSION_STEM),
];

/// The files of this crate that are held to the text rules.
const HELD_TO_THE_TEXT_RULES: &[&str] = &[
    "src/messages/stream/wire.rs",
    "tests/doc_facts/handshake.rs",
    "tests/doc_facts/protocol_ladder.rs",
    "tests/protocol_49.rs",
    "src/messages/stream/inbound.rs",
    "src/messages/pattern/tests.rs",
    "src/messages/pattern.rs",
    "src/messages/single_reply.rs",
    "src/admin/protocol.rs",
    "src/admin/validate.rs",
    "src/admin/status/snapshot.rs",
    "src/admin/status/ids.rs",
    "src/lib.rs",
    "src/enroll/pin.rs",
    "src/tls/config_tests.rs",
    "tests/non_exhaustive.rs",
    "src/admin/status.rs",
    "src/admin/status/events.rs",
    "src/admin/status/facts.rs",
    "src/admin/status/settings.rs",
    "src/admin/permissions.rs",
    "src/tls/mod.rs",
    "src/tls/test_pki.rs",
    "src/tls/fixed_name.rs",
    "src/pairing/mod.rs",
    "src/messages/live_pass.rs",
    "src/messages/envmap_asset.rs",
    "tests/doc_facts/crate_docs.rs",
    "src/scene/mod.rs",
    "src/scene/effects.rs",
    "src/radiance/shuffle.rs",
    "src/client/session.rs",
    "src/messages/error_codes.rs",
    "src/messages/test_scene.rs",
    "src/messages/mod.rs",
    "src/scene/serialize.rs",
    "src/messages/job/tests/index_tests.rs",
    "src/messages/final_image.rs",
    "src/messages/stream/tests/extension.rs",
    "tests/doc_facts/messages.rs",
    "src/client/handshake/tests.rs",
    "src/client/session/tests.rs",
    "src/tls/allowlist.rs",
    "src/enroll/claim_any.rs",
    "src/deadline.rs",
    "src/framing/mod.rs",
    "src/handshake/mod.rs",
    "src/client/accumulate/mod.rs",
    "src/scene/validate/tests.rs",
    "src/display/mod.rs",
    "src/radiance/mod.rs",
    "src/messages/tilt.rs",
    "src/messages/ri_range.rs",
    "src/messages/zoning/tests/wire_bounds_tests.rs",
    "src/messages/adaptive/aggregate.rs",
    "src/messages/adaptive/bandwidth_tests.rs",
    "src/discovery/mod.rs",
    "src/netinfo/mod.rs",
    "src/tls/allowlist/tests.rs",
    "src/tls/key_file.rs",
    "src/token/mod.rs",
    "src/messages/zoning.rs",
    "src/messages/stream/tests.rs",
    "src/messages/codec.rs",
    "src/messages/adaptive/choice.rs",
    "src/messages/adaptive/policy_tests.rs",
    "src/library/limits.rs",
    "src/library/mod.rs",
    "src/library/protocol.rs",
    "README.md",
    "src/library/tests.rs",
    "src/client/accumulate/hostile_tests.rs",
    "src/scene/effects/tests.rs",
    "src/scene/material_inclusions.rs",
    "src/radiance/payload_tests.rs",
    "src/radiance/payload.rs",
    "src/enroll/mod.rs",
    "tests/capability_change.rs",
    "src/client/mod.rs",
    "src/client/handshake.rs",
    "src/messages/adaptive/link.rs",
    "src/messages/job.rs",
    "src/messages/asset.rs",
    "src/messages/contribution.rs",
    "src/hex.rs",
    "src/framing/read_tests.rs",
    "src/enroll/tests.rs",
    "src/messages/hello.rs",
    "tests/rules.rs",
    "tests/doc_facts/main.rs",
    "tests/doc_facts/readme_versions.rs",
    "tests/doc_facts/scene_and_client.rs",
    "src/messages/encoding_matrix.rs",
    "src/messages/render.rs",
    "src/messages/stream/types.rs",
    "examples/pgo_codecs.rs",
    "tests/scene_roundtrip/main.rs",
    "tests/scene_roundtrip/layouts.rs",
];

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")));
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| {
            breach.rule == UNWIRED_FILE
                || breach.rule == ENCODING
                || breach.rule == LINT_ATTRIBUTE
                || breach.rule == FILE_LENGTH
        })
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, WHOLE_CRATE_ALLOW);
}

// No module of the crate (`src`, `tests`, `benches`, `examples`) names its file with a
// path attribute; the module tree matches the folder tree.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[],
    stays: &[],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

/// The lint-attribute rule that the whole-crate test applies reports a sample attribute (in any
/// file, so a new one in a file outside the list is caught) and not a plain attribute.
#[test]
fn the_lint_attribute_rule_reports_its_samples() {
    let lint = format!("#[{}(dead_code)]\nfn f() {{}}\n", "expect");
    let inner = format!("#![{}(dead_code)]\n", "allow");
    for text in [&lint, &inner] {
        let found = check_source("src/anywhere.rs", text.as_bytes(), &Rules::DEFAULT);
        assert!(
            found.iter().any(|breach| breach.rule == LINT_ATTRIBUTE),
            "no breach for {text:?}"
        );
    }
    let plain = check_source(
        "src/anywhere.rs",
        b"#[derive(Debug)]\nstruct S;\n",
        &Rules::DEFAULT,
    );
    assert!(plain.iter().all(|breach| breach.rule != LINT_ATTRIBUTE));
}

/// The crates that build or read the messages of this crate.
const PEERS: [&str; 7] = [
    "apps/pleochroma-cli",
    "apps/pleochroma-cut",
    "apps/pleochroma-worker",
    "crates/pleochroma-dispatch",
    "crates/pleochroma-library-mirror",
    "crates/pleochroma-mobile-core",
    "crates/pleochroma-render-jobs",
];

/// The message types a peer must take from this crate.
const SHARED_TYPES: [&str; 11] = [
    "ClientMessage",
    "CoordinatorStatus",
    "Hello",
    "PatternScoreRequest",
    "RenderRequest",
    "RiRangeRequest",
    "SettingsPatch",
    "StreamEvent",
    "TiltCurveRequest",
    "Welcome",
    "ZoningPayload",
];

/// The shared types that `text` declares itself.
fn declared_types(text: &str) -> Vec<&'static str> {
    SHARED_TYPES
        .into_iter()
        .filter(|name| {
            text.contains(&format!("struct {name} {{")) || text.contains(&format!("enum {name} {{"))
        })
        .collect()
}

/// No peer keeps a private copy of a message layout. Fails when a peer
/// declares a type of one of the shared names.
#[test]
fn no_peer_declares_its_own_message_layout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut copies = Vec::new();
    for peer in PEERS {
        let files = Scan::standard(root.join(peer))
            .walk()
            .expect("the peer sources can be read");
        assert!(!files.is_empty(), "no file found in {peer}");
        for file in &files {
            for name in file.text().map_or_else(Vec::new, declared_types) {
                copies.push(format!("{peer}/{}: {name}", file.path));
            }
        }
    }
    assert_eq!(copies, [] as [String; 0]);
    assert_eq!(
        declared_types("pub struct Welcome {\npub enum StreamEvent {"),
        ["StreamEvent", "Welcome"]
    );
}

/// The scope of the tray options is asked of `TrayLight`. Fails if the scene check writes the
/// rule out or compares with the contrast view itself.
#[test]
fn the_tray_scope_is_asked_in_one_place() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scene/mod.rs");
    let text = std::fs::read_to_string(&path).expect("the scene source can be read");
    assert!(
        text.contains(concat!("Tray", "Light {")),
        "the scene check does not ask TrayLight"
    );
    for comparison in ["==", "!="] {
        let own = format!("{comparison} {}", concat!("LightingPreset::", "Aset"));
        assert!(
            !text.contains(&own),
            "the scene check compares itself: {own}"
        );
    }
}

#[test]
fn the_listed_files_follow_the_text_rules() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !HELD_TO_THE_TEXT_RULES.is_empty(),
        "an empty file list would test nothing"
    );
    let mut scan = Scan::new(base);
    for file in HELD_TO_THE_TEXT_RULES {
        assert!(
            base.join(file).is_file(),
            "listed file does not exist: {file}"
        );
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan.check().expect("the listed files can be read");
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], WORDING_FILES);
}
