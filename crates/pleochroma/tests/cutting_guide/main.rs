//! Runs the cutting guide against an original, analytically defined ASC fixture.

mod build_identity;
mod measure_cut;
mod render_sample;
mod workflow;

use std::{
    io,
    path::{Path, PathBuf},
};

use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_formats::asc::{AscSchedule, parse_asc};

const REFERENCES: [(usize, f64); 3] = [(0, 1.25), (1, 0.5), (2, 0.75)];
const FIXTURE_TEXT: &str = include_str!("beveled_box.asc");

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cutting_guide/beveled_box.asc")
}

fn without_masts(mut schedule: AscSchedule) -> AscSchedule {
    for tier in &mut schedule.tiers {
        tier.mast = 0.0;
    }
    schedule
}

#[test]
fn cutting_guide_compiles_the_published_source() {
    let readme = include_str!("../../README.md").replace("\r\n", "\n");
    let examples = [
        ("### Rendering a sample", include_str!("render_sample.rs")),
        (
            "### Optical metrics (brilliance / fire / scintillation)",
            include_str!("measure_cut.rs"),
        ),
        (
            "### From `.asc` cutting instructions",
            include_str!("workflow.rs"),
        ),
        (
            "## `BUILD_ID` and `SOURCE_HASH`",
            include_str!("build_identity.rs"),
        ),
    ];
    for (heading, compiled) in examples {
        let (_, section) = readme.split_once(heading).expect("guide heading");
        let (_, fenced) = section.split_once("```rust\n").expect("Rust code fence");
        let (published, _) = fenced.split_once("```\n").expect("closing code fence");
        assert_eq!(published, compiled.replace("\r\n", "\n"), "{heading}");
    }
}

#[test]
fn public_api_tour_renders_and_measures_the_imported_fixture() {
    let (_, planes) = workflow::import(&fixture_path()).expect("read the authored fixture");
    let material = GemMaterial::diamond();
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let (xyz, rgba) = render_sample::render_sample(&planes, &material, environment);
    assert!(xyz.is_finite(), "sample XYZ: {xyz:?}");
    assert_eq!(rgba[3], 255);

    let metrics = measure_cut::measure_cut(&planes, &material, environment);
    assert!(metrics.measured);
    assert!(metrics.fire_and_scintillation_measured);
    assert!(
        [
            metrics.brilliance_pct,
            metrics.fire_index,
            metrics.scintillation_pct,
            metrics.windowing_pct,
            metrics.extinction_pct,
        ]
        .into_iter()
        .all(f32::is_finite)
    );
}

#[test]
fn public_api_tour_reads_the_build_identity() {
    let identity: [&str; 2] = build_identity::build_identity().into();
    for id in identity {
        assert_eq!(id.len(), 16);
        assert!(
            id.bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
    }
}

#[test]
fn cutting_guide_imports_recorded_masts_and_preserves_a_missing_file_error() {
    let path = fixture_path();
    let (schedule, planes) = workflow::import(&path).expect("read the authored fixture");
    assert_eq!(schedule.tiers.len(), 4);
    let expected_offsets = [-1.25, -1.25, -1.25, -1.25, -0.5, -0.75, -0.896_446_63];
    assert_eq!(planes.len(), expected_offsets.len());
    for (plane, offset) in planes.iter().zip(expected_offsets) {
        assert!((plane.d - offset).abs() < 1e-6);
    }

    let missing = path.with_file_name("absent-cutting-guide.asc");
    let result = workflow::import(&missing);
    let Err(error) = result else {
        panic!("missing ASC file unexpectedly opened");
    };
    assert_eq!(
        error
            .downcast_ref::<io::Error>()
            .expect("file error")
            .kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn cutting_guide_recovers_the_known_bevel_with_explicit_block_references() {
    let (original, imported) =
        workflow::import(&fixture_path()).expect("read the authored fixture");
    let schedule = without_masts(original.clone());
    let rebuilt = workflow::reconstruct(&schedule, &REFERENCES).expect("reconstruct with anchors");

    // At the bottom corner (1.25, -0.5, 1.25), the bevel normal is
    // (0.5, 1/sqrt(2), 0.5). The other three masts were supplied explicitly.
    let bevel = std::f64::consts::FRAC_1_SQRT_2.mul_add(-0.5, 1.25);
    for (tier, expected) in rebuilt.tiers.iter().zip([1.25, 0.5, 0.75, bevel]) {
        assert!((tier.mast - expected).abs() < 1e-12);
    }
    assert_eq!(rebuilt.tiers.len(), original.tiers.len());
    assert!(
        rebuilt
            .headers
            .iter()
            .any(|line| line.contains("measured coverage 4/4 tiers"))
    );

    let reconstructed = StandardGemCuts::try_from_asc_schedule(&rebuilt).expect("rebuild planes");
    assert_eq!(reconstructed.len(), imported.len());
    for (recorded, solved) in imported.iter().zip(reconstructed) {
        assert_eq!(
            recorded.normal.map(f32::to_bits),
            solved.normal.map(f32::to_bits)
        );
        assert!((recorded.d - solved.d).abs() < 1e-6);
    }
}

#[test]
fn cutting_guide_rejects_an_unanchored_block() {
    let (schedule, _) = workflow::import(&fixture_path()).expect("read the authored fixture");
    let schedule = without_masts(schedule);
    for (omitted, block) in ["Girdle", "Pavilion", "Crown"].into_iter().enumerate() {
        let mut references = REFERENCES.to_vec();
        references.remove(omitted);
        let Err(error) = workflow::reconstruct(&schedule, &references) else {
            panic!("reconstruction accepted an unanchored {block} block");
        };
        let error = error
            .downcast_ref::<io::Error>()
            .expect("anchor validation error");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            format!("missing scale reference for {block}")
        );
    }
}

#[test]
fn cutting_guide_rejects_a_partially_resolved_named_meet() {
    let text = FIXTURE_TEXT.replace("G Meet G1, P1", "G Meet G1, P1, MysteryFacet");
    let schedule = without_masts(parse_asc(&text).expect("valid ASC with an unresolved meet name"));
    let Err(error) = workflow::reconstruct(&schedule, &REFERENCES) else {
        panic!("reconstruction accepted an unresolved named meet");
    };
    let error = error
        .downcast_ref::<io::Error>()
        .expect("named meet validation error");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "tier 4 has an unresolved named meet");
}

#[test]
fn cutting_guide_rejects_invalid_explicit_references() {
    let (schedule, _) = workflow::import(&fixture_path()).expect("read the authored fixture");
    let invalid_mast = "reference mast must be finite and positive";
    let cases = [
        ([(0, 0.0), REFERENCES[1], REFERENCES[2]], invalid_mast),
        (
            [(0, f64::INFINITY), REFERENCES[1], REFERENCES[2]],
            invalid_mast,
        ),
        ([(0, -1.0), REFERENCES[1], REFERENCES[2]], invalid_mast),
        (
            [REFERENCES[0], REFERENCES[1], REFERENCES[0]],
            "duplicate reference tier",
        ),
        (
            [(4, 1.25), REFERENCES[1], REFERENCES[2]],
            "unknown reference tier",
        ),
    ];
    for (references, message) in cases {
        let Err(error) = workflow::reconstruct(&schedule, &references) else {
            panic!("reconstruction accepted invalid references");
        };
        let error = error
            .downcast_ref::<io::Error>()
            .expect("reference validation error");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), message);
    }
}
