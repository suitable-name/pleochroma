//! What the live loop does with a pass that cannot run: it parks on invalid input
//! , and a failed GPU pass is retried on the CPU without losing or
//! repeating a sample.

use super::{
    state::LiveLoop,
    test_support::{HANG, SilentUi, Stepped, context, live_loop, start},
};
use crate::{
    bridge::render_thread::{RenderContext, test_materials::hazy},
    settings::model::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::optics::{
    materials::GemMaterial,
    raytracer::{DEFAULT_POSE, transport::PreparedMaterial},
};
use std::{
    sync::{Arc, Mutex, mpsc::channel},
    thread,
};

/// What a loop holds after one iteration.
struct Report {
    samples: u32,
    sum: Vec<Vec3>,
}

/// A driver that reports the accumulation of its loop.
fn drive(ctx: &Arc<Mutex<RenderContext>>) -> Stepped<Report> {
    start(
        ctx,
        |_| {},
        |live| Report {
            samples: live.accum.accum_samples,
            sum: live.accum.accum_buffer.clone(),
        },
    )
}

/// Iterates until the picture holds every sample.
fn finish(driven: &Stepped<Report>) -> Report {
    driven.settle(|report| (report.samples == 2).then_some(report))
}

/// The live loop asks for the guides of a view once: none with a signature for the preview,
/// the signature from the first full-size pass, and none again after it. The benchmark is
/// measured against this.
#[test]
fn the_live_loop_asks_for_the_guides_of_a_view_once() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    RenderContext::lock(&ctx).switches.denoise_enabled = true;
    let mut live = live_loop(&ctx, SilentUi);
    let demands = |live: &mut LiveLoop| {
        let mut seen = Vec::new();
        // Ends with the last sample: a further iteration would park this thread.
        for _ in 0..8 {
            live.step_once();
            let demand = live.tracer.gpu_backend.guide_demand();
            seen.push((demand.path_sig_wanted, demand.guides_valid));
            if live.accum.accum_samples == 2 {
                break;
            }
        }
        seen.dedup();
        seen
    };
    let expected = [(false, false), (true, false), (true, true)];
    assert_eq!(demands(&mut live), expected);
    RenderContext::lock(&ctx).yaw += 0.1;
    assert_eq!(demands(&mut live), expected);
}

/// A valid stone that only the processor draws gets its picture, whatever Local Compute
/// says. Fails when the pacing encodes the material for the card.
#[test]
fn a_zoned_stone_with_a_haze_is_traced_by_the_live_loop() {
    assert!(!hazy().gpu_supported(), "premise: the card declines it");
    assert!(
        PreparedMaterial::try_new(&hazy()).is_ok(),
        "premise: the processor draws it"
    );
    for target in [LocalComputeTarget::Cpu, LocalComputeTarget::CpuGpu] {
        let ctx = context(DEFAULT_POSE.distance, target);
        {
            let mut held = RenderContext::lock(&ctx);
            held.material_override = GemMaterial::by_name("Ametrine");
            held.inclusion_sigma_s = 0.5;
            held.dirty = true;
        }
        let picture = finish(&drive(&ctx));
        assert_eq!(picture.samples, 2, "{target:?}");
        assert!(
            picture.sum.iter().any(|pixel| *pixel != Vec3::ZERO),
            "{target:?}"
        );
    }
}

/// An invalid camera parks the iteration. Only an edit ends it (a wake-up
/// without one does not), an edit that leaves the camera invalid gives one more attempt, and
/// the correcting edit gives the picture of a loop that never saw the invalid input. Fails
/// without the wait (the loop never reports a park, and the iteration ends by itself), with a
/// time limit on it, and when a claimed sample is lost or repeated.
#[test]
fn an_invalid_camera_parks_the_loop_until_an_edit_and_loses_no_sample() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let driven = drive(&ctx);

    driven.step_until_parked();
    driven.assert_stays_parked();

    RenderContext::lock(&ctx).yaw += 0.1;
    assert_eq!(driven.ended().samples, 0, "the edit ends the wait");
    assert!(!driven.has_parked(), "one attempt per iteration");

    // Still invalid: the next attempt parks again.
    driven.step_until_parked();
    driven.assert_stays_parked();
    RenderContext::lock(&ctx).distance = DEFAULT_POSE.distance;
    assert_eq!(driven.ended().samples, 0);
    let recovered = finish(&driven);

    let clean_ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    RenderContext::lock(&clean_ctx).yaw += 0.1;
    let clean = finish(&drive(&clean_ctx));
    assert!(
        clean.sum.iter().any(|pixel| *pixel != Vec3::ZERO),
        "the control traced the stone"
    );
    assert_eq!(recovered.sum, clean.sum, "every sample once");
}

/// Stopping the loop ends a parked iteration and the thread.
#[test]
fn a_stop_ends_a_parked_loop() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let parks = RenderContext::lock(&ctx).wake.probe_parks();
    let (ended, end) = channel();
    let loop_ctx = Arc::clone(&ctx);
    let thread = thread::spawn(move || {
        let mut live = live_loop(&loop_ctx, SilentUi);
        while live.step_once() {}
        let _ = ended.send(());
    });
    parks.recv_timeout(HANG).expect("the invalid camera parks");
    assert!(end.try_recv().is_err(), "parked, not ended");
    RenderContext::lock(&ctx).running = false;
    end.recv_timeout(HANG).expect("the stop ends the loop");
    thread.join().expect("the loop thread did not panic");
}

/// The fallback through the live loop's own pass, with its ledger.
#[cfg(feature = "gpu")]
mod gpu_fallback {
    use super::{
        super::{
            frame::{FrameScene, LightPaths, PhaseView, RemoteView, StillSync},
            state::LiveLoop,
            test_support::plain_frame,
        },
        *,
    };
    use crate::bridge::{
        render_thread::{
            context::snapshot_frame_inputs, gpu_backend::PassStage, local_preview::RenderPhase,
        },
        sample_cursor::LiveEpoch,
    };
    use pleochroma::optics::raytracer::FrameSolveReport;

    const PIXELS: usize = 64;

    /// A loop with an 8 x 8 accumulation and an epoch to claim from.
    fn claiming_loop() -> (LiveLoop, Arc<LiveEpoch>) {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Gpu);
        let mut live = live_loop(&ctx, SilentUi);
        live.accum.accum_buffer = vec![Vec3::ZERO; PIXELS];
        live.accum.first_hit_depth = vec![0.0; PIXELS];
        live.accum.first_hit_normal = vec![Vec3::ZERO; PIXELS];
        live.accum.first_hit_facet_id = vec![0; PIXELS];
        (live, Arc::new(LiveEpoch::new(8, 8, 16)))
    }

    /// Claims two samples and traces them on `target`, as `step_with` does after its claim.
    fn pass(live: &mut LiveLoop, epoch: &Arc<LiveEpoch>, target: LocalComputeTarget) {
        let mut inp = snapshot_frame_inputs(&live.ctx);
        inp.local_compute_target = target;
        let mut f = plain_frame(inp);
        f.remote = RemoteView {
            active: true,
            epoch: Some(Arc::clone(epoch)),
            done_now: 0,
        };
        let pv = PhaseView {
            light_paths: LightPaths::Unavailable,
            camera_moving: false,
            phase: RenderPhase::Final,
            width: 8,
            height: 8,
            trace_target: 16,
            dirty: false,
            dimensions_changed: false,
        };
        let st = StillSync {
            adaptive_on: false,
            cache_wanted: false,
            relight_build_due: false,
        };
        let material = live
            .scene
            .material(&f.inp)
            .expect("the scene has a material");
        let scene = FrameScene {
            material: &material,
            finishes: &[],
        };
        let claimed = epoch.claim_local(2).expect("the epoch has samples");
        let flow = live.trace(&f, &pv, &st, &scene, Some(claimed));
        assert!(flow.is_continue(), "the pass is committed");
    }

    /// Everything a pass leaves behind: the count, the next unclaimed sample, the sum, the
    /// guides and the lost solves.
    type Ledger = (
        u32,
        u32,
        Vec<Vec3>,
        Vec<f32>,
        Vec<Vec3>,
        Vec<i32>,
        FrameSolveReport,
    );

    fn ledger(live: &LiveLoop, epoch: &LiveEpoch) -> Ledger {
        let next = epoch.claim_local(2).expect("the epoch has samples");
        epoch.return_to_local(next);
        (
            live.accum.accum_samples,
            next.first_sample(),
            live.accum.accum_buffer.clone(),
            live.accum.first_hit_depth.clone(),
            live.accum.first_hit_normal.clone(),
            live.accum.first_hit_facet_id.clone(),
            live.accum.solve_report.clone(),
        )
    }

    /// A pass whose GPU attempt fails at any stage leaves exactly what a
    /// CPU-only pass leaves. Fails when partial GPU radiance stays in the sum, or a sample
    /// range is claimed, counted or traced twice. Runs on the GPU:
    /// `PLEOCHROMA_REQUIRE_GPU=1` fails instead of skipping.
    #[test]
    fn a_failed_first_gpu_pass_equals_a_cpu_only_pass() {
        let (mut reference, reference_epoch) = claiming_loop();
        pass(&mut reference, &reference_epoch, LocalComputeTarget::Cpu);
        let expected = ledger(&reference, &reference_epoch);
        assert_eq!((expected.0, expected.1), (2, 2), "the control ledger");

        for stage in [
            PassStage::BeforeRadiance,
            PassStage::AfterRadiance,
            PassStage::GuideJoin,
        ] {
            let (mut live, epoch) = claiming_loop();
            if !live.tracer.gpu_backend.adapter_or_skip() {
                return;
            }
            live.tracer.gpu_backend.fail_passes_at(Some(stage));
            pass(&mut live, &epoch, LocalComputeTarget::Gpu);
            assert_eq!(ledger(&live, &epoch), expected, "failure at {stage:?}");
        }
    }

    /// A GPU turn that fails in a later pass, which keeps no snapshot,
    /// costs none of the committed samples. The expected state is the same first pass
    /// followed by a CPU-only pass. Fails when the failure restarts the accumulation.
    #[test]
    fn a_failed_later_gpu_pass_keeps_the_committed_samples() {
        for stage in [PassStage::BeforeRadiance, PassStage::AfterRadiance] {
            let (mut reference, reference_epoch) = claiming_loop();
            if !reference.tracer.gpu_backend.adapter_or_skip() {
                return;
            }
            pass(&mut reference, &reference_epoch, LocalComputeTarget::Gpu);
            pass(&mut reference, &reference_epoch, LocalComputeTarget::Cpu);
            let expected = ledger(&reference, &reference_epoch);
            assert_eq!((expected.0, expected.1), (4, 4), "the control ledger");

            let (mut live, epoch) = claiming_loop();
            pass(&mut live, &epoch, LocalComputeTarget::Gpu);
            live.tracer.gpu_backend.fail_passes_at(Some(stage));
            pass(&mut live, &epoch, LocalComputeTarget::Gpu);
            assert_eq!(ledger(&live, &epoch), expected, "failure at {stage:?}");
        }
    }
}
