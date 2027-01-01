//! Source pins of the raytracer area: each test reads
//! a source file as text and pins a sentence or declaration. Pure string checks.

const EIGENMODES_UNIAXIAL: &str =
    include_str!("../../renderer/gpu/transport_check/eigenmodes_uniaxial.rs");
const CONTEXT: &str = include_str!("refraction/context.rs");
const REFLECT_REFRACT: &str = include_str!("refraction/reflect_refract.rs");
const EXIT_SPLIT: &str = include_str!("refraction/exit_split.rs");
const UNIAXIAL_ENTRY: &str = include_str!("refraction/uniaxial_entry.rs");
const ENTRY: &str = include_str!("uniaxial_fresnel/entry.rs");
const FRAME: &str = include_str!("uniaxial_fresnel/frame.rs");
const TABLES: &str = include_str!("../tables/mod.rs");
const TABLES_TESTS: &str = include_str!("../tables/tests.rs");
const ABSORPTION: &str = include_str!("absorption.rs");
const ABSORPTION_O16_TESTS: &str = include_str!("absorption/colorless_mechanism_tests.rs");

/// The text of `benches/tracer_cpu.rs`, read at run time: a literal include would make the
/// bench a source hash input.
fn tracer_cpu_bench() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/tracer_cpu.rs");
    std::fs::read_to_string(path).expect("benches/tracer_cpu.rs")
}

/// The `///` lines directly above the item whose line starts with `marker`, attribute lines
/// skipped, joined with newlines.
fn doc_above(src: &str, marker: &str) -> String {
    let lines: Vec<&str> = src.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with(marker))
        .unwrap_or_else(|| panic!("`{marker}` not found"));
    let mut docs: Vec<&str> = Vec::new();
    for line in lines[..at].iter().rev() {
        let t = line.trim_start();
        if t.starts_with("///") {
            docs.push(t);
        } else if !t.starts_with("#[") {
            break;
        }
    }
    docs.reverse();
    docs.join("\n")
}

/// The doc text above the item whose line starts with `marker`: the `///` lines without their
/// marker, joined with single spaces, so a sentence can span wrapped lines.
pub(super) fn doc_text_above(src: &str, marker: &str) -> String {
    doc_above(src, marker)
        .lines()
        .map(|line| line.strip_prefix("///").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The module doc of a source file: its leading `//!` lines without their marker, joined with
/// single spaces.
pub(super) fn module_doc_text(src: &str) -> String {
    src.lines()
        .map(str::trim_start)
        .take_while(|line| line.starts_with("//!"))
        .map(|line| line.strip_prefix("//!").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The source text from the first occurrence of `start` up to the first occurrence of `end`
/// after it. Panics with the marker when either is missing.
pub(super) fn section<'a>(src: &'a str, start: &str, end: &str) -> &'a str {
    let from = src
        .find(start)
        .unwrap_or_else(|| panic!("`{start}` not found"));
    let rest = &src[from..];
    let to = rest[start.len()..]
        .find(end)
        .unwrap_or_else(|| panic!("`{end}` not found after `{start}`"));
    &rest[..start.len() + to]
}

/// The `//` comment lines of `block` without their marker, joined with single spaces.
pub(super) fn comment_text(block: &str) -> String {
    block
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("//"))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A pin reads the doc block of the item it names; a sentence on another item of
/// the same file is not found, and a sentence wrapped over two doc lines is.
#[test]
fn doc_text_above_reads_only_the_block_of_the_named_item() {
    const SAMPLE: &str = "/// First sentence that wraps\n/// over two lines.\n#[must_use]\nfn first() {}\n\n/// Only the second item says this.\nfn second() {}\n";
    assert_eq!(
        doc_text_above(SAMPLE, "fn first("),
        "First sentence that wraps over two lines."
    );
    assert!(!doc_text_above(SAMPLE, "fn first(").contains("Only the second item"));
    assert_eq!(
        doc_text_above(SAMPLE, "fn second("),
        "Only the second item says this."
    );
    assert!(std::panic::catch_unwind(|| doc_text_above(SAMPLE, "fn third(")).is_err());
}

/// The uniaxial eigenmode check says both sides take `atan2` of the sine and cosine.
#[test]
fn eigenmodes_uniaxial_doc_says_both_sides_take_atan2_of_sine_and_cosine() {
    let doc = doc_text_above(EIGENMODES_UNIAXIAL, "fn push_grazing_theta_c_cases(");
    assert!(
        doc.contains("Both sides take `atan2` of the same sine and cosine."),
        "{doc}"
    );
    assert!(!doc.contains("The CPU takes `acos`"), "{doc}");
}

/// The `tensor_ch` doc names the production consumer, not the test-only function.
#[test]
fn tensor_ch_doc_names_the_assigned_consumer() {
    let doc = doc_text_above(CONTEXT, "pub(crate) tensor_ch:");
    assert!(
        doc.contains(
            "`channel_absorption_alphas_solved` reads this cached tensor along the bounce's field directions"
        ),
        "{doc}"
    );
    assert!(
        !doc.contains("calls `birefringence::effective_pleochroic_alpha` against this"),
        "{doc}"
    );
    assert!(
        !doc.contains("See `per_channel_effective_extraordinary_indices` in"),
        "{doc}"
    );
}

/// Every bench doc of `benches/tracer_cpu.rs` says what the case measures and names its
/// control; none forecasts the effect of a fix.
#[test]
fn tracer_cpu_bench_docs_state_what_each_case_measures() {
    let bench = tracer_cpu_bench();
    for (signature, sentence) in [
        (
            "fn colored_isotropic_collect(",
            "the same code as in `colored_isotropic`",
        ),
        ("fn biaxial(", "`studio_uniaxial` is the control"),
        (
            "fn biaxial_hdr(",
            "the same code as in the Studio cases",
        ),
        (
            "fn uniaxial_boundary_zircon(",
            "the solve has its largest share of the time here",
        ),
        (
            "fn zoned_sapphire_branching(",
            "`sapphire_plain` is the control",
        ),
        (
            "fn zoned_sapphire_setup(",
            "the difference is the per-sample set-up of the zones",
        ),
        (
            "fn sapphire_plain(",
            "minus this one is the cost of the zones.",
        ),
        (
            "fn opal_pinfire(",
            "makes the most `domain_at` calls of the opal cases",
        ),
        (
            "fn hazy(",
            "minus this one is the cost of the structure.",
        ),
    ] {
        let doc = doc_text_above(&bench, signature);
        assert!(doc.contains(sentence), "{signature} {doc}");
    }
    let forbidden = [
        concat!("sho", "uld"),
        concat!("a ", "fix"),
        concat!("the review ", "counts"),
        concat!("is expected", " to"),
        concat!("would", " cut"),
        concat!("will", " cut"),
        concat!("A plain `exp(-alpha", " * length)`"),
    ];
    let lines: Vec<&str> = bench.lines().collect();
    let mut benches = 0;
    for (at, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("#[divan::bench") {
            continue;
        }
        let signature = lines[at + 1..]
            .iter()
            .map(|l| l.trim_start())
            .find(|l| l.starts_with("fn "))
            .expect("a bench function follows its attribute");
        let name = &signature[3..signature.find('(').expect("a parameter list")];
        let doc = doc_text_above(&bench, &format!("fn {name}("));
        for word in forbidden {
            assert!(!doc.contains(word), "`{name}` doc says `{word}`: {doc}");
        }
        benches += 1;
    }
    assert!(benches >= 20, "the walk found only {benches} benches");
}

/// The assigned-mode tests carry no history wording (`old` names or assert text).
#[test]
fn absorption_tests_hold_no_old_wording() {
    let src = include_str!("absorption/inline_tests.rs");
    let reference = doc_text_above(
        src,
        "fn isotropic_material_assigned_alphas_match_reference_unpolarized_output_bit_for_bit(",
    );
    assert!(
        reference.contains("for an isotropic material the assigned-mode alphas equal the reference's output bit for bit"),
        "{reference}"
    );
    let stokes = doc_text_above(
        src,
        "fn assigned_mode_alphas_have_no_stokes_dependence_unlike_the_test_only_dop_blend(",
    );
    assert!(
        stokes.contains("the assigned-mode driver takes no Stokes parameter, so it cannot depend on the light's polarization"),
        "{stokes}"
    );
    for wrong in [
        concat!("ol", "d="),
        concat!("ol", "d_alphas"),
        concat!("OL", "D DOP"),
        concat!("match_ol", "d_"),
        concat!("unlike_ol", "d_"),
        concat!("the ol", "d unpolarized"),
    ] {
        assert!(
            !src.contains(wrong),
            "absorption_tests.rs still says `{wrong}`"
        );
    }
}

/// The refract-bounce doc block sits on `apply_refract_bounce`, not on
/// `RefractSelection`.
#[test]
fn refract_bounce_doc_block_sits_on_apply_refract_bounce() {
    let on_fn = doc_above(REFLECT_REFRACT, "pub(super) fn apply_refract_bounce(");
    assert!(on_fn.contains("the refract half"));
    assert!(on_fn.contains("Chromatic termination"));
    let on_struct = doc_above(REFLECT_REFRACT, "pub(super) struct RefractSelection");
    assert!(on_struct.contains("already-resolved eigenmode selection"));
    assert!(!on_struct.contains("the refract half"));
    assert!(!on_struct.contains("Chromatic termination"));
}

/// `entry_incidence_frame` is a `const fn`.
#[test]
fn entry_incidence_frame_is_const() {
    assert!(ENTRY.contains("pub(crate) const fn entry_incidence_frame("));
}

/// `cross_wave_real` is a `const fn`.
#[test]
fn cross_wave_real_is_const() {
    assert!(FRAME.contains("const fn cross_wave_real("));
}

/// The entry comment cites `FrameMode::flux`, not `poynting_z`.
#[test]
fn uniaxial_entry_flux_comment_cites_frame_mode_flux() {
    let body = section(
        UNIAXIAL_ENTRY,
        "pub(in super::super) fn apply_uniaxial_entry_bounce(",
        "let inc_flux = ",
    );
    let comment = comment_text(body);
    assert!(
        comment.contains(
            "Amplitude-1 isotropic-mode intrinsic flux (`FrameMode::flux`'s own 0.5 time-average factor included)"
        ),
        "{comment}"
    );
    assert!(!comment.contains("`poynting_z`'s own"), "{comment}");
}

/// `frame_mode_from_e` carries its own doc and `AXIAL_SIN_SQ` its own.
#[test]
fn frame_mode_from_e_and_axial_sin_sq_each_have_their_own_doc() {
    assert!(FRAME.contains("const fn frame_mode_from_e("));
    let mode = doc_above(FRAME, "const fn frame_mode_from_e(");
    assert!(mode.contains("H = k x E"));
    let axial = doc_above(FRAME, "const AXIAL_SIN_SQ");
    assert!(axial.contains("Squared sine"));
    assert!(!axial.contains("H = k x E"));
}

/// The comments say what `tables == None` does and carry no history wording.
#[test]
fn refraction_comments_hold_no_history_wording() {
    let comment = comment_text(section(
        EXIT_SPLIT,
        "pub fn compute_channel_transmission(",
        "let amplitudes = fresnel_amplitudes(",
    ));
    assert!(
        comment.contains("with `tables == None` the closed forms are used, bit for bit"),
        "{comment}"
    );
    for (name, src) in [
        ("reflect_refract.rs", REFLECT_REFRACT),
        ("exit_split.rs", EXIT_SPLIT),
        ("uniaxial_entry.rs", UNIAXIAL_ENTRY),
        ("tables/mod.rs", TABLES),
    ] {
        for wrong in [
            "as before the tables existed",
            "this function always used",
            "always used",
            "The mode draw stays as it is",
        ] {
            assert!(!src.contains(wrong), "{name} still says `{wrong}`");
        }
    }
}

/// The three table look-ups of `optics/tables/mod.rs` name their fallback (the closed
/// form or `exp_f32x8`) and say nothing about what the tracer used before.
#[test]
fn table_fallback_docs_name_the_closed_forms_without_history_wording() {
    let reflection = doc_text_above(TABLES, "pub fn reflection_amplitudes(");
    assert!(
        reflection.contains("from `tables` where one serves it, else the closed form"),
        "{reflection}"
    );
    assert!(
        reflection.contains("closed_form_reflection"),
        "{reflection}"
    );
    let fresnel = doc_text_above(TABLES, "pub fn fresnel_amplitudes(");
    assert!(
        fresnel.contains("from `tables` where one serves it, else"),
        "{fresnel}"
    );
    assert!(
        fresnel.contains("FresnelAmplitudes::closed_form"),
        "{fresnel}"
    );
    let beer = doc_text_above(TABLES, "pub fn beer_lambert_factors(");
    assert!(beer.contains("exp_f32x8"), "{beer}");
    assert!(beer.contains("exp_array"), "{beer}");
    for doc in [&reflection, &fresnel, &beer] {
        for wrong in ["always used", "as before", "still", "unchanged"] {
            assert!(!doc.contains(wrong), "`{wrong}` in `{doc}`");
        }
    }
    // The functions the docs name are the ones the code calls.
    assert!(TABLES.contains("closed_form_reflection(n1, n2, cos_i, cos_t)"));
    assert!(TABLES.contains("FresnelAmplitudes::closed_form(n1, n2, cos_i, cos_t)"));
    assert!(TABLES.contains("crate::simd::exp_f32x8(args)"));
    // The bit-for-bit claims name the tests that hold them.
    for (doc, test) in [
        (
            &reflection,
            "with_the_tables_off_every_helper_is_bit_identical_to_the_closed_forms",
        ),
        (
            &fresnel,
            "with_the_tables_off_every_helper_is_bit_identical_to_the_closed_forms",
        ),
        (
            &beer,
            "with_the_tables_off_the_exponential_is_the_polynomial_bit_for_bit",
        ),
    ] {
        assert!(doc.contains(test), "the doc does not name `{test}`");
        assert!(
            TABLES_TESTS.contains(&format!("fn {test}(")),
            "`{test}` is not a test of tables/tests.rs"
        );
    }
}

/// The doc of `channel_absorption_alphas_solved` gives two reasons for having no
/// shortcut, and each is held by a test or a check; it claims no profile.
#[test]
fn the_assigned_alpha_doc_gives_only_backed_reasons_for_having_no_shortcut() {
    let doc = doc_text_above(
        ABSORPTION,
        "pub(crate) fn channel_absorption_alphas_solved(",
    );
    assert!(doc.contains(
        "the averaged quadratic forms differ from it in the last bit for some directions, and the GPU kernel computes this same form."
    ));
    for word in ["profile", "no gain", "measured"] {
        assert!(!doc.contains(word), "the doc claims `{word}`");
    }
    let bare = |text: &str| -> String { text.split_whitespace().collect() };
    let tests = bare(ABSORPTION_O16_TESTS);
    assert!(tests.contains(&bare(
        "fn a_colored_isotropic_stone_keeps_the_averaged_quadratic_forms("
    )));
    assert!(tests.contains(&bare("assert!(differing > 0")));
    assert!(doc.contains(
        "`renderer::gpu::transport_check` feeds this real function's output to the standalone WGSL scattering kernel"
    ));
    assert!(!ABSORPTION.contains("a profile showed"));
}
