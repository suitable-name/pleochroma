//! Doc-fact tests of the uniaxial Fresnel area: the pinned sentences stay
//! correct. Each reads the source text and compares it with the code it describes.

use super::super::audit_doc_pins_tests::{comment_text, doc_text_above, module_doc_text, section};

const MOD_RS: &str = include_str!("mod.rs");
const ENTRY_RS: &str = include_str!("entry.rs");
const COMPLEX_RS: &str = include_str!("complex.rs");
const FRAME_RS: &str = include_str!("frame.rs");
const TESTS_RS: &str = include_str!("tests.rs");
const TESTS_BANK_RS: &str = include_str!("tests/bank_tests.rs");
const WGSL_06: &str =
    include_str!("../../../renderer/shaders/transport_physics/06_uniaxial_fullwave_complex.wgsl");
const RIG_RS: &str = include_str!("../environment/rig.rs");
const RIG_CHANNELS_RS: &str = include_str!("../environment/rig/channels.rs");
const ENVIRONMENT_MOD_RS: &str = include_str!("../environment/mod.rs");
const TESTS_SHADOW_RS: &str = include_str!("../environment/tests_shadow.rs");
const TESTS_TRAY_RS: &str = include_str!("../environment/tests_tray.rs");
const TESTS_RS_ENV: &str = include_str!("../environment/tests.rs");
const ENTRY_BOUNCE_RS: &str = include_str!("../refraction/uniaxial_entry.rs");

/// The text of the biaxial wiring test, read at run time: a literal include would make a file
/// under `tests/` a source hash input.
fn biaxial_wiring() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/raytracer_tests/pleochroic_biaxial_wiring.rs");
    std::fs::read_to_string(path).expect("the biaxial wiring test")
}

/// The line that follows `needle` in `text`, trimmed.
fn line_after(text: &str, needle: &str) -> String {
    let start = text.find(needle).expect("needle present");
    text[start..]
        .lines()
        .nth(1)
        .expect("a following line")
        .trim()
        .to_string()
}

/// The doc of `sample_environment_channels_at` (`environment/rig/channels.rs`)
/// describes the present evaluation of a tray landing and says the function is the tests'
/// reference.
#[test]
fn the_rig_docs_describe_the_present_evaluation() {
    let signature = "pub fn sample_environment_channels_at<";
    let doc = doc_text_above(RIG_CHANNELS_RS, signature);
    assert!(
        doc.contains("evaluates the direction once and each channel's spectral power on its own"),
        "{doc}"
    );
    assert!(
        doc.contains(
            "Test-only: the tests' one-shot reference; production uses `sample_environment_channels_at_with_bases`"
        ),
        "{doc}"
    );
    for old in [
        "evaluates the channels one by one",
        "the one-shot evaluation used",
    ] {
        assert!(!doc.contains(old), "{doc}");
        for (name, source) in [
            ("rig.rs", RIG_RS),
            ("rig_channels.rs", RIG_CHANNELS_RS),
            ("mod.rs", ENVIRONMENT_MOD_RS),
        ] {
            assert!(!source.contains(old), "{name} says `{old}`");
        }
    }
    // The code behind the sentence: the function is `#[cfg(test)]`, and production's name exists.
    let lines: Vec<&str> = RIG_CHANNELS_RS.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with(signature))
        .expect("the function is present");
    let attributes: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim_start())
        .take_while(|line| !line.starts_with("///"))
        .collect();
    assert!(attributes.contains(&"#[cfg(test)]"), "{attributes:?}");
    assert!(RIG_CHANNELS_RS.contains("fn sample_environment_channels_at_with_bases"));
}

/// Test docs claim only what the tests check, and use no history wording.
#[test]
fn the_test_docs_claim_only_what_they_check() {
    // The tray landing doc is pinned by `the_tray_landing_doc_names_tests_that_run_every_lighting_model`.
    // The pinned-render and the paired-render docs state their own checks.
    let wiring = biaxial_wiring();
    let pinned = doc_text_above(
        &wiring,
        "fn non_biaxial_materials_render_is_pinned_bit_for_bit(",
    );
    assert!(
        pinned.contains("The pins are literal `f32` bit patterns (`to_bits()`)"),
        "{pinned}"
    );
    let paired = doc_text_above(
        &wiring,
        "fn biaxial_materials_measurably_differ_from_uniaxial_fallback_in_refraction(",
    );
    assert!(
        paired.contains("Comparing a material with itself gives exactly zero, so any nonzero difference is signal"),
        "{paired}"
    );
    for doc in [&pinned, &paired] {
        assert!(!doc.contains("post_chapter_04"), "{doc}");
        assert!(!doc.contains("ruled out by toggle"), "{doc}");
    }
    assert!(!wiring.contains("post_chapter_04"));
    assert!(!wiring.contains("ruled out by toggle"));
}

/// The doc of `the_tray_landing_matches_the_per_channel_path` names the tests that hold
/// the single-wavelength path, and each named test exists and runs every lighting model.
#[test]
fn the_tray_landing_doc_names_tests_that_run_every_lighting_model() {
    let doc = doc_text_above(
        TESTS_SHADOW_RS,
        "fn the_tray_landing_matches_the_per_channel_path(",
    );
    assert!(doc.contains("checks the helper against that path"), "{doc}");
    assert!(
        !doc.contains("the pins and the tray tests hold the split"),
        "{doc}"
    );
    assert!(
        !doc.contains("This also covers the split of the lighting"),
        "{doc}"
    );
    assert!(
        doc.contains("`the_tray_is_seen_by_every_bounce` (`tests_tray.rs`)"),
        "{doc}"
    );
    assert!(
        doc.contains(
            "`default_head_shadow_is_bit_identical_to_the_unparameterised_call` (tests.rs)"
        ),
        "{doc}"
    );
    for (source, name) in [
        (TESTS_TRAY_RS, "the_tray_is_seen_by_every_bounce"),
        (
            TESTS_RS_ENV,
            "default_head_shadow_is_bit_identical_to_the_unparameterised_call",
        ),
    ] {
        let source = source.replace("\r\n", "\n");
        let signature = format!("fn {name}()");
        let body = section(&source, &signature, "\n}\n");
        assert!(body.contains("LightingPreset::ALL"), "{name}");
        assert!(body.contains("sample_environment_channel("), "{name}");
        let before = &source[..source.find(&signature).expect("signature present")];
        assert_eq!(
            before.trim_end().lines().last(),
            Some("#[test]"),
            "{name} is not a #[test]"
        );
    }
}

/// The `frame_mode_from_e` doc line sits on the function, in Rust and in WGSL.
#[test]
fn the_frame_mode_doc_sits_on_its_function() {
    let rust = line_after(FRAME_RS, "/// The mode with field `E = efield`");
    assert!(rust.contains("fn frame_mode_from_e"), "{rust}");
    let wgsl = line_after(WGSL_06, "uniaxial_fresnel::frame::frame_mode_from_e");
    assert!(wgsl.starts_with("fn frame_mode_from_e"), "{wgsl}");
}

/// The pure f32 helpers are `const fn`, like their siblings.
#[test]
fn the_pure_frame_helpers_are_const() {
    assert!(FRAME_RS.contains("const fn cross_wave_real("));
    assert!(ENTRY_RS.contains("pub(crate) const fn entry_incidence_frame("));
}

/// The module docs name the WGSL type correctly, link only items that
/// resolve, and describe the 2x2 reduction without history wording.
#[test]
fn the_module_docs_name_what_the_code_has() {
    let complex = module_doc_text(COMPLEX_RS);
    assert!(
        complex.contains("a `Cplx` struct with `re`/`im` fields there, with hand-written"),
        "{complex}"
    );
    assert!(!complex.contains("`vec2<f32>`"), "{complex}");
    assert!(!complex.contains("mirrors [`Cplx`]"), "{complex}");
    let module = module_doc_text(MOD_RS);
    assert!(
        module.contains(
            "reduced to a complex 2x2 by eliminating the isotropic side's two amplitudes"
        ),
        "{module}"
    );
    assert!(
        module.contains("`linalg` the 2x2 boundary solves"),
        "{module}"
    );
    assert!(!module.contains("[`uniaxial_q_roots`]"), "{module}");
    assert!(!module.contains("[`linalg`]"), "{module}");
    assert!(!module.contains("Replaces the scalar"), "{module}");
    // The `UniaxialFrame::build` doc names `compute_bounce_refraction_geometry` in
    // plain backticks, not as a link that is out of scope in frame.rs.
    let build = doc_text_above(FRAME_RS, "pub(crate) fn build(");
    assert!(
        build.contains("`normal` faces the incident ray (`(-k_hat).dot(normal) == cos_i`, as in `compute_bounce_refraction_geometry`)"),
        "{build}"
    );
    assert!(
        !build.contains(concat!("[`compute_bounce", "_refraction_geometry`]")),
        "{build}"
    );
}

/// The comments and names of `tests.rs` and `tests_bank.rs` describe the present (the
/// 2x2 solve against the 4x4 reference, the closed form against the scalar approximation); no
/// identifier or comment calls one side new or old.
#[test]
fn the_tests_comments_use_no_history_words() {
    let no_reference = doc_text_above(
        TESTS_BANK_RS,
        "fn the_two_by_two_solves_match_the_four_by_four_solves(",
    );
    assert!(
        no_reference.contains("the 4x4 solver is no reference"),
        "{no_reference}"
    );
    for signature in ["fn scaled_gap(", "fn scaled_gap_real("] {
        let doc = doc_text_above(TESTS_BANK_RS, signature);
        assert!(
            doc.contains("`|got - expected| / (1 + |expected|)`"),
            "{doc}"
        );
    }
    assert!(TESTS_BANK_RS.contains("fn scaled_gap(got: Cplx, expected: Cplx)"));
    assert!(TESTS_BANK_RS.contains("fn scaled_gap_real(got: f32, expected: f32)"));
    for (name, source) in [("tests.rs", TESTS_RS), ("tests_bank.rs", TESTS_BANK_RS)] {
        assert!(source.lines().count() > 100, "{name} was not scanned");
        for (index, line) in source.lines().enumerate() {
            let line = line.replace("::new", "");
            for token in line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                let history = token == "new"
                    || token == "old"
                    || token.starts_with("new_")
                    || token.starts_with("old_")
                    || token.ends_with("_new")
                    || token.ends_with("_old")
                    || token.contains("_new_")
                    || token.contains("_old_");
                assert!(!history, "{name}:{}: `{token}`", index + 1);
            }
        }
    }
    assert!(TESTS_RS.contains("r_pp_closed_sq"));
    assert!(TESTS_RS.contains("r_pp_scalar_sq"));
    // The message is split over a string continuation.
    assert!(TESTS_RS.contains("should diverge from the \\"));
    assert!(TESTS_RS.contains("effective-index approximation r_p^2"));
}

/// The docs name the functions production calls and the flux function that exists.
#[test]
fn the_entry_docs_name_the_production_callers() {
    let single = doc_text_above(ENTRY_RS, "pub(crate) fn entry_solve(");
    assert!(
        single.contains(
            "Production code needs both polarizations, so it calls [`entry_solve_pair_with_incidence`]."
        ),
        "{single}"
    );
    let wiring = module_doc_text(MOD_RS);
    assert!(
        wiring.contains("`entry_solve_pair` is the form the tests and the GPU check call."),
        "{wiring}"
    );
    // The entry solve's only caller is the test-only oracle; the docs do not name
    // another production path.
    assert!(
        wiring.contains("`refraction::uniaxial_entry::oracle`"),
        "{wiring}"
    );
    assert!(
        !wiring.contains("`refraction::apply_uniaxial_entry_bounce`"),
        "{wiring}"
    );
    let solution = doc_text_above(ENTRY_RS, "pub(crate) struct EntryPolarizationSolution");
    assert!(
        solution
            .contains("(amplitude-1 [`FrameMode::flux`], needed to turn a transmitted AMPLITUDE"),
        "{solution}"
    );
    let body = section(
        ENTRY_BOUNCE_RS,
        "pub(in super::super) fn apply_uniaxial_entry_bounce(",
        "let inc_flux = ",
    );
    let comment = comment_text(body);
    assert!(
        comment.contains("(`FrameMode::flux`'s own 0.5 time-average"),
        "{comment}"
    );
    assert!(!comment.contains("poynting_z"), "{comment}");
    assert!(!ENTRY_BOUNCE_RS.contains("poynting_z"));
}
