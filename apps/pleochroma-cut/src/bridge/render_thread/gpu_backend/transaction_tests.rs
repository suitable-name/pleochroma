//! A GPU pass is a transaction over its zeroed pass buffer: a panic after the GPU radiance
//! was written discards the partial pass.

use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};

const PIXELS: usize = 48 * 36;

/// Calls `run` with the frame of the fixed brilliant that traces `spp` samples from
/// `sample_offset`.
fn with_frame<R>(
    (spp, sample_offset): (u32, u32),
    run: impl FnOnce(&BackendFrame<'_>) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("a built-in material");
    let camera = Camera::new(0.4, 0.3, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let frame = BackendFrame {
        width: 48,
        height: 36,
        yaw: 0.4,
        pitch: 0.3,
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
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp,
        sample_offset,
        scene_generation: None,
    };
    run(&frame)
}

/// The buffers one pass writes, zeroed as a pass gets them.
#[derive(Debug, PartialEq)]
struct Buffers {
    accum: Vec<Vec3>,
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet: Vec<i32>,
}

impl Buffers {
    fn new() -> Self {
        Self {
            accum: vec![Vec3::ZERO; PIXELS],
            depth: vec![0.0; PIXELS],
            normal: vec![Vec3::ZERO; PIXELS],
            facet: vec![0; PIXELS],
        }
    }

    fn outputs(&mut self) -> FrameOutputs<'_> {
        FrameOutputs {
            accum: &mut self.accum,
            depth: &mut self.depth,
            normal: &mut self.normal,
            facet_id: &mut self.facet,
        }
    }
}

/// The contract that makes a snapshot of the buffer needless is checked.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a pass starts from a zeroed buffer")]
fn a_pass_into_a_used_buffer_is_refused_in_a_debug_build() {
    let mut viewport = ViewportGpu::without_card();
    let mut buffers = Buffers::new();
    buffers.accum[5] = Vec3::ONE;
    with_frame((1, 0), |frame| {
        viewport.try_accumulate_cancellable(
            frame,
            &mut buffers.outputs(),
            &AtomicBool::new(false),
        )
    });
}

/// The guides of one overlapped turn on a disabled backend, followed by the copy; with
/// `refuse` the guide thread is not started.
fn guides(refuse: bool) -> Buffers {
    let mut viewport = ViewportGpu::without_card();
    let mut buffers = Buffers::new();
    // No facet yet, so an index in the result was written by the guide work.
    buffers.facet.fill(-1);
    with_frame((2, 0), |frame| {
        let key = viewport.pass_guide_key(frame);
        let fault = refuse.then(|| refuse_next_thread("live-guides"));
        let cancel = AtomicBool::new(false);
        let mut lost = FrameSolveReport::default();
        let mut out = buffers.outputs();
        let turn = viewport.gpu_turn(
            &frame.gpu_scene(None),
            frame,
            &mut out,
            (true, &key),
            &cancel,
            &mut lost,
        );
        assert!(matches!(turn, Some((end, None)) if end.is_declined()));
        assert!(viewport.copy_guides(frame, &key, &mut out, &cancel));
        assert!(!viewport.card.retired);
        assert!(fault.is_none_or(|fault| fault.reached()));
    });
    buffers
}

/// A refused guide thread leaves the pass going, and the copy after it computes the guides.
#[test]
fn a_refused_guide_thread_still_gives_the_guides() {
    let beside = guides(false);
    let after = guides(true);
    assert_eq!(beside, after);
    assert!(after.facet.iter().any(|&facet| facet >= 0));
}

/// One rule for a discarded pass: the buffer is zero again, so the CPU retry contributes each
/// sample once.
#[test]
fn a_panic_after_the_radiance_write_zeroes_the_pass_buffer() {
    let mut accum = vec![Vec3::ZERO; 6];
    let (mut depth, mut normal, mut facet) = (vec![0.0f32; 6], vec![Vec3::ZERO; 6], vec![0i32; 6]);
    let mut out = FrameOutputs {
        accum: &mut accum,
        depth: &mut depth,
        normal: &mut normal,
        facet_id: &mut facet,
    };
    let ran = guarded_pass(&mut out, |out| {
        for pixel in out.accum.iter_mut() {
            *pixel += Vec3::ONE;
        }
        std::panic::resume_unwind(Box::new("guide join panicked"));
    });
    let _: Option<()> = ran;
    assert!(ran.is_none(), "a panic is reported, not propagated");
    assert_eq!(accum, vec![Vec3::ZERO; 6], "the partial radiance is discarded");
}

/// Failures injected through the production seam, driven through
/// `try_accumulate_cancellable` on a real device, and compared with a reference pass that
/// never failed.
#[cfg(feature = "gpu")]
mod end_to_end {
    use super::*;
    use crate::bridge::render_thread::{
        pass_end::PassEnd, scanline::render_frame_scanlines_cancellable,
    };

    /// The viewport of a test, or `None` (with a note) when there is no adapter; with
    /// `PLEOCHROMA_REQUIRE_GPU=1` a missing adapter fails the test.
    fn viewport() -> Option<ViewportGpu> {
        let viewport = ViewportGpu::acquire(std::sync::Arc::default());
        viewport.adapter_or_skip().then_some(viewport)
    }

    /// One 2-sample pass of a fixed brilliant over `accum`; returns the outcome.
    fn pass(viewport: &mut ViewportGpu, accum: &mut [Vec3]) -> GpuAccumulate {
        pass_into(viewport, accum, &mut vec![0.0f32; PIXELS])
    }

    /// Waits until the GPU is ready for `frame`.
    fn prepare(viewport: &mut ViewportGpu, frame: &BackendFrame<'_>) {
        assert!(
            viewport.wait_preparation(frame, &AtomicBool::new(false)),
            "the GPU prepares"
        );
    }

    /// [`pass`] with the caller's depth guide buffer.
    fn pass_into(
        viewport: &mut ViewportGpu,
        accum: &mut [Vec3],
        depth: &mut [f32],
    ) -> GpuAccumulate {
        with_frame((2, 0), |frame| {
            prepare(viewport, frame);
            let (mut normal, mut facet) = (vec![Vec3::ZERO; PIXELS], vec![0i32; PIXELS]);
            viewport.try_accumulate_cancellable(
                frame,
                &mut FrameOutputs {
                    accum,
                    depth,
                    normal: &mut normal,
                    facet_id: &mut facet,
                },
                &AtomicBool::new(false),
            )
        })
    }

    /// The CPU tracer alone over the `(first sample, count)` ranges, in that order.
    fn cpu_only(spp: u32, ranges: &[(u32, u32)]) -> Buffers {
        let mut buffers = Buffers::new();
        with_frame((spp, ranges[0].0), |frame| {
            for &(first, count) in ranges {
                let mut outputs = buffers.outputs();
                let (accum, guides) = outputs.split();
                let part = BackendFrame {
                    sample_offset: first,
                    spp: count,
                    ..*frame
                };
                let traced = render_frame_scanlines_cancellable(
                    &part,
                    (accum, Some(guides)),
                    &AtomicBool::new(false),
                );
                assert!(
                    matches!(traced, PassEnd::Done(_)),
                    "the CPU reference is traced"
                );
            }
        });
        buffers
    }

    /// One pass of samples `6..6 + spp` through the frame dispatch on `target`, with equal
    /// measured rates so that `CpuGpu` splits it in half.
    fn dispatched(viewport: &mut ViewportGpu, target: LocalComputeTarget, spp: u32) -> Buffers {
        let mut buffers = Buffers::new();
        with_frame((spp, 6), |frame| {
            prepare(viewport, frame);
            let mut hybrid = HybridPacing::new();
            hybrid.prepare_frame(frame);
            hybrid.observe_gpu_only(20, std::time::Duration::from_secs(1));
            hybrid.observe_cpu_only(20, std::time::Duration::from_secs(1));
            assert_eq!(
                accumulate_frame_samples_cancellable(
                    viewport,
                    frame,
                    &mut buffers.outputs(),
                    &mut hybrid,
                    target,
                    &AtomicBool::new(false),
                ),
                PassEnd::Done(())
            );
        });
        buffers
    }

    /// One compute target under fault, its samples, and what the CPU traces without and after
    /// a fault, each range as `(first sample, count)`.
    struct Route {
        target: LocalComputeTarget,
        spp: u32,
        unfaulted: &'static [(u32, u32)],
        faulted: &'static [(u32, u32)],
    }

    /// Every fault of a pass, overlapped and sequential guides, on the GPU
    /// alone and on the CPU+GPU split, ends in the CPU fallback with the pixels of a CPU-only
    /// trace and each sample range traced once. Fails when partial GPU output stays in the
    /// buffers, or the fallback traces a range twice, not at all, or at other sample indices.
    #[test]
    fn every_gpu_fault_falls_back_to_each_missing_sample_once() {
        let routes = [
            Route {
                target: LocalComputeTarget::Gpu,
                spp: 4,
                unfaulted: &[],
                faulted: &[(6, 4)],
            },
            Route {
                target: LocalComputeTarget::CpuGpu,
                spp: 8,
                unfaulted: &[(10, 4)],
                faulted: &[(10, 4), (6, 4)],
            },
        ];
        for Route {
            target,
            spp,
            unfaulted,
            faulted,
        } in routes
        {
            let Some(mut control) = viewport() else {
                return;
            };
            dispatched(&mut control, target, spp);
            assert_eq!(control.cpu_ranges, unfaulted, "the control on {target:?}");
            let expected = cpu_only(spp, faulted);
            for stage in [
                PassStage::BeforeRadiance,
                PassStage::AfterRadiance,
                PassStage::GuideJoin,
            ] {
                for overlap in [true, false] {
                    let Some(mut viewport) = viewport() else {
                        return;
                    };
                    viewport.last_gpu_ok = overlap;
                    viewport.fail_passes_at(Some(stage));
                    let traced = dispatched(&mut viewport, target, spp);
                    let case = format!("{target:?}, {stage:?}, overlap {overlap}");
                    assert_eq!(viewport.cpu_ranges, faulted, "{case}");
                    assert_eq!(
                        viewport.card.retired,
                        stage != PassStage::GuideJoin,
                        "{case}"
                    );
                    assert!(traced == expected, "pixels differ: {case}");
                }
            }
        }
    }

    /// The sum of one pass that never failed.
    fn reference() -> Option<Vec<Vec3>> {
        let mut viewport = viewport()?;
        let mut accum = vec![Vec3::ZERO; PIXELS];
        assert_eq!(pass(&mut viewport, &mut accum), GpuAccumulate::Done);
        Some(accum)
    }

    /// A failure of the guide work zeroes the pass buffer and declines, but the
    /// GPU stays in use: the pass run again without the failure equals the reference, so each
    /// sample counted once.
    fn assert_guide_failure_is_discarded(overlap: bool) {
        let Some(expected) = reference() else {
            return;
        };
        let Some(mut viewport) = viewport() else {
            return;
        };
        viewport.last_gpu_ok = overlap;
        viewport.seam = PassSeam::failing_at(PassStage::GuideJoin);
        let mut accum = vec![Vec3::ZERO; PIXELS];
        let outcome = pass(&mut viewport, &mut accum);
        assert!(
            matches!(outcome, GpuAccumulate::Declined(DECLINE_GUIDES_PANICKED)),
            "a guide failure declines the pass"
        );
        assert!(
            accum.iter().all(|pixel| *pixel == Vec3::ZERO),
            "the pass buffer is zeroed"
        );
        assert!(
            !viewport.card.retired,
            "a guide failure does not retire the GPU"
        );
        assert!(
            viewport.applied_guide_key.is_none(),
            "no guide generation is kept"
        );
        viewport.seam = PassSeam::default();
        assert_eq!(pass(&mut viewport, &mut accum), GpuAccumulate::Done);
        assert!(
            accum == expected,
            "the retry equals a pass that never failed"
        );
    }

    /// A failure of the GPU turn at `stage` zeroes the pass buffer, declines and
    /// retires the GPU: the next pass declines with the retired reason and touches nothing.
    fn assert_gpu_turn_failure_retires(stage: PassStage, overlap: bool) {
        let Some(mut viewport) = viewport() else {
            return;
        };
        viewport.last_gpu_ok = overlap;
        viewport.seam = PassSeam::failing_at(stage);
        let mut accum = vec![Vec3::ZERO; PIXELS];
        let outcome = pass(&mut viewport, &mut accum);
        assert!(
            matches!(outcome, GpuAccumulate::Declined(DECLINE_GPU_TURN_PANICKED)),
            "a GPU turn failure at {stage:?} declines the pass"
        );
        assert!(
            accum.iter().all(|pixel| *pixel == Vec3::ZERO),
            "a failure at {stage:?} zeroes the pass buffer"
        );
        assert!(
            viewport.card.retired,
            "a GPU turn failure at {stage:?} retires the GPU"
        );
        viewport.seam = PassSeam::default();
        let retry = pass(&mut viewport, &mut accum);
        assert!(
            matches!(retry, GpuAccumulate::Declined(DECLINE_GPU_RETIRED)),
            "a retired GPU is never retried"
        );
        assert!(
            accum.iter().all(|pixel| *pixel == Vec3::ZERO),
            "the retry wrote nothing"
        );
    }

    /// A failure in the GPU turn of a pass with no guide work due zeroes the pass buffer,
    /// declines and retires the GPU.
    #[test]
    fn a_failure_with_no_guide_work_due_zeroes_the_pass_buffer() {
        let Some(mut viewport) = viewport() else {
            return;
        };
        let mut accum = vec![Vec3::ZERO; PIXELS];
        assert_eq!(pass(&mut viewport, &mut accum), GpuAccumulate::Done);
        assert!(
            accum.iter().any(|pixel| *pixel != Vec3::ZERO),
            "the first pass lit the stone"
        );
        // The same frame again, into the next pass's buffer: the guides are applied.
        accum.fill(Vec3::ZERO);
        viewport.seam = PassSeam::failing_at(PassStage::AfterRadiance);
        let outcome = pass(&mut viewport, &mut accum);
        assert!(matches!(
            outcome,
            GpuAccumulate::Declined(DECLINE_GPU_TURN_PANICKED)
        ));
        assert!(
            accum.iter().all(|pixel| *pixel == Vec3::ZERO),
            "the partial radiance is dropped"
        );
        assert!(
            viewport.card.retired,
            "the GPU turn failed, so the GPU is retired"
        );
    }

    /// A failure before the radiance write (overlapped pass) retires the GPU.
    #[test]
    fn a_failure_before_the_radiance_write_retires_the_gpu() {
        assert_gpu_turn_failure_retires(PassStage::BeforeRadiance, true);
    }

    /// A failure after the radiance write, overlapped and sequential guides, retires the
    /// GPU.
    #[test]
    fn a_failure_after_the_radiance_write_retires_the_gpu() {
        assert_gpu_turn_failure_retires(PassStage::AfterRadiance, true);
        assert_gpu_turn_failure_retires(PassStage::AfterRadiance, false);
    }

    /// A GPU pass of an epoch whose guides are already in the caller's buffers reads none back
    /// and runs no prepass; a pass over stale guides writes them. Fails when the guides are
    /// copied although the caller already holds them.
    /// Runs on the GPU: `PLEOCHROMA_REQUIRE_GPU=1` fails instead of skipping.
    #[test]
    fn a_pass_over_valid_guides_reads_none_back_and_a_pass_over_stale_guides_does() {
        const SENTINEL: f32 = -7.0;
        let Some(mut viewport) = viewport() else {
            return;
        };
        let mut accum = vec![Vec3::ZERO; PIXELS];
        let mut depth = vec![SENTINEL; PIXELS];
        viewport.ask_for_guides(GuideDemand {
            path_sig_wanted: true,
            guides_valid: true,
        });
        assert_eq!(
            pass_into(&mut viewport, &mut accum, &mut depth),
            GpuAccumulate::Done
        );
        assert!(
            depth.iter().all(|value| *value == SENTINEL),
            "valid guides are not read back"
        );
        assert!(
            viewport.applied_guide_key.is_some(),
            "the pose is recorded as applied"
        );
        // A reset epoch: the caller's buffers belong to another view, and the render loop
        // invalidates the cache with the reset.
        viewport.ask_for_guides(GuideDemand {
            path_sig_wanted: true,
            guides_valid: false,
        });
        viewport.invalidate_guide_cache();
        accum.fill(Vec3::ZERO);
        assert_eq!(
            pass_into(&mut viewport, &mut accum, &mut depth),
            GpuAccumulate::Done
        );
        assert!(
            depth.iter().any(|value| *value != SENTINEL),
            "stale guides are read back"
        );
    }

    /// One GPU pass builds the guide key once, however many of its steps (stale check,
    /// prepass, copy) need it. Fails when a step builds its own.
    #[test]
    fn a_gpu_pass_builds_the_guide_key_once() {
        let Some(mut viewport) = viewport() else {
            return;
        };
        let builds = |viewport: &ViewportGpu| {
            viewport
                .guide_key_builds
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let (mut accum, mut depth) = (vec![Vec3::ZERO; PIXELS], vec![0.0f32; PIXELS]);
        assert_eq!(
            pass_into(&mut viewport, &mut accum, &mut depth),
            GpuAccumulate::Done
        );
        assert_eq!(
            builds(&viewport),
            1,
            "a pass over stale guides builds one key"
        );
        viewport.ask_for_guides(GuideDemand {
            path_sig_wanted: true,
            guides_valid: true,
        });
        accum.fill(Vec3::ZERO);
        assert_eq!(
            pass_into(&mut viewport, &mut accum, &mut depth),
            GpuAccumulate::Done
        );
        assert_eq!(
            builds(&viewport),
            2,
            "a pass over valid guides builds one key"
        );
    }

    /// A failure during the guide join, overlapped and sequential guides, is discarded
    /// without retiring the GPU.
    #[test]
    fn a_failure_during_the_guide_join_is_discarded_without_retiring() {
        assert_guide_failure_is_discarded(true);
        assert_guide_failure_is_discarded(false);
    }

    /// A new exposure needs no new preparation: the first pass after it is the card's.
    #[test]
    fn a_picture_after_a_light_change_uses_the_card_at_once() {
        let Some(mut viewport) = viewport() else {
            return;
        };
        with_frame((2, 0), |frame| {
            prepare(&mut viewport, frame);
            let brighter = BackendFrame {
                environment: LightingPreset::Daylight.studio(2.0, 0.4, 0.35),
                ..*frame
            };
            let mut hybrid = HybridPacing::new();
            hybrid.prepare_frame(&brighter);
            hybrid.gpu_rate = Some(100.0);
            hybrid.cpu_rate = Some(1.0);
            let mut buffers = Buffers::new();
            assert_eq!(
                accumulate_frame_samples_cancellable(
                    &mut viewport,
                    &brighter,
                    &mut buffers.outputs(),
                    &mut hybrid,
                    LocalComputeTarget::CpuGpu,
                    &AtomicBool::new(false),
                ),
                PassEnd::Done(())
            );
            assert_eq!(viewport.cpu_ranges, []);
        });
    }

    /// With a card that traces its half, the guides of a split pass are those of a card pass.
    #[test]
    fn a_split_pass_takes_its_guides_from_the_card_half() {
        let (Some(mut both), Some(mut card)) = (viewport(), viewport()) else {
            return;
        };
        let split = dispatched(&mut both, LocalComputeTarget::CpuGpu, 8);
        let alone = dispatched(&mut card, LocalComputeTarget::Gpu, 8);
        assert_eq!(split.depth, alone.depth);
        assert_eq!(split.normal, alone.normal);
        assert_eq!(split.facet, alone.facet);
        assert_eq!(both.cpu_ranges, [(10, 4)]);
        assert_eq!(card.cpu_ranges, []);
    }
}

/// A hybrid frame whose GPU task panicked outside its guarded pass
/// zeroes the pass buffer and retires the GPU; a task that returned keeps the buffer.
#[test]
fn a_hybrid_gpu_task_panic_zeroes_the_pass_buffer_and_retires_the_gpu() {
    use std::time::Duration;
    let mut viewport = ViewportGpu::without_card();
    assert_eq!(viewport.gpu.adapter_label(), None);
    let mut accum = vec![Vec3::splat(3.0); 4];
    let (mut depth, mut normal, mut facet) = (vec![0.0f32; 4], vec![Vec3::ZERO; 4], vec![0i32; 4]);
    let mut out = FrameOutputs {
        accum: &mut accum,
        depth: &mut depth,
        normal: &mut normal,
        facet_id: &mut facet,
    };
    let finished = Ok((GpuAccumulate::Done, Duration::from_millis(3)));
    let (outcome, time) =
        dispatch::gpu_task_outcome(&mut viewport, &mut out, finished, Duration::from_millis(7));
    assert_eq!(outcome, GpuAccumulate::Done);
    assert_eq!(time, Duration::from_millis(3));
    assert!(!viewport.card.retired);
    assert_eq!(
        out.accum,
        [Vec3::splat(3.0); 4],
        "a finished task keeps the sum"
    );

    let panicked = Err(Box::new("the GPU task panicked") as Box<dyn std::any::Any + Send>);
    let (outcome, time) =
        dispatch::gpu_task_outcome(&mut viewport, &mut out, panicked, Duration::from_millis(7));
    assert_eq!(
        outcome,
        GpuAccumulate::Declined(dispatch::DECLINE_GPU_THREAD_PANICKED)
    );
    assert_eq!(time, Duration::from_millis(7));
    assert_eq!(
        out.accum,
        [Vec3::ZERO; 4],
        "the half-written sum is dropped"
    );
    assert!(viewport.card.retired, "the GPU is never retried");
}

/// Guides that the caller's buffers hold are neither computed nor read back, stale ones are,
/// and the signature is walked only when it is wanted.
#[test]
fn valid_guides_are_neither_computed_nor_copied() {
    const SENTINEL: f32 = -7.0;
    let mut viewport = ViewportGpu::without_card();
    let demand = |path_sig_wanted, guides_valid| GuideDemand {
        path_sig_wanted,
        guides_valid,
    };
    with_frame((1, 0), |frame| {
        let key = viewport.pass_guide_key(frame);
        let cancel = AtomicBool::new(false);
        let mut buffers = Buffers::new();
        buffers.depth.fill(SENTINEL);
        let mut out = buffers.outputs();

        viewport.ask_for_guides(demand(false, true));
        assert!(viewport.copy_guides(frame, &key, &mut out, &cancel));
        assert!(
            out.depth
                .iter()
                .all(|depth| depth.to_bits() == SENTINEL.to_bits())
        );
        assert!(viewport.applied_guide_key.is_some());

        viewport.invalidate_guide_cache();
        viewport.ask_for_guides(demand(false, false));
        assert!(viewport.copy_guides(frame, &key, &mut out, &cancel));
        assert!(
            out.depth
                .iter()
                .all(|depth| depth.to_bits() != SENTINEL.to_bits())
        );

        viewport.ask_for_guides(demand(true, false));
        let n_d = frame.material.dispersion.n_d();
        assert_eq!(viewport.guide_n_d(frame).to_bits(), n_d.to_bits());
        viewport.ask_for_guides(demand(false, false));
        assert_eq!(viewport.guide_n_d(frame).to_bits(), 0.0_f32.to_bits());
    });
}

/// A pass that finishes keeps its radiance and returns its value.
#[test]
fn a_finished_pass_keeps_its_radiance() {
    let mut accum = vec![Vec3::ZERO; 4];
    let (mut depth, mut normal, mut facet) = (vec![0.0f32; 4], vec![Vec3::ZERO; 4], vec![0i32; 4]);
    let mut out = FrameOutputs {
        accum: &mut accum,
        depth: &mut depth,
        normal: &mut normal,
        facet_id: &mut facet,
    };
    let ran = guarded_pass(&mut out, |out| {
        out.accum[0] = Vec3::ONE;
        7
    });
    assert_eq!(ran, Some(7));
    assert_eq!(accum[0], Vec3::ONE);
}
