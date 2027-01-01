//! Tests of the Ray-Traced rows: a pass without helpers, the re-lit picture, a cancel and an
//! empty frame.

use super::*;
use crate::{
    bridge::render_thread::engine::{ray_finishes, ray_scene},
    harness_support::refuse_next_thread,
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{engine::EngineSpec, tonemap::live_cpu_budget},
};

/// The frame's edge.
const EDGE: u32 = 4;
const PIXELS: usize = (EDGE * EDGE) as usize;

/// Runs `check` on a prepared Ray-Traced frame of the standard brilliant in Spinel with `spp`
/// taps.
fn with_prepared<R>(
    spp: u32,
    check: impl FnOnce(&BackendFrame<'_>, &WhittedPrep<'_>, &PlanesSoA32) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.3, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let frame = BackendFrame {
        width: EDGE,
        height: EDGE,
        yaw: 0.3,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::LightTent.studio(1.0, 0.4, 0.35),
        spp,
        sample_offset: 0,
        scene_generation: None,
    };
    let finishes = ray_finishes(&frame);
    let prep = WhittedPrep::new(
        &ray_scene(&frame, &finishes),
        Fluorescence::none(),
        EngineSpec::default().ray,
    )
    .expect("the Ray-Traced engine takes a plain stone");
    let soa = build_plane_soa(&planes);
    check(&frame, &prep, &soa)
}

/// [`render_frame`] into `accum`, with guides nobody reads.
fn draw_frame(
    frame: &BackendFrame<'_>,
    prep: &WhittedPrep<'_>,
    planes: &PlanesSoA32,
    accum: &mut [Vec3],
    cancel: &AtomicBool,
) -> bool {
    let pixels = accum.len();
    let mut depth = vec![0.0; pixels];
    let mut normal = vec![Vec3::ZERO; pixels];
    let mut facet_id = vec![0; pixels];
    let mut outputs = FrameOutputs {
        accum,
        depth: &mut depth,
        normal: &mut normal,
        facet_id: &mut facet_id,
    };
    render_frame(frame, prep, planes, &mut outputs, cancel)
}

fn bits(values: &[Vec3]) -> Vec<[u32; 3]> {
    values
        .iter()
        .map(|value| value.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn a_refused_thread_changes_no_pixel_of_a_ray_traced_pass() {
    with_prepared(2, |frame, prep, planes| {
        let never = AtomicBool::new(false);
        let mut with_helpers = vec![Vec3::ZERO; PIXELS];
        assert!(draw_frame(frame, prep, planes, &mut with_helpers, &never));
        let fault =
            (live_cpu_budget::partition().0 > 1).then(|| refuse_next_thread("live-rows"));
        let mut alone = vec![Vec3::ZERO; PIXELS];
        assert!(draw_frame(frame, prep, planes, &mut alone, &never));
        assert_eq!(bits(&with_helpers), bits(&alone));
        assert!(fault.is_none_or(|fault| fault.reached()));
    });
}

#[test]
fn a_stone_of_another_size_is_no_relit_picture() {
    assert!(RelitPicture::new(&[None; 3], &mut [Vec3::ZERO; 4]).is_none());
    assert!(RelitPicture::new(&[None; 5], &mut [Vec3::ZERO; 4]).is_none());
    assert!(RelitPicture::new(&[None; 4], &mut [Vec3::ZERO; 4]).is_some());
}

#[test]
fn a_relit_picture_takes_covered_pixels_from_the_stone_and_traces_the_rest() {
    with_prepared(2, |frame, prep, planes| {
        let never = AtomicBool::new(false);
        let stone: Vec<Option<Vec3>> = (0..PIXELS)
            .map(|i| i.is_multiple_of(2).then_some(Vec3::splat(3.0)))
            .collect();
        let mut relit = vec![Vec3::splat(-9.0); PIXELS];
        let picture = RelitPicture::new(&stone, &mut relit).expect("equal lengths");
        assert!(draw_relit(frame, prep, planes, picture, &never));
        let mut traced = vec![Vec3::ZERO; PIXELS];
        assert!(draw_frame(frame, prep, planes, &mut traced, &never));
        for (i, (got, want)) in relit.iter().zip(&traced).enumerate() {
            if i.is_multiple_of(2) {
                assert_eq!(*got, Vec3::splat(6.0), "covered pixel {i}");
            } else {
                assert_eq!(
                    got.to_array().map(f32::to_bits),
                    want.to_array().map(f32::to_bits),
                    "traced pixel {i}"
                );
            }
        }
    });
}

#[test]
fn a_raised_cancel_draws_nothing_of_either_picture() {
    with_prepared(2, |frame, prep, planes| {
        let raised = AtomicBool::new(true);
        let mut accum = vec![Vec3::ONE; PIXELS];
        assert!(!draw_frame(frame, prep, planes, &mut accum, &raised));
        assert_eq!(accum, vec![Vec3::ONE; PIXELS]);
        let stone = vec![None; PIXELS];
        let picture = RelitPicture::new(&stone, &mut accum).expect("equal lengths");
        assert!(!draw_relit(frame, prep, planes, picture, &raised));
        assert_eq!(accum, vec![Vec3::ONE; PIXELS]);
    });
}

#[test]
fn a_frame_without_pixels_is_drawn_at_once() {
    with_prepared(1, |frame, prep, planes| {
        let never = AtomicBool::new(false);
        let empty = BackendFrame {
            width: 0,
            height: 0,
            ..*frame
        };
        assert!(draw_frame(&empty, prep, planes, &mut [], &never));
        let picture = RelitPicture::new(&[], &mut []).expect("equal lengths");
        assert!(draw_relit(&empty, prep, planes, picture, &never));
    });
}

#[test]
fn a_ray_traced_frame_adds_its_taps_and_writes_no_guides() {
    with_prepared(2, |frame, prep, planes| {
        let never = AtomicBool::new(false);
        let mut accum = vec![Vec3::ZERO; PIXELS];
        let mut depth = vec![-1.0; PIXELS];
        let mut normal = vec![Vec3::ONE; PIXELS];
        let mut facet_id = vec![-7; PIXELS];
        let mut draw = |accum: &mut [Vec3]| {
            let mut outputs = FrameOutputs {
                accum,
                depth: &mut depth,
                normal: &mut normal,
                facet_id: &mut facet_id,
            };
            render_frame(frame, prep, planes, &mut outputs, &never)
        };
        assert!(draw(&mut accum));
        let once = accum.clone();
        accum.fill(Vec3::ONE);
        assert!(draw(&mut accum));
        for (got, sum) in accum.iter().zip(&once) {
            assert_eq!(*got, Vec3::ONE + *sum);
        }
        assert_eq!(depth, vec![-1.0; PIXELS]);
        assert_eq!(normal, vec![Vec3::ONE; PIXELS]);
        assert_eq!(facet_id, vec![-7; PIXELS]);
    });
}
