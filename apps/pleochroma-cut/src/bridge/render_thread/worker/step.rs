//! One iteration of the live loop, as the named steps it runs in order.

use super::{
    super::{
        context::{FrameInputs, snapshot_frame_inputs},
        frame_helpers::{
            FrameActivityFlags, ProgressAfterStop, SuspensionFlags, SuspensionReason,
            remote_suspends_local,
        },
        live_split,
        local_preview::RenderPhase,
        metrics_worker::{SharedGeometry, ViewMap},
        trace_state::TraceStamp,
    },
    Exit, Flow,
    frame::{Frame, FrameScene, PhaseView, StillSync, frame_finishes},
    skip,
    state::{LiveLoop, Reports},
};
use crate::bridge::frame_cache::girdle_finish::GirdleFinishCache;
use pleochroma::optics::{materials::GemMaterial, raytracer::FacetFinish};
use pleochroma_dispatch::SampleRange;
use std::{sync::Arc, time::Instant};

/// The loaded map with its turn at this camera yaw and its file: what the metrics are scored
/// under.
fn metrics_env(inp: &FrameInputs) -> Option<ViewMap<'_>> {
    inp.env_map.as_ref().map(|map| ViewMap {
        map,
        rotation: inp.hdr_orientation.rotation_for(inp.yaw),
        source: inp.env_map_source.as_deref(),
    })
}

/// What suspends tracing this frame: an explicit user pause, an invisible picture, a remote
/// worker owning the displayed image (`remote_active`), a running high-res export, or a design
/// that cannot be traced.
///
/// `tab_visible` is the tab's own visibility, adjusted by the harness for runs that suppress tracing.
const fn suspension_of(
    inp: &FrameInputs,
    remote_active: bool,
    tab_visible: bool,
) -> SuspensionFlags {
    SuspensionFlags::NONE
        .with(SuspensionReason::Paused, inp.activity.paused)
        .with(SuspensionReason::TabHidden, !tab_visible)
        .with(
            SuspensionReason::RemoteOwnsImage,
            inp.activity.remote.answered
                && remote_suspends_local(remote_active, inp.live_compute_target),
        )
        .with(SuspensionReason::ExportRunning, inp.export_active)
        .with(
            SuspensionReason::MaterialUnresolved,
            inp.material_unresolved.is_some(),
        )
}

impl Reports {
    /// Sends a metrics evaluation that no display cycle carries, when the UI has not had it
    /// and none is to be waited for (`ui_idle`).
    pub(super) fn metrics_fresh(&mut self, ui_idle: bool) {
        self.ui.metrics_if_fresh(
            &self.metrics_worker,
            &mut self.pushed_metrics_version,
            ui_idle,
        );
    }
}

#[cfg(feature = "ui-harness")]
fn small_cpu_trace(inp: &FrameInputs) -> bool {
    use crate::settings::{LiveComputeTarget, LocalComputeTarget};

    crate::harness_support::small_cpu_viewport_trace_held()
        && inp.live_compute_target == LiveComputeTarget::LocalOnly
        && inp.local_compute_target == LocalComputeTarget::Cpu
        && !inp.engine.is_ray()
        && inp.width <= 64
        && inp.height <= 64
        && inp.target_samples <= 8
}

impl LiveLoop {
    /// Runs one iteration; `false` once the loop is told to stop.
    pub(super) fn step_once(&mut self) -> bool {
        !matches!(self.step(), Flow::Break(Exit::Stop))
    }

    /// The iteration, step by step. `Break(Skip)` is the early `continue` of a step that has
    /// waited or has nothing to do; `Break(Stop)` ends the thread.
    ///
    /// The finish cache is taken out of the scene caches for the iteration, so the finish list
    /// it hands out is computed once and borrowed by every step that reads it (the metrics
    /// request and the pass), without borrowing `self`.
    fn step(&mut self) -> Flow {
        let mut girdle = std::mem::take(&mut self.scene.girdle_cache);
        let flow = self.step_with(&mut girdle);
        self.scene.girdle_cache = girdle;
        flow
    }

    /// The body of [`Self::step`], with the iteration's finish cache.
    fn step_with(&mut self, girdle: &mut GirdleFinishCache) -> Flow {
        let started = Instant::now();
        self.in_hand = None;
        // Read before the inputs: an edit after this wakes a back-off of this iteration.
        self.tracer.retreat.begin_iteration();
        self.settle_display();
        let inp = snapshot_frame_inputs(&self.ctx);
        self.in_hand = Some(Arc::clone(&inp.cancel));
        let moving = self.drag_gesture.moving(
            inp.holds.camera_moving,
            inp.holds.view_held(),
            inp.scene_generation,
        );
        if !inp.loop_flags.running {
            return Flow::Break(Exit::Stop);
        }
        // Ahead of the frame, which can be what panics.
        if self.halted_by(&inp.cancel) {
            self.tracer.retreat.wait();
            return skip();
        }
        #[cfg(test)]
        self.run_probe(&inp);
        let f = self.frame(inp, started);
        if f.inp.width == 0 || f.inp.height == 0 {
            self.reports.trace_stopped(ProgressAfterStop::Keep);
            return self.rest();
        }
        let pv = self.select_phase(&f, moving);
        self.reset_accumulation(&pv);
        let st = self.sync_still(&f, &pv);
        let tab_visible = f.inp.activity.tab_visible;
        #[cfg(feature = "ui-harness")]
        let tab_visible = tab_visible
            && (!crate::harness_support::viewport_rendering_disabled() || small_cpu_trace(&f.inp));
        let suspension = suspension_of(&f.inp, f.remote.active, tab_visible);
        let approximation_material = self
            .reports
            .approximation_due(&f.inp)
            .then(|| self.scene.material(&f.inp))
            .flatten();
        self.publish_notes(&f, approximation_material.as_deref());
        // Nothing would show a pass: the trace ends and the loop waits for an edit. The
        // metrics still reach the window, which needs no display cycle for them.
        if self.display.unstarted().is_some() {
            self.reports.trace_stopped(ProgressAfterStop::Clear);
            self.idle_metrics(&f, suspension, girdle);
            self.tracer.retreat.wait();
            return skip();
        }
        let Some(current_mat) = self
            .scene
            .material(&f.inp)
            .filter(|_| !suspension.tracing_suspended())
        else {
            // Nothing renders until what suspends it ends or the material resolves, and no
            // converged frame will end the activity.
            self.reports.trace_stopped(
                if f.inp.material_unresolved.is_some() || f.inp.material.is_none() {
                    ProgressAfterStop::Clear
                } else {
                    ProgressAfterStop::Keep
                },
            );
            self.idle_metrics(&f, suspension, girdle);
            return self.rest();
        };
        self.announce_progress(&f, &pv, &st);
        let finishes = frame_finishes(
            girdle,
            &f.inp.active_planes,
            f.inp.switches.girdle_frosted,
            &f.inp.active_frosted,
        );
        self.request_metrics(&f.inp, &current_mat, finishes);
        let claim = self.local_work(&f, &pv, &st)?;
        let frame_scene = FrameScene {
            material: &current_mat,
            finishes,
        };
        let traced_a_pass = claim.is_some();
        let traced = self.trace(&f, &pv, &st, &frame_scene, claim);
        if matches!(traced, Flow::Break(Exit::Park)) {
            return self.park(&f, &pv, &st);
        }
        traced?;
        let shown = self.present(&f, &pv, &st)?;
        if !traced_a_pass && !shown {
            return self.wait_for_the_display(f.inp.switches.denoise_enabled);
        }
        Flow::Continue(())
    }

    /// An invisible tab alone must not also freeze the gemological HUD and tilt-dialog metrics
    /// while the cutter keeps editing; only a hard suspend does (see
    /// `SuspensionFlags::metrics_suspended`). The worker request is a no-op whenever
    /// planes/material/pose haven't moved since the last one, so this costs nothing extra in
    /// the common case. Pushed directly, bypassing `display` entirely, so nothing pays for a
    /// denoise+tonemap cycle for an image nobody can see.
    fn idle_metrics(
        &mut self,
        f: &Frame,
        suspension: SuspensionFlags,
        girdle: &mut GirdleFinishCache,
    ) {
        let Some(current_mat) = self
            .scene
            .material(&f.inp)
            .filter(|_| !suspension.metrics_suspended())
        else {
            return;
        };
        let finishes = frame_finishes(
            girdle,
            &f.inp.active_planes,
            f.inp.switches.girdle_frosted,
            &f.inp.active_frosted,
        );
        self.request_metrics(&f.inp, &current_mat, finishes);
        // Only a newer evaluation reaches the UI, also while a cycle is still on its way.
        self.reports.metrics_fresh(true);
    }

    /// Queues the optical metrics of this stone: analytical raytracing from the camera's point
    /// of view accounting for light direction. Expensive (single-threaded), and dependent only on the
    /// planes, material, camera and light, so it runs on the metrics worker: this only queues a
    /// request when one of those moved, and the frame shows the last published values until
    /// the debounced evaluation lands. The finishes are part of that stone: a frosting edit
    /// re-queues it.
    fn request_metrics(
        &mut self,
        inp: &FrameInputs,
        material: &GemMaterial,
        finishes: &[FacetFinish],
    ) {
        self.reports.metrics_worker.request_with_head_shadow(
            SharedGeometry {
                planes: &inp.active_planes,
                tools: &inp.active_tools,
                finishes,
                own_material: inp.own_material.as_ref(),
            },
            material,
            [inp.yaw, inp.pitch, inp.light_yaw, inp.light_pitch],
            inp.lighting_preset,
            metrics_env(inp),
            inp.head_shadow_deg,
        );
    }

    /// The samples of the picture on screen, as an announcement names them; a preview counts
    /// none.
    fn announced_samples(&self, phase: RenderPhase, adaptive_on: bool, remote_done: u32) -> u32 {
        if phase.is_preview() {
            0
        } else {
            self.tracer
                .sampled(adaptive_on, self.accum.accum_samples)
                .saturating_add(remote_done)
        }
    }

    /// Queues status before material preparation or tracing can block this worker.
    fn announce_progress(&mut self, f: &Frame, pv: &PhaseView, st: &StillSync) {
        if !(pv.accumulation_reset() || f.inp.loop_flags.redisplay_requested) {
            return;
        }
        let stamp = TraceStamp::next();
        let samples = self.announced_samples(pv.phase, st.adaptive_on, f.remote.done_now);
        self.reports.ui.trace_progress(
            Arc::clone(&f.inp.cancel),
            f.inp.scene_generation,
            FrameActivityFlags {
                phase: pv.phase,
                camera_moving: pv.camera_moving,
                converged: false,
                samples,
                target_samples: f.inp.target_samples,
                stamp,
            },
        );
        self.reports.announced = stamp;
        self.reports.trace_running = true;
    }

    /// This frame's claim for LOCAL tracing: local's own continuation, or a claim from the live
    /// epoch's shared cursor while combining.
    ///
    /// `Continue(None)` when there is nothing left for local tracing to usefully add but the
    /// picture still has to be shown (remote advanced, or a publication is pending);
    /// `Break(Skip)` after a rest when there is nothing to do at all -- converged, or every
    /// remaining index is claimed by an in-flight remote chunk.
    ///
    /// In `LiveComputeTarget::Both`, a converged local half must not stall the display forever
    /// at whatever combined count it last sent: `done_now` rising past
    /// `last_displayed_remote_samples` also catches the remote lane finishing (it never clears
    /// `remote_active`, so the epoch's FINAL remote count is itself a rise), and falls through
    /// to ONE more display cycle with no new local tracing instead of resting on a stale image.
    /// `redisplay_requested` (the denoise toggle) is treated the same way through
    /// `publication_pending`.
    fn local_work(
        &mut self,
        f: &Frame,
        pv: &PhaseView,
        st: &StillSync,
    ) -> Flow<Option<SampleRange>> {
        let accum_samples = self.accum.accum_samples;
        let done_now = f.remote.done_now;
        let remote_advanced =
            f.remote.epoch.is_some() && done_now > self.accum.last_displayed_remote_samples;
        // An adaptive run is converged when every tile has stopped or the cap is reached.
        let local_converged = if st.adaptive_on {
            self.tracer.adaptive_view.is_finished()
        } else {
            accum_samples.saturating_add(done_now) >= pv.trace_target
        };
        if local_converged
            && !pv.dirty
            && !remote_advanced
            && !self.accum.publication_pending
            && st.background_idle()
        {
            // No display cycle will carry a metrics evaluation that finished after the
            // converged picture was shown, so send it on its own.
            self.reports.metrics_fresh(!self.display.busy());
            return self.rest();
        }
        let spp = self.accum.pass_budget.samples(
            pv.camera_moving,
            pv.accumulation_reset(),
            pv.trace_target
                .saturating_sub(accum_samples.saturating_add(done_now)),
        );
        // Remote samples are lit by the exact map, so local ones that stand beside them wait
        // for it. A preview joins nothing and traces with the map there is.
        let waiting_for_exact_shadow = !pv.phase.is_preview()
            && f.shadow.final_map.needed
            && f.inp.switches.stone_shadow
            && f.inp.env_map.is_none()
            && !f.shadow.final_map.exact
            && self.scene.shadow_worker.refusal.is_none();
        let local_claim = if (local_converged && !pv.dirty) || waiting_for_exact_shadow {
            None
        } else {
            live_split::local_frame_claim(f.remote.epoch.as_deref(), accum_samples, spp)
        };
        if local_claim.is_none()
            && !remote_advanced
            && !self.accum.publication_pending
            && !pv.accumulation_reset()
            && st.background_idle()
        {
            // Waiting on the remote chunk that holds the last unclaimed indices -- nothing new
            // to trace or show yet.
            self.reports.metrics_fresh(!self.display.busy());
            return self.rest();
        }
        Flow::Continue(local_claim)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            super::{
                RenderContext, context::snapshot_frame_inputs, local_preview::RenderPhase,
                tray_shadow_worker::Refusal,
            },
            frame::{Frame, FrameScene, LightPaths, PhaseView, RemoteView, StillSync},
            retreat::Failure,
            test_support::{HANG, RecordingUi, SilentUi, context, live_loop, plain_frame},
        },
        Exit, Flow, LiveLoop,
    };
    use crate::{
        bridge::sample_cursor::LiveEpoch,
        settings::model::{Backdrop, LocalComputeTarget},
    };
    use pleochroma::{optics::raytracer::DEFAULT_POSE, renderer::env_map::EnvironmentMap};
    use std::{
        sync::{Arc, Mutex, atomic::Ordering, mpsc::channel},
        thread,
    };

    /// One thing a row changes on the frame that waits for the exact shadow.
    type Change = fn(&mut LiveLoop, &mut Frame, &mut PhaseView);

    /// A Remote Only view keeps tracing here until the coordinator has answered.
    #[test]
    fn a_remote_only_view_traces_here_until_the_coordinator_answers() {
        use crate::settings::LiveComputeTarget::{Both, RemoteOnly};
        let rows = [
            (RemoteOnly, true, false, false),
            (RemoteOnly, true, true, true),
            (RemoteOnly, false, true, false),
            (Both, true, true, false),
        ];
        for (target, remote_active, answered, suspended) in rows {
            let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
            {
                let mut held = RenderContext::lock(&ctx);
                held.live_compute_target = target;
                held.remote.answered = answered;
            }
            let inp = snapshot_frame_inputs(&ctx);
            assert_eq!(
                super::suspension_of(&inp, remote_active, true).tracing_suspended(),
                suspended,
                "{target:?} {remote_active} {answered}"
            );
        }
    }

    /// Each condition of the wait for the exact shadow counts: the base row waits, and every
    /// other row changes one thing and traces its one sample.
    #[test]
    fn only_a_final_picture_beside_remote_samples_waits_for_the_exact_shadow() {
        let rows: [(&str, bool, Change); 8] = [
            ("base", true, |_, _, _| {}),
            ("moving", false, |_, _, pv| pv.phase = RenderPhase::Moving),
            ("bootstrap", false, |_, _, pv| {
                pv.phase = RenderPhase::Bootstrap;
            }),
            ("no remote", false, |_, f, _| f.shadow.final_map.needed = false),
            ("shadow off", false, |_, f, _| {
                f.inp.switches.stone_shadow = false;
            }),
            ("environment map", false, |_, f, _| {
                let map = EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]);
                f.inp.env_map = Some(Arc::new(map));
            }),
            ("exact map", false, |_, f, _| f.shadow.final_map.exact = true),
            ("refused", false, |live, _, _| {
                live.scene.shadow_worker.refusal = Some(Refusal::Failed);
            }),
        ];
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        for (name, waits, change) in rows {
            let mut live = live_loop(&ctx, SilentUi);
            let mut f = plain_frame(snapshot_frame_inputs(&ctx));
            f.shadow.final_map.needed = true;
            f.inp.switches.stone_shadow = true;
            let mut pv = PhaseView {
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
            change(&mut live, &mut f, &mut pv);
            let flow = live.local_work(&f, &pv, &st);
            if waits {
                assert!(matches!(flow, Flow::Continue(None)), "{name}");
            } else {
                assert!(
                    matches!(flow, Flow::Continue(Some(range)) if range.samples() == 1),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn an_announcement_of_an_adaptive_picture_names_its_samples() {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        {
            let mut held = RenderContext::lock(&ctx);
            held.target_samples = 64;
            held.options.adaptive_viewport = true;
        }
        let mut live = live_loop(&ctx, SilentUi);
        for _ in 0..12 {
            if live.tracer.sampled(true, 0) >= 32 {
                break;
            }
            assert!(live.step_once());
        }
        let run = live.tracer.adaptive_view.samples_shown();
        assert!(run >= 32, "the adaptive run has traced {run} samples");
        assert_eq!(live.announced_samples(RenderPhase::Final, true, 0), run);
        assert_eq!(live.accum.accum_samples, 1);
        assert_eq!(live.announced_samples(RenderPhase::Final, false, 0), 1);
        assert_eq!(live.announced_samples(RenderPhase::Final, false, 5), 6);
        assert_eq!(live.announced_samples(RenderPhase::Bootstrap, true, 5), 0);
    }

    /// One real iteration of the split live loop ends the thread exactly when the context says
    /// `running = false`, and goes on while it is true: a picture of no size waits, and the
    /// stop ends the thread from that wait.
    #[test]
    fn step_once_runs_until_the_context_stops_it() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        {
            let mut guard = ctx.lock().unwrap();
            guard.width = 0;
            guard.height = 0;
        }
        let parks = RenderContext::lock(&ctx).wake.probe_parks();
        let (pushes, shown) = channel();
        let (ended, end) = channel();
        let loop_ctx = Arc::clone(&ctx);
        let thread = thread::spawn(move || {
            let mut live = live_loop(&loop_ctx, RecordingUi(pushes));
            while live.step_once() {}
            let _ = ended.send(());
        });
        assert_eq!(
            parks.recv_timeout(HANG),
            Ok(None),
            "an empty picture waits"
        );
        RenderContext::lock(&ctx).running = false;
        end.recv_timeout(HANG)
            .expect("a stopped context ends the loop");
        thread.join().expect("the loop thread did not panic");
        assert_eq!(
            shown.try_iter().count(),
            0,
            "an empty picture pushes nothing to the UI"
        );
    }

    /// Traces one frame of `live` in Both mode with `claimed` taken from `epoch`, the way
    /// `step_with` does after `local_work`. The camera is invalid when `camera_valid` is false;
    /// the light-path build is due when `relight_due`. A cancelled frame makes the build
    /// return at once.
    fn trace_claimed(
        live: &mut LiveLoop,
        epoch: &Arc<LiveEpoch>,
        claimed: Option<pleochroma_dispatch::SampleRange>,
        (camera_valid, relight_due): (bool, bool),
    ) -> Flow {
        let mut inp = snapshot_frame_inputs(&live.ctx);
        if !camera_valid {
            inp.distance = f32::NAN;
        }
        inp.cancel.store(true, Ordering::Release);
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
            relight_build_due: relight_due,
        };
        let material = live
            .scene
            .material(&f.inp)
            .expect("the scene has a material");
        let scene = FrameScene {
            material: &material,
            finishes: &[],
        };
        live.trace(&f, &pv, &st, &scene, claimed)
    }

    /// Both mode: every early return of `LiveLoop::trace` before the pass gives the claimed
    /// range back, so the next claim starts at the same first sample and the claims still
    /// cover the epoch exactly once.
    fn assert_early_return_gives_the_claim_back((camera_valid, relight_due): (bool, bool)) {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut live = live_loop(&ctx, SilentUi);
        let epoch = Arc::new(LiveEpoch::new(8, 8, 16));
        for _ in 0..3 {
            let claimed = epoch.claim_local(4).expect("the epoch has samples");
            let flow = trace_claimed(
                &mut live,
                &epoch,
                Some(claimed),
                (camera_valid, relight_due),
            );
            assert!(
                matches!(flow, Flow::Break(Exit::Skip | Exit::Park)),
                "the frame is left early"
            );
            let again = epoch.claim_local(4).expect("the range came back");
            assert_eq!(again.first_sample(), claimed.first_sample());
            assert_eq!(again.samples(), claimed.samples());
            epoch.return_to_local(again);
        }
        let mut next = 0;
        while let Some(range) = epoch.claim_local(4) {
            assert_eq!(range.first_sample(), next, "no hole and no repeat");
            next += range.samples();
        }
        assert_eq!(next, 16, "every sample of the epoch is claimed");
    }

    /// Fails when the tray color or the exposure queues another evaluation of the
    /// view card, or when a changed head shadow queues none.
    #[test]
    fn the_tray_changes_no_figure() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut live = live_loop(&ctx, SilentUi);
        let ask = |live: &mut LiveLoop| {
            let inp = snapshot_frame_inputs(&live.ctx);
            let material = live
                .scene
                .material(&inp)
                .expect("the scene has a material");
            live.request_metrics(&inp, &material, &[]);
            (
                inp.backdrop.to_bits(),
                live.reports.metrics_worker.queued_request(),
            )
        };
        ctx.lock().unwrap().backdrop = Backdrop::White;
        let (white, first) = ask(&mut live);
        assert_eq!(first, Some(1));
        {
            let mut held = ctx.lock().unwrap();
            held.backdrop = Backdrop::Black;
            held.exposure *= 2.0;
        }
        let (black, second) = ask(&mut live);
        assert_ne!(white, black, "test premise: the trays differ");
        assert_eq!(second, Some(1), "no figure reads the tray or the exposure");
        ctx.lock().unwrap().head_shadow_deg = 19.0;
        assert_eq!(ask(&mut live).1, Some(2), "a figure reads the head");
    }

    /// A range claimed for a frame whose camera is invalid goes back
    /// to the epoch through `LiveLoop::trace`.
    #[test]
    fn a_claim_for_an_invalid_camera_goes_back_to_the_epoch() {
        assert_early_return_gives_the_claim_back((false, false));
    }

    /// A range claimed for a frame that only builds the light paths
    /// (`relight_build_due`) goes back to the epoch: a frame skipped with the range still
    /// claimed would leave a hole in the epoch's coverage.
    #[test]
    fn a_claim_for_a_light_path_build_frame_goes_back_to_the_epoch() {
        assert_early_return_gives_the_claim_back((true, true));
    }

    /// A permanent engine decline is reported once per scene
    /// generation (the production decline path consumes the report), and the iteration asks
    /// to park.
    #[test]
    fn a_permanent_engine_decline_is_reported_once_per_generation_and_parks() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut live = live_loop(&ctx, SilentUi);
        for generation in [7, 7, 8] {
            let flow = live
                .tracer
                .engine_declined(generation, "the scene is declined".into());
            assert!(matches!(flow, Flow::Break(Exit::Park)));
        }
        assert!(
            !live.tracer.retreat.first_report(Failure::Engine, 8),
            "the decline path already reported generation 8"
        );
        assert!(
            live.tracer.retreat.first_report(Failure::Engine, 9),
            "the next generation reports again"
        );
    }
}
