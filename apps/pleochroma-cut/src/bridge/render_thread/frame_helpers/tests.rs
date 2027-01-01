mod live_trace;

use super::*;
use crate::bridge::render_thread::{
    context::wake::LoopWake,
    metrics_worker::NOT_YET_EVALUATED,
    progress::Stage,
    trace_state::{CountingTrace, TraceCall},
};
use std::{
    cell::RefCell,
    sync::mpsc::{Sender, channel},
};

/// The flags of a final frame with 1 of 2 samples.
fn frame_flags(stamp: TraceStamp) -> FrameActivityFlags {
    FrameActivityFlags {
        phase: RenderPhase::Final,
        samples: 1,
        target_samples: 2,
        camera_moving: false,
        converged: false,
        stamp,
    }
}

/// A 1 x 1 picture of scene 7 with the figures of request 12.
fn payload(stamp: TraceStamp, cancel: Option<bool>, receipt: Option<Receipt>) -> FramePayload {
    FramePayload {
        image: slint::SharedPixelBuffer::new(1, 1),
        scene_generation: 7,
        figures: ViewFigures {
            request: 12,
            ..NOT_YET_EVALUATED
        },
        activity_flags: frame_flags(stamp),
        cancel: cancel.map(|raised| Arc::new(AtomicBool::new(raised))),
        receipt,
    }
}

/// Lands `payload`, writing what reached the picture and the figures into `log`.
fn land(ui: &CountingTrace, trace: &mut ShownTrace, payload: FramePayload) -> Vec<String> {
    let log = RefCell::new(Vec::new());
    let image = |_: &CountingTrace, _: slint::SharedPixelBuffer<slint::Rgba8Pixel>, scene: u64| {
        log.borrow_mut().push(format!("image {scene}"));
    };
    let metrics = |_: &CountingTrace, figures: ViewFigures| {
        log.borrow_mut()
            .push(format!("metrics {}", figures.request));
    };
    land_frame(ui, trace, payload, &image, &metrics);
    log.into_inner()
}

#[test]
fn a_queued_message_lands_only_while_its_picture_is_wanted() {
    let shown = [
        TraceCall::Started(1),
        TraceCall::Progress(Stage::Rendering, 1, 2),
    ];
    for raised in [false, true] {
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        let flags = frame_flags(TraceStamp::next());
        land_progress(&ui, &mut trace, &AtomicBool::new(raised), 7, flags);
        if raised {
            assert_eq!(ui.take(), [] as [TraceCall; 0]);
            assert_eq!(trace, ShownTrace::default());
        } else {
            assert_eq!(ui.take(), shown);
        }
    }
    for cancel in [None, Some(false), Some(true)] {
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        let log = land(&ui, &mut trace, payload(TraceStamp::next(), cancel, None));
        if cancel == Some(true) {
            assert_eq!(log, [] as [String; 0]);
            assert_eq!(ui.take(), [] as [TraceCall; 0]);
            assert_eq!(trace, ShownTrace::default());
        } else {
            assert_eq!(log, ["image 7", "metrics 12"], "{cancel:?}");
            assert_eq!(ui.take(), shown, "{cancel:?}");
        }
    }

    let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
    let older = TraceStamp::next();
    let flags = frame_flags(TraceStamp::next());
    land_progress(&ui, &mut trace, &AtomicBool::new(false), 7, flags);
    let _ = ui.take();
    let log = land(&ui, &mut trace, payload(older, None, None));
    assert_eq!(log, ["image 7", "metrics 12"]);
    assert_eq!(ui.take(), [] as [TraceCall; 0]);
}

#[test]
fn a_newer_picture_withdraws_the_one_that_waits() {
    let (sender, told) = channel();
    let wake: Arc<LoopWake> = Arc::default();
    let receipt = |stamp, sender: &Sender<(TraceStamp, Delivery)>| {
        Some(Receipt::new(stamp, sender.clone(), Arc::clone(&wake)))
    };
    let answers = || told.try_iter().collect::<Vec<_>>();
    let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
    let (a, b) = (TraceStamp::next(), TraceStamp::next());
    let start = wake.epoch();

    let first = payload(a, None, receipt(a, &sender));
    let second = payload(b, None, receipt(b, &sender));
    let kept = newer_frame(first, second);
    assert_eq!(answers(), [(a, Delivery::Withdrawn)]);
    assert_eq!(wake.epoch(), start);
    let _ = land(&ui, &mut trace, kept);
    assert_eq!(answers(), [(b, Delivery::Shown)]);
    assert_eq!(wake.epoch(), start + 1);

    let c = TraceStamp::next();
    let _ = land(&ui, &mut trace, payload(c, Some(true), receipt(c, &sender)));
    assert_eq!(answers(), [(c, Delivery::Withdrawn)]);
    assert_eq!(wake.epoch(), start + 2);

    let d = TraceStamp::next();
    let kept = newer_frame(payload(d, None, None), payload(d, None, None));
    let _ = land(&ui, &mut trace, kept);
    assert_eq!(answers(), [] as [(TraceStamp, Delivery); 0]);
    assert_eq!(wake.epoch(), start + 2);
}

#[test]
fn bootstrap_and_final_at_identical_tiny_dimensions_never_mix_radiance() {
    use crate::bridge::{
        render_thread::local_preview::{AfterFinal, PreviewState},
        sample_cursor::LiveEpoch,
    };
    let mut preview = PreviewState::default();
    let mut accum = vec![Vec3::splat(9.0)];
    let mut depth = vec![1.0];
    let mut normal = vec![Vec3::ZERO];
    let mut facet = vec![0];
    let (mut samples, mut width, mut height) = (1, 1, 1);
    let epoch = LiveEpoch::new(1, 1, 1024);
    let select = |preview: &mut PreviewState| {
        preview.select_keeping(
            1,
            false,
            false,
            LiveComputeTarget::Both,
            true,
            AfterFinal::Restart,
        )
    };
    select(&mut preview);
    preview.published();
    let (_, reset) = select(&mut preview);
    assert!(reset);
    update_accumulation_state(
        1,
        1,
        reset,
        &mut AccumulationBuffers {
            accum: &mut accum,
            first_hit_depth: &mut depth,
            first_hit_normal: &mut normal,
            first_hit_facet_id: &mut facet,
        },
        &mut samples,
        &mut width,
        &mut height,
    );
    assert_eq!(samples, 0);
    assert_eq!(accum, [Vec3::ZERO]);
    assert_eq!(
        epoch.claim_local(1),
        pleochroma_dispatch::SampleRange::new(0, 1),
        "preview consumed no final sample range"
    );
}

// ---- pacing_sleep: only the unused remainder of the frame interval ---------------

#[test]
fn a_paced_iteration_sleeps_only_the_unused_remainder() {
    let frame = Duration::from_millis(16);
    assert_eq!(
        pacing_sleep(true, Duration::from_millis(5), frame),
        Some(Duration::from_millis(11))
    );
}

#[test]
fn a_paced_iteration_that_ran_long_does_not_sleep() {
    let frame = Duration::from_millis(16);
    assert_eq!(pacing_sleep(true, Duration::from_millis(16), frame), None);
    assert_eq!(pacing_sleep(true, Duration::from_millis(40), frame), None);
}

#[test]
fn an_unpaced_iteration_never_sleeps() {
    assert_eq!(
        pacing_sleep(false, Duration::ZERO, Duration::from_millis(16)),
        None
    );
}

// ---- tracing_suspended: the four independent suspend flags ----------------------

/// The four reasons the combination tests below walk through (the material is separate).
const FOUR_REASONS: [SuspensionReason; 4] = [
    SuspensionReason::Paused,
    SuspensionReason::TabHidden,
    SuspensionReason::RemoteOwnsImage,
    SuspensionReason::ExportRunning,
];

/// The flags holding exactly the reasons of `FOUR_REASONS` whose bit is set in `mask`.
fn flags_of(mask: usize) -> SuspensionFlags {
    FOUR_REASONS
        .iter()
        .enumerate()
        .fold(SuspensionFlags::NONE, |flags, (bit, reason)| {
            flags.with(*reason, mask & (1 << bit) != 0)
        })
}

#[test]
fn tracing_runs_only_when_no_reason_applies() {
    assert!(!SuspensionFlags::NONE.tracing_suspended());
}

#[test]
fn each_reason_alone_suspends_tracing() {
    for reason in FOUR_REASONS
        .into_iter()
        .chain([SuspensionReason::MaterialUnresolved])
    {
        let flags = SuspensionFlags::NONE.with(reason, true);
        assert!(flags.tracing_suspended(), "{reason:?}");
        assert!(flags.has(reason), "{reason:?}");
    }
    assert!(
        !SuspensionFlags::NONE
            .with(SuspensionReason::Paused, false)
            .tracing_suspended(),
        "an inactive reason adds nothing"
    );
}

#[test]
fn every_flag_combination_still_suspends_if_any_one_is_set() {
    for mask in 0..16 {
        assert_eq!(
            flags_of(mask).tracing_suspended(),
            mask != 0,
            "mask={mask:#06b}"
        );
    }
}

// ---- metrics_suspended: narrower than tracing_suspended ----

#[test]
fn an_invisible_tab_alone_does_not_suspend_metrics() {
    assert!(
        !SuspensionFlags::NONE
            .with(SuspensionReason::TabHidden, true)
            .metrics_suspended(),
        "an invisible picture must not freeze the HUD/tilt-dialog metrics -- \
             only tracing_suspended (the full trace) should see !tab_visible"
    );
}

#[test]
fn every_hard_suspend_reason_still_suspends_metrics() {
    for reason in [
        SuspensionReason::Paused,
        SuspensionReason::ExportRunning,
        SuspensionReason::MaterialUnresolved,
    ] {
        assert!(
            SuspensionFlags::NONE.with(reason, true).metrics_suspended(),
            "{reason:?}"
        );
    }
}

/// A remote worker that owns the picture suspends the local trace but
/// not the metrics, which score the local stone, so the HUD shows the figures of the stone on
/// screen for the whole remote render.
#[test]
fn a_remote_owned_picture_still_refreshes_the_metrics() {
    let remote = SuspensionFlags::NONE.with(SuspensionReason::RemoteOwnsImage, true);
    assert!(remote.tracing_suspended());
    assert!(!remote.metrics_suspended());
    assert!(
        remote
            .with(SuspensionReason::Paused, true)
            .metrics_suspended(),
        "a pause on top still blocks them"
    );
}

#[test]
fn metrics_suspended_is_never_stricter_than_tracing_suspended() {
    // metrics_suspended must be a subset of tracing_suspended's reasons: it
    // would make no sense for metrics to be blocked while full tracing (a
    // strictly more expensive computation) is allowed to run.
    for mask in 0..16 {
        let flags = flags_of(mask);
        if flags.metrics_suspended() {
            assert!(
                flags.tracing_suspended(),
                "metrics_suspended implies tracing_suspended: {flags:?}"
            );
        }
    }
}

// ---- remote_suspends_local / should_combine_remote: the mode-dependent split ----

#[test]
fn remote_only_is_the_sole_mode_where_remote_activity_suspends_local_tracing() {
    for mode in [
        LiveComputeTarget::LocalOnly,
        LiveComputeTarget::RemoteOnly,
        LiveComputeTarget::Both,
    ] {
        assert!(
            !remote_suspends_local(false, mode),
            "remote_active == false must never suspend, regardless of mode"
        );
    }
    assert!(
        !remote_suspends_local(true, LiveComputeTarget::LocalOnly),
        "LocalOnly never dispatches remote, but even if remote_active were \
             somehow true, LocalOnly must not suspend local tracing"
    );
    assert!(
        remote_suspends_local(true, LiveComputeTarget::RemoteOnly),
        "RemoteOnly must reproduce the pre-existing suspend-while-remote-active \
             behavior exactly"
    );
    assert!(
        !remote_suspends_local(true, LiveComputeTarget::Both),
        "Both must never suspend local tracing -- it keeps contributing, it never \
             yields the buffer to remote"
    );
}

#[test]
fn only_both_mode_combines_and_only_while_remote_is_still_active() {
    for mode in [
        LiveComputeTarget::LocalOnly,
        LiveComputeTarget::RemoteOnly,
        LiveComputeTarget::Both,
    ] {
        assert!(
            !should_combine_remote(false, mode),
            "remote_active == false must never combine, regardless of mode"
        );
    }
    assert!(!should_combine_remote(true, LiveComputeTarget::LocalOnly));
    assert!(
        !should_combine_remote(true, LiveComputeTarget::RemoteOnly),
        "RemoteOnly's local tracing is suspended whenever this could matter -- it \
             must never itself decide to combine"
    );
    assert!(should_combine_remote(true, LiveComputeTarget::Both));
}

/// A scene change during a combined render stops folding the now-stale remote contribution
/// into the display. The same `dirty` resets `accum` in `update_accumulation_state`.
#[test]
fn a_scene_change_during_a_combined_render_stops_combining_a_now_stale_contribution() {
    let resolved = resolve_remote_ownership(true, true, true);
    assert!(
        !resolved,
        "a genuine scene invalidation must release ownership even mid-combine"
    );
    assert!(
        !should_combine_remote(resolved, LiveComputeTarget::Both),
        "combining must stop the instant ownership is released, so local's freshly \
             reset accum_buffer (see update_accumulation_state's own dirty handling) is \
             never summed with a now-stale-scene remote contribution"
    );
}

// ---- resolve_remote_ownership: hand-off start, ownership release, steady states ----

#[test]
fn nothing_active_and_no_dirty_stays_inactive() {
    assert!(!resolve_remote_ownership(false, false, false));
}

#[test]
fn the_handoffs_own_settling_entry_does_not_release_ownership() {
    // DiscardLocalPreview sets `dirty` and `remote_active` together in one locked
    // mutation, starting from `remote_active == false` -- the frame that first
    // observes it has `dirty` and `remote_active` freshly true, `false` one frame ago.
    assert!(
        resolve_remote_ownership(true, true, false),
        "the hand-off starting must not immediately cancel itself"
    );
}

#[test]
fn a_completed_remote_render_is_not_overwritten_by_local_tracing() {
    // Steady state after `RemoteUpdate::Done`: `remote_active` stays `true`, and every
    // quiet frame (`dirty == false`) leaves it alone, so local tracing does not restart
    // over a finished remote image.
    assert!(resolve_remote_ownership(false, true, true));
}

#[test]
fn a_scene_change_after_a_completed_remote_render_resumes_local_tracing() {
    // A `gui::*` callback sets `ctx.dirty = true` for a reason unrelated to the
    // handoff machine; ownership must be released so local tracing resumes.
    assert!(!resolve_remote_ownership(true, true, true));
}

#[test]
fn a_dirty_frame_while_already_inactive_stays_inactive() {
    assert!(!resolve_remote_ownership(true, false, false));
    assert!(!resolve_remote_ownership(true, false, true));
}

#[test]
fn remote_rendering_survives_quiet_frames_with_no_dirty() {
    assert!(resolve_remote_ownership(false, true, true));
    assert!(resolve_remote_ownership(false, true, false));
}

/// Epoch A is active on the previous frame; during a blocked local pass
/// A is cleared and B installed with its own `dirty`. The previous activity does not count for
/// B, so the hand-off's dirty keeps B; for A itself (same epoch) a dirty still releases.
#[test]
fn a_replacement_epoch_is_not_released_by_its_own_handoff_dirty() {
    use crate::bridge::sample_cursor::LiveEpoch;
    use std::sync::Arc;
    let a = Arc::new(LiveEpoch::new(1, 1, 8));
    let b = Arc::new(LiveEpoch::new(1, 1, 8));
    let prev_a = Arc::downgrade(&a);

    let for_b = same_epoch_as_last_frame(true, Some(&prev_a), Some(&b));
    assert!(!for_b, "the previous frame held A, not B");
    assert!(
        resolve_remote_ownership(true, true, for_b),
        "B's own hand-off dirty must not release B"
    );

    let for_a = same_epoch_as_last_frame(true, Some(&prev_a), Some(&a));
    assert!(for_a);
    assert!(
        !resolve_remote_ownership(true, true, for_a),
        "a foreign dirty during A still releases A"
    );
    assert!(!same_epoch_as_last_frame(false, Some(&prev_a), Some(&a)));
    assert!(same_epoch_as_last_frame(true, None, None));
}

// ---- update_accumulation_state: suspension must never discard samples -----------

#[test]
fn a_quiet_frame_with_unchanged_dimensions_preserves_accumulated_samples() {
    // Models a suspended frame (paused/tab-hidden/remote_active/export_active):
    // `dirty == false`, same width/height. Neither branch may fire.
    let mut accum = vec![Vec3::new(1.0, 2.0, 3.0); 4];
    let mut first_hit_depth = vec![0.5; 4];
    let mut first_hit_normal = vec![Vec3::X; 4];
    let mut first_hit_facet_id = vec![7; 4];
    let mut accum_samples = 42;
    let mut last_width = 2;
    let mut last_height = 2;

    update_accumulation_state(
        2,
        2,
        false,
        &mut AccumulationBuffers {
            accum: &mut accum,
            first_hit_depth: &mut first_hit_depth,
            first_hit_normal: &mut first_hit_normal,
            first_hit_facet_id: &mut first_hit_facet_id,
        },
        &mut accum_samples,
        &mut last_width,
        &mut last_height,
    );

    assert_eq!(
        accum_samples, 42,
        "a suspended frame must not reset progress"
    );
    assert_eq!(
        accum,
        vec![Vec3::new(1.0, 2.0, 3.0); 4],
        "the running sum must survive"
    );
}

#[test]
fn a_dirty_frame_still_resets_accumulation_regardless_of_remote_ownership() {
    // `update_accumulation_state` only sees `dirty`/`width`/`height`, not
    // `remote_active`, by design: the reset and ownership-release decisions are
    // independent, both computed from the same `dirty` flag.
    let mut accum = vec![Vec3::new(1.0, 2.0, 3.0); 4];
    let mut first_hit_depth = vec![0.5; 4];
    let mut first_hit_normal = vec![Vec3::X; 4];
    let mut first_hit_facet_id = vec![7; 4];
    let mut accum_samples = 42;
    let mut last_width = 2;
    let mut last_height = 2;

    update_accumulation_state(
        2,
        2,
        true,
        &mut AccumulationBuffers {
            accum: &mut accum,
            first_hit_depth: &mut first_hit_depth,
            first_hit_normal: &mut first_hit_normal,
            first_hit_facet_id: &mut first_hit_facet_id,
        },
        &mut accum_samples,
        &mut last_width,
        &mut last_height,
    );

    assert_eq!(accum_samples, 0);
    assert_eq!(accum, vec![Vec3::ZERO; 4]);
}

/// The buffers and counters one [`update_accumulation_state`] call works on.
struct Accumulated {
    accum: Vec<Vec3>,
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet: Vec<i32>,
    samples: u32,
    size: (u32, u32),
}

impl Accumulated {
    /// One call for a picture `width` pixels wide and one high.
    fn update(&mut self, width: u32, dirty: bool) {
        update_accumulation_state(
            width,
            1,
            dirty,
            &mut AccumulationBuffers {
                accum: &mut self.accum,
                first_hit_depth: &mut self.depth,
                first_hit_normal: &mut self.normal,
                first_hit_facet_id: &mut self.facet,
            },
            &mut self.samples,
            &mut self.size.0,
            &mut self.size.1,
        );
    }
}

/// A resize resets everything, `dirty` keeps the guides and a quiet call changes nothing.
#[test]
fn the_reset_clears_what_the_moved_sentences_say() {
    let mut state = Accumulated {
        accum: vec![Vec3::splat(9.0)],
        depth: vec![2.0],
        normal: vec![Vec3::Y],
        facet: vec![4],
        samples: 5,
        size: (1, 1),
    };

    state.update(1, true);
    assert_eq!(state.accum, [Vec3::ZERO]);
    assert_eq!(state.samples, 0);
    assert_eq!(state.depth, [2.0]);
    assert_eq!(state.normal, [Vec3::Y]);
    assert_eq!(state.facet, [4]);

    state.accum[0] = Vec3::ONE;
    state.samples = 5;
    state.update(2, false);
    assert_eq!(state.samples, 0);
    assert_eq!(state.depth, [1.0e6, 1.0e6]);
    assert_eq!(state.normal, [Vec3::ZERO; 2]);
    assert_eq!(state.facet, [-1, -1]);
    assert_eq!(state.accum, [Vec3::ZERO; 2]);

    state.accum[0] = Vec3::ONE;
    state.depth[0] = 3.0;
    state.samples = 3;
    state.update(2, false);
    assert_eq!(state.accum, [Vec3::ONE, Vec3::ZERO]);
    assert_eq!(state.depth, [3.0, 1.0e6]);
    assert_eq!(state.samples, 3);
}

// ---- update_accumulation_state: capacity reuse across resizes --------------------

#[test]
fn resizing_keeps_capacity_and_reinitialises_every_element() {
    let mut accum = Vec::new();
    let mut depth = Vec::new();
    let mut normal = Vec::new();
    let mut facet = Vec::new();
    let (mut samples, mut width, mut height) = (7, 0, 0);
    {
        let mut run = |w: u32, h: u32, dirty: bool, samples: &mut u32| {
            update_accumulation_state(
                w,
                h,
                dirty,
                &mut AccumulationBuffers {
                    accum: &mut accum,
                    first_hit_depth: &mut depth,
                    first_hit_normal: &mut normal,
                    first_hit_facet_id: &mut facet,
                },
                samples,
                &mut width,
                &mut height,
            );
        };

        run(8, 8, false, &mut samples);
        assert_eq!(samples, 0);
        run(4, 4, false, &mut samples);
        run(8, 8, false, &mut samples);
    }

    assert!(accum.capacity() >= 64);
    assert!(depth.capacity() >= 64);
    assert!(normal.capacity() >= 64);
    assert!(facet.capacity() >= 64);
    assert_eq!(accum, vec![Vec3::ZERO; 64]);
    assert_eq!(depth, vec![1.0e6_f32; 64]);
    assert_eq!(normal, vec![Vec3::ZERO; 64]);
    assert_eq!(facet, vec![-1_i32; 64]);
}

#[test]
fn shrinking_resize_does_not_reallocate_and_regrowth_reuses_the_allocation() {
    let mut accum = Vec::new();
    let mut depth = Vec::new();
    let mut normal = Vec::new();
    let mut facet = Vec::new();
    let (mut samples, mut width, mut height) = (0, 0, 0);
    let mut call = |w: u32, h: u32, accum: &mut Vec<Vec3>| {
        update_accumulation_state(
            w,
            h,
            false,
            &mut AccumulationBuffers {
                accum,
                first_hit_depth: &mut depth,
                first_hit_normal: &mut normal,
                first_hit_facet_id: &mut facet,
            },
            &mut samples,
            &mut width,
            &mut height,
        );
    };

    call(8, 8, &mut accum);
    let full_ptr = accum.as_ptr();
    call(4, 4, &mut accum);
    assert!(
        accum.capacity() >= 64,
        "a preview-sized frame must keep the full frame's capacity"
    );
    assert_eq!(accum.as_ptr(), full_ptr);
    call(8, 8, &mut accum);
    assert_eq!(accum.as_ptr(), full_ptr, "regrowth reuses the allocation");
}

#[test]
fn dirty_with_unchanged_dimensions_still_zeroes_and_resets_samples() {
    let mut accum = vec![Vec3::splat(3.0); 4];
    let mut depth = vec![0.5; 4];
    let mut normal = vec![Vec3::X; 4];
    let mut facet = vec![7; 4];
    let (mut samples, mut width, mut height) = (9, 2, 2);
    update_accumulation_state(
        2,
        2,
        true,
        &mut AccumulationBuffers {
            accum: &mut accum,
            first_hit_depth: &mut depth,
            first_hit_normal: &mut normal,
            first_hit_facet_id: &mut facet,
        },
        &mut samples,
        &mut width,
        &mut height,
    );
    assert_eq!(samples, 0);
    assert_eq!(accum, vec![Vec3::ZERO; 4]);
    // Guides are overwritten by the tracer every pass; a plain dirty reset leaves them.
    assert_eq!(depth, vec![0.5; 4]);
}

#[test]
fn dirty_resize_zeroes_accum_and_resets_samples_once() {
    let mut accum = vec![Vec3::splat(3.0); 4];
    let mut depth = vec![0.5; 4];
    let mut normal = vec![Vec3::X; 4];
    let mut facet = vec![7; 4];
    let (mut samples, mut width, mut height) = (9, 2, 2);
    update_accumulation_state(
        3,
        3,
        true,
        &mut AccumulationBuffers {
            accum: &mut accum,
            first_hit_depth: &mut depth,
            first_hit_normal: &mut normal,
            first_hit_facet_id: &mut facet,
        },
        &mut samples,
        &mut width,
        &mut height,
    );
    assert_eq!(samples, 0);
    assert_eq!((width, height), (3, 3));
    assert_eq!(accum, vec![Vec3::ZERO; 9]);
    assert_eq!(depth, vec![1.0e6_f32; 9]);
    assert_eq!(facet, vec![-1_i32; 9]);
}
