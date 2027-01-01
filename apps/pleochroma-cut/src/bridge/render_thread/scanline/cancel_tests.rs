//! A camera change while a CPU frame traces stops it within one sample, the
//! cut-off frame is not accepted, and the frame of the new camera is that of a fresh run.

use super::*;
use crate::bridge::render_thread::{
    RenderContext, context::snapshot_frame_inputs, test_materials::broken,
};
use pleochroma::optics::{
    materials::MaterialProblem, raytracer::transport::PreparedMaterialError,
};
use crate::harness_support::refuse_next_thread;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, LightingPreset,
            surface::{FacetSurface, SurfaceScene},
        },
    },
    renderer::tonemap::live_cpu_budget,
};
use std::sync::{Arc, Mutex, atomic::AtomicUsize};

/// The frame's edge and its samples per pixel.
const EDGE: u32 = 16;
const SPP: u32 = 4;
/// A depth no traced pixel holds: the marker of a pixel nothing was written to.
const UNTRACED: f32 = -1.0;

/// The buffers of one frame.
struct Buffers {
    accum: Vec<Vec3>,
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet: Vec<i32>,
}

impl Buffers {
    fn new() -> Self {
        let pixels = (EDGE * EDGE) as usize;
        Self {
            accum: vec![Vec3::ZERO; pixels],
            depth: vec![UNTRACED; pixels],
            normal: vec![Vec3::ZERO; pixels],
            facet: vec![-1; pixels],
        }
    }

    /// The sum and the guide buffers, as the tracer takes them.
    const fn with_guides(&mut self) -> (&mut [Vec3], Option<GuideBuffers<'_>>) {
        let guides = GuideBuffers {
            depth: self.depth.as_mut_slice(),
            normal: self.normal.as_mut_slice(),
            facet_id: self.facet.as_mut_slice(),
        };
        (self.accum.as_mut_slice(), Some(guides))
    }

    fn traced_pixels(&self) -> usize {
        self.depth
            .iter()
            .filter(|depth| **depth != UNTRACED)
            .count()
    }
}

/// Runs `check` on a frame of the standard brilliant in Spinel seen from `yaw`.
fn with_frame<R>(yaw: f32, check: impl FnOnce(&BackendFrame<'_>) -> R) -> R {
    let material = GemMaterial::by_name("Spinel").expect("built-in material");
    with_material_frame(yaw, &material, check)
}

/// Runs `check` on a frame of the standard brilliant in `material` seen from `yaw`.
fn with_material_frame<R>(
    yaw: f32,
    material: &GemMaterial,
    check: impl FnOnce(&BackendFrame<'_>) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(yaw, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    check(&BackendFrame {
        width: EDGE,
        height: EDGE,
        yaw,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: SPP,
        sample_offset: 0,
        scene_generation: None,
    })
}

/// Fails if the scanline tracer asks for the cancel flag less often than before every sample, or
/// hands out a frame a camera change cut off.
#[test]
fn a_camera_change_stops_the_frame_within_one_sample() {
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let old = snapshot_frame_inputs(&ctx);
    // Questions: one at the start, one before row 0 and one before each of its 64 samples, one
    // before row 1 and then four per pixel. The camera moves at the question before the third
    // sample of the fourth pixel of row 1.
    let change_at = 1 + 1 + 64 + 1 + 3 * 4 + 3;
    let asked = AtomicUsize::new(0);
    let mut cut = Buffers::new();
    let ended = with_frame(old.yaw, |frame| {
        render_frame_scanlines_until(
            frame,
            cut.with_guides(),
            (1, &|| {
                if asked.fetch_add(1, Ordering::Relaxed) + 1 == change_at {
                    RenderContext::lock(&ctx).yaw += 0.2;
                }
                old.cancel.load(Ordering::Relaxed)
            }),
        )
    });
    assert_eq!(ended, PassEnd::Cancelled, "a cut-off frame earns no progress");
    assert_eq!(cut.traced_pixels(), 16 + 3, "no pixel after the change");
    assert_eq!(
        asked.load(Ordering::Relaxed),
        change_at + 1,
        "only the closing question follows"
    );

    // The replacement: the new camera's token is not raised, and its frame is a fresh run's.
    let new = snapshot_frame_inputs(&ctx);
    assert!(!new.cancel.load(Ordering::Relaxed));
    assert!((new.yaw - old.yaw - 0.2).abs() < 1.0e-6);
    let trace = |cancel: &AtomicBool| {
        let mut buffers = Buffers::new();
        let report = with_frame(new.yaw, |frame| {
            render_frame_scanlines_cancellable(frame, buffers.with_guides(), cancel)
        });
        assert!(matches!(report, PassEnd::Done(_)));
        buffers
    };
    let replacement = trace(&new.cancel);
    let fresh = trace(&AtomicBool::new(false));
    assert_eq!(replacement.traced_pixels(), (EDGE * EDGE) as usize);
    assert_eq!(replacement.accum, fresh.accum);
}

/// The three ends of the CPU tracer: a refused material is declined, a raised cancel wins
/// over it, and a finished or empty frame is done.
#[test]
fn a_refused_material_is_declined_and_a_raised_cancel_is_not() {
    let spinel = GemMaterial::by_name("Spinel").expect("built-in material");
    let trace = |material: &GemMaterial, cancelled: bool, buffers: &mut Buffers| {
        with_material_frame(0.0, material, |frame| {
            render_frame_scanlines_cancellable(
                frame,
                buffers.with_guides(),
                &AtomicBool::new(cancelled),
            )
        })
    };
    let mut untouched = Buffers::new();
    assert_eq!(
        trace(&broken(), false, &mut untouched),
        PassEnd::Declined(PassDecline::Material(PreparedMaterialError::Material(
            MaterialProblem::Birefringence
        )))
    );
    assert_eq!(untouched.traced_pixels(), 0);
    assert_eq!(
        trace(&spinel, true, &mut Buffers::new()),
        PassEnd::Cancelled
    );
    assert_eq!(
        trace(&broken(), true, &mut Buffers::new()),
        PassEnd::Cancelled
    );
    let finished = trace(&spinel, false, &mut Buffers::new());
    assert!(matches!(finished, PassEnd::Done(report) if report.is_clean()));
    let empty = with_material_frame(0.0, &spinel, |frame| {
        render_frame_scanlines_cancellable(
            &BackendFrame { width: 0, ..*frame },
            Buffers::new().with_guides(),
            &AtomicBool::new(false),
        )
    });
    assert_eq!(empty, PassEnd::Done(FrameSolveReport::default()));
}

/// The guides are only written down, never read by the tracer: the radiance is the same with
/// and without them, on one thread and on three.
#[test]
fn a_pass_without_guide_buffers_has_the_same_radiance() {
    let mut sums = Vec::new();
    for threads in [1, 3] {
        for with in [true, false] {
            let mut buffers = Buffers::new();
            let ended = with_frame(0.0, |frame| {
                let (accum, guides) = buffers.with_guides();
                render_frame_scanlines_with_threads_cancellable(
                    frame,
                    (accum, guides.filter(|_| with)),
                    threads,
                    &AtomicBool::new(false),
                )
            });
            assert!(matches!(ended, PassEnd::Done(_)), "{threads} {with}");
            if with {
                assert_eq!(buffers.traced_pixels(), 256);
            }
            sums.push(
                buffers
                    .accum
                    .iter()
                    .map(|sum| sum.to_array().map(f32::to_bits))
                    .collect::<Vec<_>>(),
            );
        }
    }
    assert!(sums.windows(2).all(|pair| pair[0] == pair[1]));
}

/// Traces `frame` into `buffers` with a flag nobody raises and expects a finished frame.
fn trace_done(frame: &BackendFrame<'_>, buffers: &mut Buffers) {
    let ended = render_frame_scanlines_cancellable(
        frame,
        buffers.with_guides(),
        &AtomicBool::new(false),
    );
    assert!(matches!(ended, PassEnd::Done(_)));
}

/// Every channel of every pixel within a relative 1e-5.
fn assert_same_sums(a: &[Vec3], b: &[Vec3]) {
    for (pixel, (a, b)) in a.iter().zip(b).enumerate() {
        for (a, b) in a.to_array().into_iter().zip(b.to_array()) {
            let scale = a.abs().max(b.abs()).max(1e-6);
            assert!((a - b).abs() / scale <= 1e-5, "pixel {pixel}: {a} and {b}");
        }
    }
}

fn bits(values: &[Vec3]) -> Vec<[u32; 3]> {
    values
        .iter()
        .map(|value| value.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn two_shares_of_a_frame_are_the_frame() {
    with_frame(0.4, |frame| {
        let whole = BackendFrame {
            sample_offset: 3,
            spp: 5,
            ..*frame
        };
        let (first, second) = (whole.share(0, 2), whole.share(2, 3));
        assert_eq!((first.sample_offset, first.spp), (3, 2));
        assert_eq!((second.sample_offset, second.spp), (5, 3));
        let mut at_once = Buffers::new();
        trace_done(&whole, &mut at_once);
        let mut in_shares = Buffers::new();
        trace_done(&first, &mut in_shares);
        trace_done(&second, &mut in_shares);
        assert_same_sums(&at_once.accum, &in_shares.accum);
        assert_eq!(at_once.depth, in_shares.depth);
    });
}

#[test]
fn a_frame_that_starts_late_traces_its_own_samples() {
    with_frame(0.4, |frame| {
        let part = |sample_offset, spp| BackendFrame {
            spp,
            sample_offset,
            ..*frame
        };
        let mut two_calls = Buffers::new();
        trace_done(&part(0, 7), &mut two_calls);
        trace_done(&part(7, 1), &mut two_calls);
        let mut one_call = Buffers::new();
        trace_done(&part(0, 8), &mut one_call);
        assert_same_sums(&two_calls.accum, &one_call.accum);
        let mut eighth = Buffers::new();
        trace_done(&part(7, 1), &mut eighth);
        let mut first = Buffers::new();
        trace_done(&part(0, 1), &mut first);
        assert_ne!(eighth.accum, first.accum);
    });
}

#[test]
fn a_cut_off_frame_tells_no_lost_light() {
    let mut failures = FieldSolveFailures::NONE;
    failures.record(3);
    let mut lost = FrameSolveReport::default();
    lost.record(0, failures);
    let mut told = 0;
    let mut seen = None;
    assert_eq!(frame_end(lost.clone(), true, |_| told += 1), PassEnd::Cancelled);
    assert_eq!(told, 0);
    let ended = frame_end(lost.clone(), false, |report| {
        told += 1;
        seen = Some(report.clone());
    });
    assert_eq!(ended, PassEnd::Done(lost.clone()));
    assert_eq!(told, 1);
    assert_eq!(seen, Some(lost));
}

#[test]
fn a_refused_thread_changes_no_pixel_of_a_path_traced_pass() {
    with_frame(0.4, |frame| {
        let trace = |buffers: &mut Buffers| {
            let ended = render_frame_scanlines_with_threads_cancellable(
                frame,
                buffers.with_guides(),
                3,
                &AtomicBool::new(false),
            );
            assert!(matches!(ended, PassEnd::Done(_)));
        };
        let mut with_helpers = Buffers::new();
        trace(&mut with_helpers);
        // A machine with one tracing thread starts no helper.
        let fault =
            (live_cpu_budget::partition().0 > 1).then(|| refuse_next_thread("live-rows"));
        let mut alone = Buffers::new();
        trace(&mut alone);
        assert_eq!(bits(&with_helpers.accum), bits(&alone.accum));
        assert_eq!(bits(&with_helpers.normal), bits(&alone.normal));
        let depths = |buffers: &Buffers| -> Vec<u32> {
            buffers.depth.iter().map(|depth| depth.to_bits()).collect()
        };
        assert_eq!(depths(&with_helpers), depths(&alone));
        assert_eq!(with_helpers.facet, alone.facet);
        assert!(fault.is_none_or(|fault| fault.reached()));
    });
}

#[test]
fn a_ground_facet_is_traced_as_frosted_without_a_frosted_girdle() {
    with_frame(0.4, |frame| {
        let facets = frame.planes.len();
        let words = vec![FacetSurface::ground(0.45, 1.0); facets];
        let ground = SurfaceScene {
            facet_surfaces: &words,
            ..SurfaceScene::IDEAL
        };
        let listed = vec![FacetFinish::Frosted; facets];
        assert_eq!(
            merged_facet_finishes(&[], &words).as_ref(),
            listed.as_slice()
        );
        let mut unlisted = Buffers::new();
        trace_done(
            &BackendFrame {
                surface: ground,
                facet_finishes: &[],
                ..*frame
            },
            &mut unlisted,
        );
        let mut with_list = Buffers::new();
        trace_done(
            &BackendFrame {
                surface: ground,
                facet_finishes: &listed,
                ..*frame
            },
            &mut with_list,
        );
        let mut polished = Buffers::new();
        trace_done(frame, &mut polished);
        assert_eq!(bits(&unlisted.accum), bits(&with_list.accum));
        let differing = unlisted
            .accum
            .iter()
            .zip(&polished.accum)
            .filter(|(a, b)| a != b)
            .count();
        assert!(differing >= 10, "only {differing} pixels differ");
    });
}
