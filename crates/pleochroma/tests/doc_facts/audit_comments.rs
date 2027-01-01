//! The named comments state the
//! present, and the facts they state hold in the code.

use crate::support::Doc;
use pleochroma::{
    optics::inclusions::bragg::{BraggParams, BraggStructure},
    renderer::gpu_backend::bragg_exceeds_gpu_cap,
};
use pleochroma_rules::doc_block;

/// The comment lines of `text`, each without its comment marker, joined with single spaces, so a
/// sentence can span wrapped lines.
fn comment_lines(text: &str) -> String {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            ["///", "//!", "//", "#"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
        })
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The comment text of a whole source file. Only a rule that is about the whole file reads it
/// (a scan for history words or dates); a sentence is asserted on its item with [`block`].
fn comments(rel: &str) -> String {
    let text = comment_lines(Doc::open(rel).text());
    assert!(
        text.len() > 200,
        "{rel}: the scan saw almost no comment text"
    );
    text
}

/// The doc block of the item of `rel` whose declaration line starts with `item`.
fn block(rel: &str, item: &str) -> String {
    doc_block(Doc::open(rel).text(), item)
        .unwrap_or_else(|| panic!("{rel}: `{item}` is not declared or has no doc block"))
}

/// Fails when `text` holds any of `phrases`.
fn assert_absent(rel: &str, text: &str, phrases: &[&str]) {
    for phrase in phrases {
        assert!(
            !text.contains(phrase),
            "{rel}: the comment still says {phrase:?}"
        );
    }
}

/// Fails unless `text` holds `phrase`.
fn assert_present(rel: &str, text: &str, phrase: &str) {
    assert!(
        text.contains(phrase),
        "{rel}: the comment does not say {phrase:?}"
    );
}

/// Every `zones_*` case doc and the zoned builder doc of
/// `benches/gpu_host/bands.rs` name the two shaped zones; the base zone keeps the sapphire bands.
#[test]
fn zone_band_case_docs_name_the_shaped_zones_in_every_zones_case() {
    let rel = "benches/gpu_host/bands.rs";
    let builder = block(rel, "fn zoned_sapphire_with_zone_bands(");
    assert_present(
        rel,
        &builder,
        "of both shaped zones replaced by `count` idle bands per axis",
    );
    assert_present(
        rel,
        &builder,
        "The base zone keeps the built-in sapphire's own bands",
    );
    let checked = block(rel, "fn checked_zone_stone(");
    assert_present(rel, &checked, "in both shaped zones");
    let none = block(rel, "fn zones_megakernel_none(");
    let event_none = block(rel, "fn zones_event_none(");
    for doc in [&none, &event_none] {
        assert_present(rel, doc, "whose two shaped zones have no absorption bands");
    }
    let idle = block(rel, "fn zones_megakernel_idle8(");
    let event_idle = block(rel, "fn zones_event_idle8(");
    for doc in [&idle, &event_idle] {
        assert_present(rel, doc, "eight idle bands per axis in both shaped zones");
    }
    for doc in [&builder, &checked, &none, &event_none, &idle, &event_idle] {
        assert_absent(
            rel,
            doc,
            &[
                "every zone",
                "all zones",
                "per zone",
                "no zone bands to evaluate",
            ],
        );
    }
    // The code behind the docs: the loop touches the shaped zones only; the base zone is built
    // from the sapphire's own bands and is not in `zones`.
    let source = Doc::open(rel);
    let text = source.text();
    let start = text
        .find("fn zoned_sapphire_with_zone_bands(")
        .expect("the builder is present");
    let body = &text[start..];
    let body = &body[..body.find("\n}\n").expect("the builder ends")];
    let loops = body
        .lines()
        .filter(|line| line.trim() == "for zone in &mut zoning.zones {")
        .count();
    assert_eq!(loops, 1, "{rel}: the zone loop changed");
    assert!(body.contains("ZonedAbsorption::new(per_mm(sapphire.absorption.clone()))"));
}

/// The comments of `Cargo.toml` hold no history words and no dated notes.
#[test]
fn manifest_comments_state_the_present_only() {
    let rel = "Cargo.toml";
    let text = comments(rel);
    assert_absent(
        rel,
        &text,
        &[
            "no longer",
            "unchanged from before",
            "behaviour is unchanged",
            "RETIRED",
            "2026-",
        ],
    );
}

/// `AbsorptionBand::exponent` is a `const fn`, like `energy` (the test module of the
/// file also evaluates it in a `const`).
#[test]
fn the_band_exponent_is_a_const_fn() {
    let source = Doc::open("src/optics/absorption.rs");
    source.require("pub const fn exponent(&self, lambda_nm: f32) -> f32");
}

/// `biaxial.rs` does not link to `assigned_mode_e_field_uniaxial`, which is defined in
/// `absorption_tensor.rs` and not imported there, so no rustdoc link can fail to resolve.
#[test]
fn the_biaxial_doc_names_the_uniaxial_function_without_a_broken_link() {
    let biaxial = Doc::open("src/optics/birefringence/biaxial.rs");
    assert!(
        !biaxial.contains("[`assigned_mode_e_field_uniaxial`]"),
        "biaxial.rs links a function it does not import"
    );
    biaxial.require("`assigned_mode_e_field_uniaxial` in `absorption_tensor.rs`");
    Doc::open("src/optics/birefringence/absorption_tensor.rs")
        .require("pub fn assigned_mode_e_field_uniaxial(");
}

/// The test of the band exponent does not compare `evaluate` with its own definition.
#[test]
fn the_band_exponent_test_compares_evaluate_with_a_written_out_reference() {
    let source = Doc::open("src/optics/absorption.rs");
    assert!(
        !source.contains("(band.peak * band.exponent(lambda).exp()).to_bits()"),
        "the test compares evaluate with its own definition"
    );
    source.require("(2.0_f32 * wavelength_argument.exp()).to_bits()");
    source.require("(0.7_f32 * energy_argument.exp()).to_bits()");
}

/// The comment of the domain search holds no removed-search history and no dated
/// measurement.
#[test]
fn the_domain_search_comment_states_the_present_only() {
    let rel = "src/optics/inclusions/domains.rs";
    let text = comments(rel);
    assert_absent(rel, &text, &["did not beat", "7.85 ms", "measured 2026"]);
    let search = block(rel, "fn nearest_cell(");
    assert_present(rel, &search, "without a data-dependent skip");
    assert_absent(rel, &search, &["did not beat", "7.85 ms", "measured 2026"]);
}

/// The Bragg tests name the domain search (no pruned search exists), the
/// `seed_point` reference, and the 1e-4 slack of the vector exponential (no majorant margin).
#[test]
fn the_bragg_test_comments_describe_the_present_search_and_bound() {
    let rel = "src/optics/inclusions/bragg_tests.rs";
    let text = comments(rel);
    let profile_rel = "src/optics/inclusions/bragg_profile_tests.rs";
    let profile = comments(profile_rel);
    for (rel, text) in [(rel, &text), (profile_rel, &profile)] {
        assert_absent(
            rel,
            text,
            &["pruned-search", "without any pruning", "majorant's margin"],
        );
    }
    assert_present(
        rel,
        &block(rel, "fn search_structures("),
        "The structures the domain-search tests run on",
    );
    assert_present(
        rel,
        &block(rel, "fn domain_at_reference("),
        "The 27-cell search written out with `seed_point`",
    );
    assert_present(
        profile_rel,
        &block(profile_rel, "fn the_profile_never_exceeds_its_bound("),
        "within 1e-4 of it",
    );
}

/// What is wrong with the documentation of `faces` (`hub`, concave.rs) and of its test
/// (`tests`, the `cfg(test)` module `face_clip_tests.rs`): each doc block as a whole, and the
/// name `faces` looked up where the test takes it from.
fn concave_faces_diagnostics(hub: &str, tests: &str) -> Vec<&'static str> {
    let function = doc_block(hub, "fn faces(pt: &Polytope)").unwrap_or_default();
    let test =
        doc_block(tests, "fn faces_equal_the_faces_of_the_plain_clip_loop(").unwrap_or_default();
    let imported = tests
        .lines()
        .filter(|line| line.starts_with("use super::{"))
        .any(|line| line.split([' ', ',', '{', '}']).any(|name| name == "faces"));
    [
        (
            function.starts_with(
                "Faces of the polytope (one per plane that has area), wound counter-clockwise \
                 about the outward normal.",
            ),
            "faces: the doc does not open with what the function returns",
        ),
        (
            test == "`faces` returns, bit for bit, what the plain clip loop returns.",
            "faces_equal_the_faces_of_the_plain_clip_loop: the doc is not the present claim",
        ),
        (
            imported && hub.contains("#[cfg(test)]\nmod face_clip_tests;"),
            "face_clip_tests: `faces` is not taken from the parent module in the test build",
        ),
    ]
    .into_iter()
    .filter_map(|(holds, message)| (!holds).then_some(message))
    .collect()
}

/// The docs of `faces` and of its test state the present, with no
/// history word anywhere in the two files; a preamble before the required sentence, the sentence
/// moved to another item and a removed `faces` import are each reported.
#[test]
fn the_concave_faces_comment_has_no_history_word() {
    let hub_rel = "src/geometry/stone_metrics/concave.rs";
    assert_absent(hub_rel, &comments(hub_rel), &["The new `faces`"]);
    let rel = "src/geometry/stone_metrics/concave/face_clip_tests.rs";
    assert_absent(rel, &comments(rel), &["The new `faces`"]);
    let hub = Doc::open(hub_rel);
    let tests = Doc::open(rel);
    let (hub, tests) = (hub.text(), tests.text());
    assert_eq!(concave_faces_diagnostics(hub, tests), [] as [&str; 0]);

    let claim = "/// `faces` returns, bit for bit, what the plain clip loop returns.\n";
    assert!(tests.contains(claim));
    let test_message =
        ["faces_equal_the_faces_of_the_plain_clip_loop: the doc is not the present claim"];
    let stale = tests.replacen(claim, &format!("/// The old loop was slower.\n{claim}"), 1);
    assert_eq!(concave_faces_diagnostics(hub, &stale), test_message);
    let moved = format!("{}\n{claim}fn other() {{}}\n", tests.replacen(claim, "", 1));
    assert_eq!(concave_faces_diagnostics(hub, &moved), test_message);
    let unimported = tests.replacen(" faces,", "", 1);
    assert_eq!(
        concave_faces_diagnostics(hub, &unimported),
        ["face_clip_tests: `faces` is not taken from the parent module in the test build"]
    );
}

/// The comment of the dense-structure test states the numbers of the tight majorant:
/// at purity 0.05 the bound is 1, so `sigma_bar = -ln(0.05) / 0.01`, about 300 per model unit,
/// and the cap of 1024 is passed from 480 / 300 = 1.6 model units.
#[test]
fn the_dense_structure_comment_states_the_sigma_bar_of_the_tight_majorant() {
    // The structure of `structure(0.01, 0.95, 900.0)` in limits.rs, built through the public API.
    let structure = BraggStructure::new(BraggParams {
        seed: 1,
        cell_size: 0.01,
        lambda_range_nm: (450.0, 900.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.95,
        mosaic: 0.03,
        normal: glam::Vec3::ZERO,
    });
    let sigma_bar = f64::from(structure.majorant());
    assert!((285.0..315.0).contains(&sigma_bar), "sigma_bar {sigma_bar}");
    let length = 480.0 / sigma_bar;
    assert!((1.55..1.65).contains(&length), "length {length}");
    assert!(bragg_exceeds_gpu_cap(&structure, 1.65));
    assert!(!bragg_exceeds_gpu_cap(&structure, 1.55));
    let rel = "src/renderer/gpu_backend/limits.rs";
    let source = Doc::open(rel);
    let text = source.text();
    let from = text
        .find("fn a_dense_structure_declines_and_the_default_opal_does_not()")
        .expect("the dense-structure test is present");
    let rest = &text[from..];
    let to = rest
        .find("fn an_unbounded_stone_is_not_declined_for_its_structure()")
        .expect("the next test follows");
    let section = &rest[..to];
    let comment = comment_lines(section);
    assert_present(rel, &comment, "sigma_bar is about 300 per model unit");
    assert_present(rel, &comment, "longer than 1.6 model units");
    assert_absent(rel, &comment, &["about 390", "1.3 model units"]);
    assert_present(rel, section, "structure(0.01, 0.95, 900.0)");
}

/// The doc of the opal bench describes the majorant at the profile's own upper bound,
/// not 1.3 times the peak, and promises no gain of a majorant that has landed.
#[test]
fn the_opal_bench_doc_describes_the_present_majorant() {
    let rel = "benches/tracer_cpu.rs";
    let text = comments(rel);
    assert_absent(rel, &text, &["1.3 times", "A tighter majorant"]);
    let opal = block(rel, "fn opal(");
    assert_present(rel, &opal, "the majorant at the profile's own upper bound");
    assert_absent(rel, &opal, &["1.3 times", "A tighter majorant"]);
}
