//! One small lit scene per optical class through both GPU pipelines, in the default test set.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{EventWavefrontRenderer, compare::compare_frames};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        frame_scene::FrameScene,
        gpu::{
            frame::{FrameExecution, GpuFrameRenderer, classify_material, material_class},
            hybrid::try_cpu_accumulate,
            test_support::{self, context_or_skip},
        },
    },
};

/// Side of the square test frame.
const SIDE: usize = 16;
const PIXELS: usize = SIDE * SIDE;
const SPP: u32 = 2;

/// The mean luminance of the central quarter of the frame, where the stone's table lies.
fn centre_luminance(frame: &[Vec3]) -> f32 {
    let inner = SIDE / 4..SIDE * 3 / 4;
    let count = inner.len() * inner.len();
    let total: f32 = inner
        .clone()
        .flat_map(|y| inner.clone().map(move |x| frame[y * SIDE + x].y))
        .sum();
    total / count as f32
}

/// Whether both frames are a picture of the lit stone: every pixel present and finite, and the
/// centre of each at least `floor` bright. Checked before the two are compared, so two frames
/// that agree by holding nothing are refused.
fn both_lit(a: &[Vec3], b: &[Vec3], floor: f32) -> Result<(), String> {
    for (arm, frame) in [("first", a), ("second", b)] {
        if frame.len() != PIXELS {
            return Err(format!("the {arm} frame holds {} pixels", frame.len()));
        }
        if !frame.iter().all(|p| p.is_finite()) {
            return Err(format!("the {arm} frame holds a non-finite pixel"));
        }
        let light = centre_luminance(frame);
        if light < floor {
            return Err(format!(
                "the {arm} frame's centre holds {light}, less than {floor}"
            ));
        }
    }
    Ok(())
}

/// The signal requirement refuses two frames no pass wrote, two equal NaN frames, a
/// single dark arm (an omitted dispatch leaves its buffer as it was) and a short frame.
#[test]
fn the_signal_requirement_refuses_frames_without_a_picture() {
    let lit = vec![Vec3::splat(0.5); PIXELS];
    let untouched = vec![Vec3::ZERO; PIXELS];
    let poisoned = vec![Vec3::splat(f32::NAN); PIXELS];
    assert_eq!(both_lit(&lit, &lit, 0.25), Ok(()));
    assert!(both_lit(&untouched, &untouched, 0.25).is_err());
    assert!(both_lit(&poisoned, &poisoned, 0.25).is_err());
    assert!(both_lit(&lit, &untouched, 0.25).is_err());
    assert!(both_lit(&untouched, &lit, 0.25).is_err());
    assert!(both_lit(&lit[1..], &lit[1..], 0.25).is_err());
}

/// One small scene through both pipelines under the twin rule, in the default test set: the
/// per-class comparison is ignored for its run time, and without these tests a default run
/// would hold no check that the event wavefront agrees with the megakernel. The
/// skip, when no adapter exists, prints the test's name and fails under `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn ew_matches_megakernel_on_a_small_isotropic_scene() {
    ew_matches_megakernel_on_a_small_scene(
        "ew_matches_megakernel_on_a_small_isotropic_scene",
        "Spinel",
        material_class::ISOTROPIC,
    );
}

/// The same small scene for a uniaxial stone (material class 2), in the default test set.
#[test]
fn ew_matches_megakernel_on_a_small_uniaxial_scene() {
    ew_matches_megakernel_on_a_small_scene(
        "ew_matches_megakernel_on_a_small_uniaxial_scene",
        "Zircon",
        material_class::UNIAXIAL,
    );
}

/// The same small scene for a biaxial stone (material class 3), in the default test set.
#[test]
fn ew_matches_megakernel_on_a_small_biaxial_scene() {
    ew_matches_megakernel_on_a_small_scene(
        "ew_matches_megakernel_on_a_small_biaxial_scene",
        "Tanzanite",
        material_class::BIAXIAL,
    );
}

/// Renders a 16x16 frame of the named material through both pipelines and asserts that both ran
/// the optical class `kind`, both hold at least half the light the CPU tracer finds in the
/// frame's centre, and the two agree under the twin rule.
fn ew_matches_megakernel_on_a_small_scene(test_name: &str, material_name: &str, kind: u32) {
    let Some(mut renderer) = context_or_skip(test_name).map(EventWavefrontRenderer::new) else {
        return;
    };
    let Some(mut megakernel) = test_support::or_skip(test_name, GpuFrameRenderer::new()) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name(material_name)
        .unwrap_or_else(|| panic!("{material_name} is a built-in material"));
    assert_eq!(
        classify_material(&material) & material_class::KIND_MASK,
        kind,
        "{material_name} is not the class this test stands for"
    );
    let scene = FrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    let mut reference = vec![Vec3::ZERO; PIXELS];
    try_cpu_accumulate(&scene, 0, SPP, &mut reference).expect("the CPU tracer admits the frame");
    let cpu_light = centre_luminance(&reference);
    assert!(cpu_light > 0.0, "the scene's centre is dark: {cpu_light}");

    let mut mega_out = vec![Vec3::ZERO; PIXELS];
    let mut observed = FrameExecution::default();
    megakernel
        .accumulate_observed(&scene, &[], 0, SPP, &mut mega_out, &mut observed)
        .expect("megakernel accumulation");
    assert!(
        !observed.chunks().is_empty()
            && observed
                .chunks()
                .iter()
                .all(|chunk| chunk.pipeline_class & material_class::KIND_MASK == kind),
        "the megakernel ran {:?}",
        observed.chunks()
    );
    let mut ew_out = vec![Vec3::ZERO; PIXELS];
    pollster::block_on(renderer.accumulate(&scene, 0, SPP, &mut ew_out))
        .expect("event wavefront accumulation");
    assert!(
        renderer
            .compiled_pipelines()
            .any(|(_, class)| class & material_class::KIND_MASK == kind),
        "the event wavefront built no kernel of class {kind}"
    );

    assert_eq!(both_lit(&mega_out, &ew_out, cpu_light * 0.5), Ok(()));
    let diff = compare_frames(&mega_out, &ew_out, SPP);
    assert!(
        diff.twin_passed(PIXELS),
        "the event wavefront differs from the megakernel: {diff:?}"
    );
}
