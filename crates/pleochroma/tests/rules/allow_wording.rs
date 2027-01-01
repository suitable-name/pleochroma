//! The files of `pleochroma` that carry a wording-rule term on purpose, one entry per
//! file and term (an entry covers every line of the file that holds the term, and fails when
//! it covers none).
//!
//! The crate has no per-line entries. The terms are of two kinds: the Greek-letter name of
//! the middle ray (principal index) of a biaxial crystal, and the physics words of the
//! physics-color modules (the glow of a material and the lamp presets of that feature), which appear in doc
//! comments of those modules, in test data and in ids that are not shown to a user. The terms
//! are built with `concat!` so that this file does not contain them.

use pleochroma_rules::{AllowFile, WORDING};

/// The status word that the Greek letter collides with, by value (built so that this file does
/// not contain it). `every_rule_matches_its_sample` in `main.rs` checks that the rules crate's
/// word list names it.
pub const STATUS_WORD: &str = concat!("be", "ta");

const BETA: &str = STATUS_WORD;
const FLUOR: &str = concat!("fluor", "esc");
const UV_LAMP: &str = concat!("uv", " lamp");
const UV_ULTRA: &str = concat!("ultra", "violet lamp");

const GREEK_REASON: &str = "The Greek-letter name of the middle ray (principal index) of a biaxial crystal, or a test label for it; not a release status.";
const PHYSICS_REASON: &str = "A doc comment, test datum or id of the physics-color modules (the glow of a material, the lamp presets of that feature); shown only with the physics-color feature, never in the docs.";

const KEY_REASON: &str = "The label of a lamp preset is also its stored settings key, parsed back by name, so it cannot change; the app offers these presets only in a physical-color build (apps/pleochroma-cut/ui/models/viewport.slint, comment at line 139).";

const fn key(path: &'static str, term: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason: KEY_REASON,
    }
}

const fn greek(path: &'static str, term: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason: GREEK_REASON,
    }
}

const fn physics(path: &'static str, term: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason: PHYSICS_REASON,
    }
}

/// One entry per file and term.
pub const FILES: &[AllowFile] = &[
    physics("examples/pgo_train/main.rs", FLUOR),
    physics("examples/pgo_train/stages.rs", FLUOR),
    physics("examples/pgo_train/stages_paths.rs", FLUOR),
    greek("src/color/body_color.rs", BETA),
    physics("src/color/body_color.rs", UV_ULTRA),
    physics("src/color/metrics/mod.rs", UV_LAMP),
    physics("src/color/metrics/tone.rs", UV_LAMP),
    greek("src/color/principal_axes.rs", BETA),
    greek("src/optics/absorption.rs", BETA),
    greek("src/optics/birefringence/biaxial.rs", BETA),
    greek("src/optics/birefringence/frame.rs", BETA),
    greek("src/optics/birefringence/tests/biaxial_reduction.rs", BETA),
    greek("src/optics/birefringence/tests/frame.rs", BETA),
    greek("src/optics/chromophore/acceptance_budget_tests.rs", BETA),
    greek(
        "src/optics/chromophore/acceptance_visibility_tests.rs",
        BETA,
    ),
    physics("src/optics/chromophore/catalogue/chromophore.rs", FLUOR),
    greek("src/optics/chromophore/catalogue/host.rs", BETA),
    physics(concat!("src/optics/chromophore/fluor", "escence.rs"), FLUOR),
    physics(
        concat!("src/optics/chromophore/fluor", "escence.rs"),
        UV_LAMP,
    ),
    greek("src/optics/chromophore/measured_color_tests.rs", BETA),
    greek("src/optics/chromophore/primary_data_axis_tests.rs", BETA),
    greek("src/optics/chromophore/primary_data_caltech_tests.rs", BETA),
    greek("src/optics/chromophore/primary_data_support.rs", BETA),
    greek("src/optics/chromophore/recipe.rs", BETA),
    physics("src/optics/chromophore/resolve.rs", FLUOR),
    greek("src/optics/chromophore/resolve/bands.rs", BETA),
    greek("src/optics/chromophore/resolve/treatment_tests.rs", BETA),
    greek("src/optics/chromophore/variant_consistency_tests.rs", BETA),
    physics("src/optics/dispersion.rs", FLUOR),
    physics(concat!("src/optics/fluor", "escence.rs"), FLUOR),
    physics(concat!("src/optics/fluor", "escence/tests.rs"), FLUOR),
    greek("src/optics/inclusions/tests.rs", BETA),
    greek("src/optics/materials/custom.rs", BETA),
    physics("src/optics/materials/mod.rs", FLUOR),
    greek("src/optics/materials/optics.rs", BETA),
    greek("src/optics/materials/peridot_through_benitoite.rs", BETA),
    greek(
        "src/optics/materials/tanzanite_through_cubic_zirconia.rs",
        BETA,
    ),
    greek("src/optics/materials/tests/biaxial.rs", BETA),
    greek("src/optics/materials/tests/built_in_hues.rs", BETA),
    greek("src/optics/materials/tests/dispersion.rs", BETA),
    greek("src/optics/materials/tests/gpu.rs", BETA),
    physics("src/optics/materials/tests/provenance.rs", FLUOR),
    greek("src/optics/materials/tests/titanite.rs", BETA),
    greek("src/optics/materials/titanite.rs", BETA),
    greek("src/optics/materials/variants/mod.rs", BETA),
    greek("src/optics/materials/variants/tests.rs", BETA),
    greek(
        "src/optics/materials/variants/tests_beryl_topaz_tourmaline_andalusite.rs",
        BETA,
    ),
    greek(
        "src/optics/materials/variants/tests_corundum_spinel_chrysoberyl.rs",
        BETA,
    ),
    greek(
        "src/optics/materials/variants/tests_garnet_peridot_zircon_benitoite_tanzanite.rs",
        BETA,
    ),
    greek("src/optics/materials/variants/tests_uv_edge_rows.rs", BETA),
    greek("src/optics/materials/variants/validate.rs", BETA),
    physics("src/optics/raytracer/color.rs", UV_LAMP),
    physics(
        "src/optics/raytracer/color/white_balance_cache_tests.rs",
        UV_LAMP,
    ),
    key("src/optics/raytracer/environment/mod.rs", UV_LAMP),
    key(
        "src/optics/raytracer/environment/tests/preset_tests.rs",
        UV_LAMP,
    ),
    physics("src/optics/raytracer/estimator.rs", FLUOR),
    physics("src/optics/raytracer/fma_twin_tests.rs", FLUOR),
    greek("src/optics/raytracer/refraction/wavelength_cache.rs", BETA),
    physics("src/optics/raytracer/sampling.rs", FLUOR),
    physics("src/optics/raytracer/transport/inner.rs", FLUOR),
    physics("src/optics/raytracer/transport/inner/bounce_body.rs", FLUOR),
    physics(
        "src/optics/raytracer/transport/inner/bounce_body/events_hooks.rs",
        FLUOR,
    ),
    physics(
        "src/optics/raytracer/transport/inner/bounce_body/interior.rs",
        FLUOR,
    ),
    physics(
        "src/optics/raytracer/transport/inner/bounce_body/interior/tests.rs",
        FLUOR,
    ),
    physics("src/optics/raytracer/transport/mod.rs", FLUOR),
    physics("src/optics/raytracer/transport/path_events.rs", FLUOR),
    physics("src/optics/raytracer/transport/prepared.rs", FLUOR),
    physics(
        "src/optics/raytracer/transport/zoned_prepared_tests.rs",
        FLUOR,
    ),
    physics("src/optics/raytracer/zoned.rs", FLUOR),
    greek("src/optics/zoning/tests.rs", BETA),
    physics("src/render_setup/tray_mirror.rs", UV_LAMP),
    physics("src/renderer/attribution_map.rs", FLUOR),
    greek("src/renderer/buffers/material.rs", BETA),
    physics("src/renderer/cpu_frame.rs", FLUOR),
    physics("src/renderer/frame_scene.rs", FLUOR),
    physics("src/renderer/gpu/frame/equivalence/ew_cases.rs", UV_LAMP),
    greek(
        "src/renderer/gpu/transport_check/eigenmodes_biaxial/mod.rs",
        BETA,
    ),
    greek(
        "src/renderer/gpu/transport_check/eigenmodes_biaxial/required_cases.rs",
        BETA,
    ),
    greek(
        "src/renderer/gpu/transport_check/eigenmodes_biaxial/uniaxial_absorption.rs",
        BETA,
    ),
    physics("src/renderer/gpu/whitted/mod.rs", FLUOR),
    physics("src/renderer/gpu_backend/mod.rs", FLUOR),
    physics("src/renderer/gpu_backend/tool_routing.rs", FLUOR),
    physics("src/renderer/gpu_backend/tool_routing.rs", UV_LAMP),
    physics("src/renderer/path_cache/eligibility.rs", FLUOR),
    greek("src/renderer/path_cache/record.rs", BETA),
    physics("src/renderer/path_cache/reshade.rs", FLUOR),
    physics("src/renderer/path_cache/tests_currency.rs", FLUOR),
    physics("src/renderer/path_cache/tests_eligibility.rs", FLUOR),
    physics("src/renderer/path_cache/tests_reshade.rs", FLUOR),
    physics("src/renderer/scene_admission/tests/gpu.rs", UV_LAMP),
    greek("src/renderer/shader_validation_tests/oriented_ir.rs", BETA),
    greek("src/renderer/shader_validation_tests/perf_pins.rs", BETA),
    physics("src/renderer/whitted/prep.rs", FLUOR),
    physics("tests/doc_facts/data_text.rs", FLUOR),
    greek("tests/doc_facts/material_data_comments.rs", BETA),
    physics(concat!("tests/raytracer_tests/fluor", "escence.rs"), FLUOR),
    greek("tests/raytracer_tests/illuminant_color_shift.rs", BETA),
    greek("tests/raytracer_tests/pleochroic_orientation.rs", BETA),
    greek("tests/reference_provenance/observations.rs", BETA),
    physics("tests/rules/arithmetic_rules.rs", FLUOR),
    greek("tests/shader_source_facts.rs", BETA),
    physics("tests/white_point.rs", UV_LAMP),
];
