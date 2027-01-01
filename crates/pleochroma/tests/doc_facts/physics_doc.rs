//! Rows of `docs/physics.md`: each states a number of the tracer and reads it from the text.

use glam::Vec3;
use pleochroma::{
    color::{
        ColorSpace,
        cie1931::{CIE_1931_Y_INTEGRAL_5NM, cie_1931_cmf},
        metrics::{
            CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, CHAIN_MAX_SURFACE_EVENTS, CONTRAST_GRID,
            DARK_LUMINANCE_FACTOR, DOWN_FACING_Y, FACE_GRID, FIGURE_WAVELENGTH_NM, FIRE_BLUE_NM,
            FIRE_LEAF_MIN, FIRE_RED_NM, GRID_MARGIN, RESTART_SHARE, RIG_ACCEPTANCE_DEG, ROCK_DEG,
            SCREEN_GRID, STANDARD_HEAD_DEG, WINDOW_LEAK_SHARE, WINDOW_ONSET_PCT, WORKLIST_CAPACITY,
            total_evaluations,
        },
    },
    geometry::tool::MAX_TOOL_PRIMITIVES,
    optics::{
        raytracer::{
            LightingPreset,
            environment::{
                DEFAULT_HEAD_SHADOW_COSINES, ShadowTray, TRAY_SHADOW_BAND_WIDTH_NM,
                TRAY_SHADOW_BANDS, TrayShadowQuality,
                sample_studio_environment_with_rig_shadow_tray,
            },
        },
        studio_rig::StudioRig,
    },
    renderer::env_map::rgb_to_spectral_radiance,
};

use crate::support::{Doc, assert_same, numbers, source_number};

/// The Tier 2 checks of WGSL no kernel calls are gone, so no text names them as live: the
/// frosted-bounce self-test and its WGSL translation in `camera.rs`, the Tier 2 harness in the
/// pleochroism docs of `absorption_tensor.rs` and `absorption.rs`, and the GPU checks in
/// `physics.md` ("kept only as the reference for the GPU checks"). The sentences that replace them
/// are present.
#[test]
fn no_text_names_a_tier2_check_of_wgsl_no_kernel_calls() {
    let camera = Doc::open("src/optics/raytracer/camera.rs");
    assert!(!camera.contains("run_frosted_bounce"));
    assert!(!camera.contains("has a WGSL translation"));
    camera.require("through the ground arm");
    // Biaxial materials are GPU-capable, so no text calls them the CPU-only case.
    assert!(!camera.contains("are the CPU-only case"));
    assert!(!camera.contains("not frosted facets"));
    for path in [
        "src/optics/birefringence/absorption_tensor.rs",
        "src/optics/raytracer/absorption.rs",
    ] {
        let doc = Doc::open(path);
        assert!(!doc.contains("Tier 2 GPU harness"), "{path}");
        assert!(!doc.contains("its WGSL translation"), "{path}");
        assert!(!doc.contains("The GPU harness checks"), "{path}");
        assert!(
            !doc.contains("transport_physics.wgsl's pleochroic_channel_alpha"),
            "{path}"
        );
    }
    let physics = Doc::open("docs/physics.md");
    assert!(!physics.contains("reference the GPU checks compare against"));
    assert!(!physics.contains("reference for the GPU checks"));
    physics.require("reference for the CPU unit tests");
}

/// The biaxial axes are written with the Greek letters in the README and in `physics.md`, so
/// neither text needs a wording-rule entry for the word the letter collides with.
#[test]
fn the_biaxial_axes_are_written_in_greek() {
    Doc::open("README.md").require("biaxial α+β+γ");
    let physics = Doc::open("docs/physics.md");
    physics.require("β ray");
    physics.require("of scale β (the code's fit parameter) about");
}

/// The stone shadow's base sizes, gather directions, photon counts, band
/// count and frame scale in `physics.md` are the constants of `TrayShadowQuality` and of the map
/// frame, and the Final size is stated as a base that grows with the frame, not as a fixed size.
#[test]
fn physics_doc_stone_shadow_numbers_are_the_code_constants() {
    let doc = Doc::open("docs/physics.md");
    let plain = |text: &str| numbers(&text.replace(',', ""));
    for (name, quality) in [
        ("Preview maps start at", TrayShadowQuality::Preview),
        ("Final maps start at", TrayShadowQuality::Final),
    ] {
        let stated = plain(
            doc.between(name, " The ")
                .split(';')
                .next()
                .expect("a sentence"),
        );
        let side = f64::from(quality.resolution());
        assert_eq!(
            stated,
            [
                side,
                side,
                f64::from(quality.gather_directions()),
                f64::from(quality.photons())
            ],
            "{name}"
        );
    }
    assert!(
        !doc.contains("Final maps are 512"),
        "the Final size is a base size"
    );
    assert_eq!(TRAY_SHADOW_BANDS, 20);
    assert_same(
        "TRAY_SHADOW_BAND_WIDTH_NM",
        doc.uint_after("The stone shadow uses twenty "),
        f64::from(TRAY_SHADOW_BAND_WIDTH_NM),
    );
    assert_same(
        "MAX_RESOLUTION_SCALE",
        doc.uint_after("a frame scale between 1 and "),
        source_number(
            "src/optics/raytracer/environment/tray_shadow/geometry.rs",
            "MAX_RESOLUTION_SCALE",
        ),
    );
}

/// The HDR spectral lift of `physics.md` states the round-trip bound the
/// test of the lift holds (`2e-3` per linear-sRGB channel for the saturated primaries), and no
/// line denies the round trip; absorption is said to re-emit nothing, not that nothing is
/// re-emitted anywhere.
#[test]
fn physics_doc_hdr_lift_and_absorption_statements_match_the_code() {
    let doc = Doc::open("docs/physics.md");
    doc.require("to within 2e-3 per linear-sRGB channel");
    Doc::open("tests/env_map_tests.rs").require("expected {want} within 2e-3");
    assert!(!doc.contains("no round-trip guarantee for saturated"));
    assert!(!doc.contains("Nothing is re-emitted at another wavelength"));
    doc.require("Absorption only attenuates the light at the wavelength it travels at");
}

/// The channel count and the reflect/transmit selection clamp of `physics.md` are the
/// constants of the tracer.
#[test]
fn physics_doc_channel_count_and_selection_clamp_are_the_code_constants() {
    let doc = Doc::open("docs/physics.md");
    assert_same(
        "NUM_CHANNELS",
        doc.uint_after("`NUM_CHANNELS = "),
        source_number("src/optics/raytracer/mod.rs", "NUM_CHANNELS"),
    );
    let clamp = numbers(doc.between(
        "**The reflect/transmit selection clamp** (section 2.2) — `[",
        "]`",
    ));
    let path = "src/optics/raytracer/refraction/mod.rs";
    assert_eq!(
        clamp,
        [
            source_number(path, "R_UNPOL_SELECT_MIN"),
            source_number(path, "R_UNPOL_SELECT_MAX")
        ]
    );
}

/// Every row of the capability table of `physics.md` is a constant of the
/// code: the tool limit, the Preview and Final stone shadow base sizes with their directions and
/// photons, and the frame scale; changing one constant fails its row.
#[test]
fn physics_doc_capability_table_rows_are_the_code_constants() {
    let doc = Doc::open("docs/physics.md");
    assert_same(
        "MAX_TOOL_PRIMITIVES",
        doc.uint_after("| Concave tools per stone (CPU tracer and GPU) | up to "),
        MAX_TOOL_PRIMITIVES as f64,
    );
    for (row, quality) in [
        ("| Preview stone shadow map | ", TrayShadowQuality::Preview),
        ("| Final stone shadow map | ", TrayShadowQuality::Final),
    ] {
        let stated = numbers(doc.between(row, " |"));
        assert_eq!(
            stated,
            [
                f64::from(quality.resolution()),
                f64::from(quality.gather_directions()),
                f64::from(quality.photons())
            ],
            "{row}"
        );
    }
    assert_same(
        "MAX_RESOLUTION_SCALE",
        doc.uint_after("| Stone shadow map side | the base side times a frame scale of 1 up to "),
        source_number(
            "src/optics/raytracer/environment/tray_shadow/geometry.rs",
            "MAX_RESOLUTION_SCALE",
        ),
    );
    doc.require("| Absorption | attenuates the light at the wavelength it travels at; adds nothing at another wavelength |");
}

/// The parts of `physics.md` that describe the sky axis: the heading of each part, the text that
/// ends it and the statements it holds. A statement counts only inside its own part.
const SKY_PARTS: [(&str, &str, &[&str]); 5] = [
    (
        "- **Sky axis.**",
        "- **IsoHemisphere**",
        &[
            "`sin e = dot(direction, sky axis)`",
            "The default axis is `+Y`, table up.",
            "(`EnvironmentSource::for_viewer`, `-forward`)",
            "The engines draw the description they are given.",
        ],
    ),
    (
        "- **IsoHemisphere**",
        "- **LightTent**",
        &[
            "about the sky axis",
            "At 0 degrees of elevation the radiance is 0.5; at 90 degrees, along the sky axis, it is 1",
            "It stays with the viewer",
        ],
    ),
    (
        "- **Aset**",
        "- **Light-tent variants**",
        &[
            "about the sky axis",
            "black below the horizon with As Lit",
            "At 0 degrees of elevation it is half green and half black; at 90 degrees, along the sky axis, it is blue alone.",
            "The zones stay with the viewer.",
        ],
    ),
    (
        "**Backdrop (a lit tray).**",
        "- **Stone shadow.**",
        &[
            "the tray stays behind the stone in every view",
            "White is albedo 0.90 (the default)",
            "is **As Lit**",
            "nothing below the horizon of the sky axis",
            "The figures close the back of the stone",
        ],
    ),
    (
        "### 7.1 ",
        "## 8. ",
        &[
            "about the sky axis",
            "`sin e = dot(d, axis)`",
            "about the line of sight",
            "The figures' closed back and the picture's backdrop are two things",
        ],
    ),
];

/// The text between `start` and the next `end`, or nothing when either is missing.
fn part<'a>(flat: &'a str, start: &str, end: &str) -> &'a str {
    flat.split_once(start)
        .and_then(|(_, rest)| rest.split_once(end))
        .map_or("", |(inner, _)| inner)
}

/// What the collapsed text of `physics.md` gets wrong about the sky axis.
fn sky_axis_problems(flat: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (start, end, statements) in SKY_PARTS {
        let body = part(flat, start, end);
        for statement in statements {
            if !body.contains(statement) {
                problems.push(format!("{start} lacks {statement:?}"));
            }
        }
        for stale in [concat!("girdle ", "plane"), concat!("over", "head")] {
            if body.contains(stale) {
                problems.push(format!("{start} says {stale:?}"));
            }
        }
    }
    for stale in [
        concat!("fixed ", "overhead"),
        concat!("radiance 1 above the ", "girdle plane"),
        concat!("nothing below the ", "girdle"),
    ] {
        if flat.contains(stale) {
            problems.push(format!("the text says {stale:?}"));
        }
    }
    problems
}

/// `physics.md` measures the Grading tray and the Contrast view about the sky axis. Fails
/// when a part is missing, lacks one of its statements, takes the complementary angle or
/// measures from the girdle, also when the right words stand in another part.
#[test]
fn physics_names_the_sky_axis() {
    let text = std::fs::read_to_string(crate::support::crate_root().join("docs/physics.md"))
        .expect("docs/physics.md reads");
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(sky_axis_problems(&flat), [] as [String; 0]);

    let tray = part(&flat, "- **IsoHemisphere**", "- **LightTent**");
    let moved = format!("{} {tray}", flat.replacen(tray, " an even dome. ", 1));
    let complement = flat.replacen(
        "`sin e = dot(direction, sky axis)`",
        "`cos e = dot(direction, sky axis)`",
        1,
    );
    let unnamed = flat.replacen("- **Aset**", "- **Zones**", 1);
    for (what, wrong) in [
        ("the words in another part", moved),
        ("the complementary angle", complement),
        ("a missing part", unnamed),
    ] {
        assert_ne!(wrong, flat, "{what}: the fixture changes the text");
        assert_ne!(sky_axis_problems(&wrong), [] as [String; 0], "{what}");
    }
}

/// One part of `physics.md`: the text that starts it, the text that ends it and the statements
/// it holds. A statement counts only inside its own part.
type LedgerPart = (&'static str, &'static str, Vec<String>);

/// How `physics.md` writes a constant and its value.
fn stated(name: &str, value: impl std::fmt::Display) -> String {
    format!("`{name}` = {value}")
}

/// The parts of section 7 before its first subsection, with the numbers of the code's constants.
fn ledger_parts() -> [LedgerPart; 5] {
    [
        (
            "**Cells and rays.**",
            "**The chain.**",
            vec![
                stated("FACE_GRID", FACE_GRID),
                stated("SCREEN_GRID", SCREEN_GRID),
                stated("GRID_MARGIN", GRID_MARGIN),
                stated("FIGURE_WAVELENGTH_NM", format!("{FIGURE_WAVELENGTH_NM} nm")),
            ],
        ),
        (
            "**The chain.**",
            "**What the figures ignore.**",
            vec![
                stated("RESTART_SHARE", RESTART_SHARE),
                stated("CHAIN_CUTOFF", CHAIN_CUTOFF),
                stated("CHAIN_MAX_SEGMENTS", CHAIN_MAX_SEGMENTS),
                stated("CHAIN_MAX_SURFACE_EVENTS", CHAIN_MAX_SURFACE_EVENTS),
                "meets no facet".to_owned(),
                stated("WORKLIST_CAPACITY", WORKLIST_CAPACITY),
                stated("DOWN_FACING_Y", DOWN_FACING_Y),
            ],
        ),
        (
            "**Skies and head.**",
            "**Energy.**",
            vec![
                "about the line of sight".to_owned(),
                stated("STANDARD_HEAD_DEG", format!("{STANDARD_HEAD_DEG} degrees")),
                stated(
                    "RIG_ACCEPTANCE_DEG",
                    format!("{RIG_ACCEPTANCE_DEG} degrees"),
                ),
                "`ObservationReason::MissingReference`".to_owned(),
            ],
        ),
        (
            "**Energy.**",
            "**Classes.**",
            vec![
                "Brilliance + Glare + Head shadow + Leak + Dark sky + Unresolved = 100".to_owned(),
                "Only under a dome does the unresolved share bound the error".to_owned(),
            ],
        ),
        (
            "**Classes.**",
            "### 7.1 ",
            vec![
                stated("WINDOW_LEAK_SHARE", WINDOW_LEAK_SHARE),
                stated("DARK_LUMINANCE_FACTOR", DARK_LUMINANCE_FACTOR),
            ],
        ),
    ]
}

/// The subsections of section 7 and the concave stones of section 12, as [`ledger_parts`].
fn figure_parts() -> [LedgerPart; 5] {
    [
        (
            "### 7.1 ",
            "### 7.2 ",
            vec![
                "plane perpendicular to the line of sight".to_owned(),
                stated("CONTRAST_GRID", CONTRAST_GRID),
            ],
        ),
        (
            "### 7.2 ",
            "### 7.3 ",
            vec![
                format!("{} poses", total_evaluations()),
                stated("WINDOW_ONSET_PCT", WINDOW_ONSET_PCT),
            ],
        ),
        (
            "### 7.3 ",
            "### 7.4 ",
            vec![
                stated("FIRE_LEAF_MIN", FIRE_LEAF_MIN),
                stated("FIRE_BLUE_NM", format!("{FIRE_BLUE_NM} nm")),
                stated("FIRE_RED_NM", format!("{FIRE_RED_NM} nm")),
                stated("ROCK_DEG", format!("{ROCK_DEG} degrees")),
                "with a value in all five views".to_owned(),
            ],
        ),
        (
            "### 7.4 ",
            "## 8. ",
            vec!["deterministic per platform".to_owned()],
        ),
        (
            "## 12. ",
            "## 13. ",
            vec![stated("WORKLIST_CAPACITY", WORKLIST_CAPACITY)],
        ),
    ]
}

/// What the collapsed text of `physics.md` gets wrong about the figures: a statement missing
/// from its part, a cited file of `color/metrics/` that is not under `src/`, and a name of the
/// single-path figures anywhere in the document.
fn ledger_problems(flat: &str) -> Vec<String> {
    let flat = flat.replace('\u{d7}', "x");
    let mut problems = Vec::new();
    for (start, end, statements) in ledger_parts().into_iter().chain(figure_parts()) {
        let body = part(&flat, start, end);
        for statement in statements {
            if !body.contains(&statement) {
                problems.push(format!("{start} lacks {statement:?}"));
            }
        }
    }
    let source = crate::support::crate_root().join("src");
    let cited = crate::support::backticked(&flat);
    let cited = cited
        .iter()
        .filter(|text| text.starts_with("color/metrics/"));
    for text in cited {
        let file = text.split("::").next().unwrap_or(text);
        if !source.join(file).is_file() {
            problems.push(format!("the text cites {file}, which is no source file"));
        }
    }
    let compact: String = flat.split_whitespace().collect();
    for stale in [
        "18x18",
        "FIRE_DEGREES_TO_DISPLAY_SCALE",
        "ExitLighting",
        "ray_is_visibly_returned",
        "fold_aset",
        "MODE_WEIGHT",
        "trace_wavelength",
        "ray_trace.rs",
        "fan.rs",
        "classify.rs",
        "accumulate.rs",
        "scintillation.rs",
        "birefringent.rs",
        "visibility.rs",
        "comparison_switch.rs",
        "color/metrics/lighting.rs",
    ] {
        if compact.contains(stale) {
            problems.push(format!("the text says {stale:?}"));
        }
    }
    problems
}

/// Section 7 of `physics.md` states the ledger's definitions with the numbers of the code,
/// each in its own part, cites only source files that exist and names nothing of the
/// single-path figures. Fails on a wrong reference plane, swapped angles or thresholds, a
/// missing end of the chain, an error bound claimed for every sky and a stale sampling grid
/// anywhere in the document.
#[test]
fn section_seven_describes_the_ledger_figures() {
    let text = std::fs::read_to_string(crate::support::crate_root().join("docs/physics.md"))
        .expect("docs/physics.md reads");
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(ledger_problems(&flat), [] as [String; 0]);

    let changed = |from: &str, to: &str| flat.replacen(from, to, 1);
    for (what, wrong) in [
        (
            "the wrong reference plane",
            changed(
                "plane perpendicular to the line of sight",
                "plane perpendicular to the table axis",
            ),
        ),
        (
            "the rock angle as the head angle",
            changed(
                "`STANDARD_HEAD_DEG` = 16 degrees",
                "`STANDARD_HEAD_DEG` = 3 degrees",
            ),
        ),
        (
            "the window share as the dark factor",
            changed(
                "`DARK_LUMINANCE_FACTOR` = 0.18",
                "`DARK_LUMINANCE_FACTOR` = 0.5",
            ),
        ),
        (
            "a missing end of the chain",
            changed("`CHAIN_MAX_SEGMENTS` = 128", "many"),
        ),
        (
            "a bound under every sky",
            changed("Only under a dome does the", "The"),
        ),
        (
            "a sampling grid outside section 7",
            changed("## 12. ", "## 12. an 18 \u{d7} 18 grid "),
        ),
        (
            "a file that is not there",
            changed("`color/metrics/frosted.rs`", "`color/metrics/rough.rs`"),
        ),
    ] {
        assert_ne!(wrong, flat, "{what}: the fixture changes the text");
        assert_ne!(ledger_problems(&wrong), [] as [String; 0], "{what}");
    }
}

/// The numbers `physics.md` states at 0 and 90 degrees of elevation are what the code
/// gives about an axis along `+x`, where the horizon holds `+y` and the zenith is `+x`. Fails
/// when either lighting reads another axis or the complementary angle.
#[test]
fn the_viewer_lights_have_the_horizon_and_zenith_physics_states() {
    let rig = StudioRig::new(0.0, 0.0);
    let radiance = |preset, dir: Vec3, lambda, tray| {
        sample_studio_environment_with_rig_shadow_tray(
            dir,
            lambda,
            preset,
            1.0,
            &rig,
            Vec3::ZERO,
            ShadowTray {
                shadow: DEFAULT_HEAD_SHADOW_COSINES,
                tray,
                sky_axis: Vec3::X,
            },
        )
    };
    let tray = LightingPreset::IsoHemisphere;
    let zones = LightingPreset::Aset;
    // The D65 curve is 1 at 560 nm, so the tray reads its bare radiance there. A zone band is 1
    // at its own wavelength, times the gain: green 5 at 540 nm, red 8 at 610, blue 16 at 460.
    // At elevation e about +x the direction is (sin e, cos e, 0).
    let at_30 = Vec3::new(0.5, 0.866_025_4, 0.0);
    let at_60 = Vec3::new(0.866_025_4, 0.5, 0.0);
    for (what, got, want) in [
        ("tray, 0 degrees", radiance(tray, Vec3::Y, 560.0, 0.0), 0.5),
        ("tray, 90 degrees", radiance(tray, Vec3::X, 560.0, 0.0), 1.0),
        (
            "tray, behind, As Lit",
            radiance(tray, Vec3::NEG_X, 560.0, 0.0),
            0.0,
        ),
        (
            "tray, behind, paper",
            radiance(tray, Vec3::NEG_X, 560.0, 0.3),
            0.3,
        ),
        (
            "zones, 0 degrees",
            radiance(zones, Vec3::Y, 540.0, 0.0),
            2.5,
        ),
        ("zones, 30 degrees", radiance(zones, at_30, 540.0, 0.0), 5.0),
        ("zones, 60 degrees", radiance(zones, at_60, 610.0, 0.0), 8.0),
        (
            "zones, 90 degrees",
            radiance(zones, Vec3::X, 460.0, 0.0),
            16.0,
        ),
        (
            "zones, behind, As Lit",
            radiance(zones, Vec3::NEG_X, 560.0, 0.0),
            0.0,
        ),
        (
            "zones, behind, paper",
            radiance(zones, Vec3::NEG_X, 560.0, 0.3),
            0.3,
        ),
    ] {
        assert!((got - want).abs() < 1.0e-4, "{what}: {got}, not {want}");
    }
}

/// The saturated HDR round trip the capability table states runs against
/// the code: the spectral lift of each saturated primary and secondary, integrated at 1 nm, comes
/// back within the tolerance written in the table.
#[test]
fn the_saturated_hdr_round_trip_stays_within_the_tolerance_the_table_states() {
    let doc = Doc::open("docs/physics.md");
    let stated = doc.between(
        "| HDR spectral lift, saturated colors | round trip to within ",
        " per linear-sRGB",
    );
    let tolerance: f32 = stated
        .trim()
        .parse()
        .expect("the table states a number such as 2e-3");
    for rgb in [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 1.0],
        [1.0, 1.0, 0.0],
        [1.0, 0.0, 1.0],
    ] {
        let mut xyz = Vec3::ZERO;
        for nm in 380..=780 {
            let lambda = nm as f32;
            xyz += Vec3::from(cie_1931_cmf(lambda)) * rgb_to_spectral_radiance(rgb, lambda);
        }
        let back = ColorSpace::Srgb.xyz_to_linear(xyz / CIE_1931_Y_INTEGRAL_5NM);
        for (channel, (got, want)) in back.to_array().into_iter().zip(rgb).enumerate() {
            assert!(
                (got - want).abs() < tolerance,
                "{rgb:?} channel {channel}: {got} is not within {tolerance} of {want}"
            );
        }
    }
}
